//! A command line tool over an [`Inventory`]. Without a command it opens an
//! interactive view: pick a job and its targets, watch it run host by host,
//! approve steps one host at a time, and open earlier runs. `job` runs a job
//! straight away, in the view or with `--plain` printed as it goes. Every run
//! is saved under `.dejavu/runs`, so `load` can open a plain run in the view.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

mod args;
mod color;
mod diff;
mod launcher;
mod listing;
mod names;
mod plain;
mod record;
mod recorder;
mod tui;

use std::cell::RefCell;
use std::fmt::Display;
use std::io::{self, IsTerminal as _, Write as _};
use std::rc::Rc;

use anyhow::{Context as _, Result, bail};
use clap::Parser as _;
use dejavu::{
    CommandHook, Dejavu, Hooks, Inventory, InventoryHost, Job, OverrideTarget, StandardTag, StepHook, short_type_name,
};
use dejavu_std::{Answers, Printer, QuestionHook};

use args::{Args, Command, Setting};
use color::{BOLD, Painter};
use launcher::{Catalog, CatalogHost, CatalogJob, Launcher, LiveRun, RunRequest};
use names::{find, names};
use plain::{PlainPrinter, QuestionPrompt, StdinLines, StepPrompt, print_run, recap};
use record::{RunRecord, RunStore};
use recorder::{Recorder, RunObserver, StepGate};
use tui::TuiStart;

/// A command line tool over an [`Inventory`] and its jobs.
pub struct DejavuCli<THost, TTag> {
    dejavu: Dejavu<THost, TTag>,
    store: RunStore,
}

impl<THost, TTag> DejavuCli<THost, TTag>
where
    THost: PartialEq + Display + Clone,
    TTag: Ord + Display + StandardTag,
{
    /// A tool over `inventory`.
    #[must_use]
    pub fn new(inventory: Inventory<THost, TTag>) -> Self {
        Self {
            dejavu: Dejavu::new(inventory),
            store: RunStore::new(),
        }
    }

    /// Parse the command line and do what it asks. `--help` and invalid
    /// arguments print a message and exit the process.
    ///
    /// # Errors
    ///
    /// If the inventory fails its [check](Inventory::check), the command line
    /// names an unknown job, host, tag, run or config field, the terminal or
    /// a saved run cannot be read or written, or a plain run fails.
    pub async fn run(mut self) -> Result<()> {
        let args = Args::parse();
        for setting in &args.settings {
            self.set(setting)?;
        }
        let inventory = self.dejavu.inventory();
        inventory.check()?;
        let terminal = io::stdout().is_terminal() && io::stdin().is_terminal();

        match args.command {
            None if terminal => tui::open(&self, &self.store, TuiStart::Home).await,
            None => bail!("not a terminal, so there is no interactive view; see --help"),
            Some(Command::ListHosts) => listing::list_hosts(inventory),
            Some(Command::ListJobs) => listing::list_jobs(inventory),
            Some(Command::ListRuns) => listing::list_runs(&self.store),
            Some(Command::ShowConfig { job_name, limit }) => {
                let job = self.job_named(&job_name)?;
                listing::show_config(inventory, job, &self.select_hosts(&limit)?)
            }
            Some(Command::Job {
                job_name,
                limit,
                step,
                plain,
                verbose,
            }) => {
                let request = RunRequest {
                    job: job_name,
                    limit,
                    stepping: step,
                };
                if plain || !terminal {
                    self.run_plain(&request, verbose).await
                } else {
                    tui::open(&self, &self.store, TuiStart::Run(request)).await
                }
            }
            Some(Command::Load {
                run,
                plain,
                host,
                verbose,
            }) => {
                let saved = self.store.find(run.as_deref())?;
                if plain || !terminal {
                    print_run(&saved, &host, verbose)
                } else {
                    tui::open(&self, &self.store, TuiStart::Load(saved)).await
                }
            }
        }
    }

    async fn run_plain(&self, request: &RunRequest, verbose: bool) -> Result<()> {
        let stdin = Rc::new(StdinLines::new());
        let gate = request
            .stepping
            .then(|| -> Rc<dyn StepGate> { Rc::new(StepPrompt::new(Rc::clone(&stdin))) });
        let questions = Rc::new(QuestionPrompt::new(stdin));
        let live = self.launch(request, gate, questions, Rc::new(PlainPrinter::new(!request.stepping, verbose)))?;
        let paint = Painter::stderr();
        {
            let record = live.record.borrow();
            let targets: Vec<String> = record.hosts.iter().map(|host| paint.host(&host.name)).collect();
            let mode = if request.stepping { "stepping through" } else { "running" };
            let job = paint.paint(BOLD, &record.job);
            writeln!(io::stderr(), "{mode} {job} on {}", targets.join(", "))?;
        }
        live.done.await;
        let record = live.record.borrow();
        recap(&mut io::stderr().lock(), paint, &record)?;
        let id = self.store.save(&record)?;
        writeln!(io::stderr(), "saved as {id}")?;
        if !record.all_ok() {
            bail!("{} did not finish on every host", record.job);
        }
        Ok(())
    }

    /// Override the field `setting` names on every host. Host overrides
    /// apply last, in the order they were added, so this wins over the
    /// inventory's own.
    fn set(&mut self, setting: &Setting) -> Result<()> {
        let inventory = self.dejavu.inventory_mut();
        let hosts: Vec<THost> = inventory.hosts().iter().map(|entry| entry.host.clone()).collect();
        for host in hosts {
            let with = inventory
                .override_named(&setting.config, &setting.field, &setting.value)
                .with_context(|| format!("-e {}.{}", setting.config, setting.field))?;
            inventory.add_override(OverrideTarget::Host(host), with);
        }
        Ok(())
    }

    fn job_named(&self, name: &str) -> Result<&Job<THost, TTag>> {
        let inventory = self.dejavu.inventory();
        inventory.job_named(name).with_context(|| {
            let known: Vec<String> = inventory.jobs().iter().map(|job| job.name().to_owned()).collect();
            format!("no job named {name:?}; known jobs: {}", names(known.iter()))
        })
    }

    /// The hosts named by `limit`, directly or by one of their tags, in the
    /// order they were added; or every host without a limit.
    fn select_hosts(&self, limit: &[String]) -> Result<Vec<&InventoryHost<THost, TTag>>> {
        let hosts = self.dejavu.inventory().hosts();
        let host_names: Vec<String> = hosts.iter().map(|entry| entry.host.to_string()).collect();
        let mut tags: Vec<String> = hosts
            .iter()
            .flat_map(|entry| entry.tags.iter().map(ToString::to_string))
            .collect();
        tags.sort();
        tags.dedup();
        for wanted in limit {
            let known_host = find(&host_names, wanted, |name| name).is_some();
            let known_tag = find(&tags, wanted, |tag| tag).is_some();
            if !known_host && !known_tag {
                let (known_hosts, known_tags) = (names(host_names.iter()), names(tags.iter()));
                bail!("no host or tag named {wanted:?}; hosts: {known_hosts}; tags: {known_tags}");
            }
        }
        let matches = |entry: &InventoryHost<THost, TTag>| {
            limit.iter().any(|wanted| {
                entry.host.to_string().eq_ignore_ascii_case(wanted)
                    || entry.tags.iter().any(|tag| tag.to_string().eq_ignore_ascii_case(wanted))
            })
        };
        Ok(hosts
            .iter()
            .filter(|entry| limit.is_empty() || matches(entry))
            .collect())
    }
}

impl<THost, TTag> Launcher for DejavuCli<THost, TTag>
where
    THost: PartialEq + Display + Clone,
    TTag: Ord + Display + StandardTag,
{
    fn catalog(&self) -> Catalog {
        let inventory = self.dejavu.inventory();
        Catalog {
            jobs: inventory
                .jobs()
                .iter()
                .map(|job| CatalogJob {
                    name: job.name().to_owned(),
                    configs: job.configs().iter().map(|name| short_type_name(name).to_owned()).collect(),
                })
                .collect(),
            hosts: inventory
                .hosts()
                .iter()
                .map(|entry| CatalogHost {
                    name: entry.host.to_string(),
                    tags: entry.tags.iter().map(ToString::to_string).collect(),
                })
                .collect(),
            standard_tags: [TTag::GLOBAL, TTag::LOCAL, TTag::REMOTE]
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }

    fn launch(
        &self,
        request: &RunRequest,
        gate: Option<Rc<dyn StepGate>>,
        questions: Rc<dyn QuestionHook>,
        observer: Rc<dyn RunObserver>,
    ) -> Result<LiveRun<'_>> {
        let job = self.job_named(&request.job)?;
        let targets: Vec<THost> = self
            .select_hosts(&request.limit)?
            .into_iter()
            .map(|entry| entry.host.clone())
            .collect();
        let names = targets.iter().map(ToString::to_string).collect();
        let record = Rc::new(RefCell::new(RunRecord::new(job.name(), names, request.stepping)));
        let recorder = Rc::new(Recorder::new(Rc::clone(&record), gate, observer));
        let step: Rc<dyn StepHook> = Rc::<Recorder>::clone(&recorder);
        let command: Rc<dyn CommandHook> = Rc::<Recorder>::clone(&recorder);
        let hooks = Hooks {
            step: Some(step),
            command: Some(command),
            extensions: vec![
                Rc::new(Answers::new(Some(questions))),
                Rc::new(Printer::new(recorder)),
            ],
        };
        let finished = Rc::clone(&record);
        let dejavu = &self.dejavu;
        let done = Box::pin(async move {
            let report = dejavu.run(job, &targets, &hooks).await;
            finished.borrow_mut().finish(&report);
        });
        Ok(LiveRun { record, done })
    }
}
