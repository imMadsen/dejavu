use std::any::{Any, TypeId};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Display;

use anyhow::{Context as _, Result, bail};

use crate::into_job::IntoJob;
use crate::job::Job;
use crate::ssh::SshConfig;
use crate::vars::{Config, Vars as _, names_config};

/// The managed environment: its hosts with their tags, the overrides of their
/// configuration, and the jobs that can run on them.
pub struct Inventory<THost, TTag> {
    hosts: Vec<InventoryHost<THost, TTag>>,
    overrides: HashMap<TypeId, Vec<Override<THost, TTag>>>,
    jobs: Vec<Job<THost, TTag>>,
}

/// A host of the inventory.
pub struct InventoryHost<THost, TTag> {
    /// Which host this is.
    pub host: THost,
    /// How to reach it.
    pub ssh_config: SshConfig,
    /// Its tags.
    pub tags: Vec<TTag>,
}

type ApplyFn = Box<dyn Fn(&mut dyn Any)>;

/// An override of some config, with its type erased, ready to add to an
/// inventory with [`Inventory::add_override`].
pub struct AnyOverride {
    config: TypeId,
    apply: ApplyFn,
}

impl AnyOverride {
    /// `apply` as an override of `TConfig`.
    #[must_use]
    pub fn new<TConfig, TApply>(apply: TApply) -> Self
    where
        TConfig: Config,
        TApply: Fn(&mut TConfig) + 'static,
    {
        Self {
            config: TypeId::of::<TConfig>(),
            apply: Box::new(move |value| {
                if let Some(config) = value.downcast_mut::<TConfig>() {
                    apply(config);
                }
            }),
        }
    }
}

/// One override of a config, and the hosts it is for.
struct Override<THost, TTag> {
    target: OverrideTarget<THost, TTag>,
    apply: ApplyFn,
}

/// Which hosts an override is for. [`hosts!`](crate::hosts) lets you pass a
/// tag or a host in its place.
pub enum OverrideTarget<THost, TTag> {
    /// The hosts with this tag.
    Tag(TTag),
    /// This host.
    Host(THost),
}

impl<THost: Display, TTag: Display> OverrideTarget<THost, TTag> {
    fn name(&self) -> String {
        match self {
            Self::Tag(tag) => format!("tag {tag}"),
            Self::Host(host) => format!("host {host}"),
        }
    }
}

/// The order overrides apply in: tags by their order, then the host.
fn target_order<THost, TTag: Ord>(a: &OverrideTarget<THost, TTag>, b: &OverrideTarget<THost, TTag>) -> Ordering {
    match (a, b) {
        (OverrideTarget::Tag(a), OverrideTarget::Tag(b)) => a.cmp(b),
        (OverrideTarget::Tag(_), OverrideTarget::Host(_)) => Ordering::Less,
        (OverrideTarget::Host(_), OverrideTarget::Tag(_)) => Ordering::Greater,
        (OverrideTarget::Host(_), OverrideTarget::Host(_)) => Ordering::Equal,
    }
}

impl<THost, TTag> Inventory<THost, TTag> {
    /// An inventory of `hosts`, as [`hosts!`](crate::hosts) declares them with `all()`.
    #[must_use]
    pub fn new(hosts: Vec<InventoryHost<THost, TTag>>) -> Self {
        Self {
            hosts,
            overrides: HashMap::new(),
            jobs: Vec::new(),
        }
    }

    /// Change `TConfig` on the hosts of `target`: a tag or a host.
    #[must_use]
    pub fn override_config<TConfig, TTarget, TApply>(mut self, target: TTarget, apply: TApply) -> Self
    where
        TConfig: Config,
        TTarget: Into<OverrideTarget<THost, TTag>>,
        TApply: Fn(&mut TConfig) + 'static,
    {
        self.add_override(target, AnyOverride::new(apply));
        self
    }

    /// Add `with` on the hosts of `target`, over the overrides added before
    /// it for the same hosts.
    pub fn add_override<TTarget: Into<OverrideTarget<THost, TTag>>>(&mut self, target: TTarget, with: AnyOverride) {
        self.overrides.entry(with.config).or_default().push(Override {
            target: target.into(),
            apply: with.apply,
        });
    }

    /// An override that sets `field` to `value`, read with
    /// [`FromArg`](crate::FromArg), of the config named `config`, such as
    /// `MotdConfig`. The config is looked for among the jobs' configs, by its
    /// [short type name](crate::short_type_name) or its full type name,
    /// ignoring case.
    ///
    /// # Errors
    ///
    /// If no job reads a config of that name, more than one does, it has no
    /// such field, or `value` is not a value of the field's type.
    pub fn override_named(&self, config: &str, field: &str, value: &str) -> Result<AnyOverride> {
        let mut named: Vec<&str> = self
            .jobs
            .iter()
            .flat_map(|job| job.configs.iter().copied())
            .filter(|type_name| names_config(type_name, config))
            .collect();
        named.sort_unstable();
        named.dedup();
        if let [first, _, ..] = named.as_slice() {
            bail!(
                "{config:?} names more than one config: {}; give the full name, such as {first}.{field}={value}",
                named.join(", ")
            );
        }
        self.jobs
            .iter()
            .find_map(|job| (job.override_named)(config, field, value))
            .with_context(|| format!("no job reads a config named {config:?}"))?
    }

    /// Every host, in the order they were added.
    #[must_use]
    pub fn hosts(&self) -> &[InventoryHost<THost, TTag>] {
        &self.hosts
    }

    /// Every job, in the order they were added.
    #[must_use]
    pub fn jobs(&self) -> &[Job<THost, TTag>] {
        &self.jobs
    }

    /// The job named `name`, without regard to case.
    #[must_use]
    pub fn job_named(&self, name: &str) -> Option<&Job<THost, TTag>> {
        self.jobs.iter().find(|job| job.name.eq_ignore_ascii_case(name))
    }
}

impl<THost: PartialEq, TTag: PartialEq> Inventory<THost, TTag> {
    /// The inventory's entry for `host`.
    #[must_use]
    pub fn get(&self, host: &THost) -> Option<&InventoryHost<THost, TTag>> {
        self.hosts.iter().find(|entry| entry.host == *host)
    }

    /// The hosts with `tag`.
    pub fn hosts_with_tag(&self, tag: &TTag) -> impl Iterator<Item = &InventoryHost<THost, TTag>> {
        self.hosts.iter().filter(move |entry| entry.tags.contains(tag))
    }
}

impl<THost: PartialEq + Display, TTag: Ord + Display> Inventory<THost, TTag> {
    /// Add `job` as `name`. It takes a [`JobContext`](crate::JobContext),
    /// and optionally the configs it reads as a second parameter.
    #[must_use]
    pub fn job<TMarker, TJob: IntoJob<THost, TTag, TMarker>>(mut self, name: &str, job: TJob) -> Self {
        self.jobs.push(Job {
            name: name.to_owned(),
            configs: TJob::Vars::type_names(),
            explain: TJob::Vars::explain::<THost, TTag>,
            override_named: TJob::Vars::override_named,
            run: job.into_job_fn(),
        });
        self
    }

    /// `TConfig` for `host`, with the layers that applied, lowest first.
    pub(crate) fn resolve<TConfig: Config>(&self, host: &THost) -> (TConfig, Vec<String>) {
        let mut value = TConfig::default();
        let Some(overrides) = self.overrides.get(&TypeId::of::<TConfig>()) else {
            return (value, Vec::new());
        };
        let tags = self.get(host).map_or(&[][..], |entry| entry.tags.as_slice());
        let mut matching: Vec<_> = overrides
            .iter()
            .filter(|o| match &o.target {
                OverrideTarget::Tag(tag) => tags.contains(tag),
                OverrideTarget::Host(other) => other == host,
            })
            .collect();
        matching.sort_by(|a, b| target_order(&a.target, &b.target));
        let layers = matching
            .into_iter()
            .map(|o| {
                (o.apply)(&mut value);
                o.target.name()
            })
            .collect();
        (value, layers)
    }
}

impl<THost: Display, TTag> Inventory<THost, TTag> {
    /// Check that no two hosts and no two jobs have the same name.
    ///
    /// # Errors
    ///
    /// Naming the first duplicate found.
    pub fn check(&self) -> Result<()> {
        let hosts: Vec<String> = self.hosts.iter().map(|entry| entry.host.to_string()).collect();
        if let Some(name) = first_duplicate(&hosts) {
            bail!("two hosts are named {name:?}");
        }
        let jobs: Vec<String> = self.jobs.iter().map(|job| job.name.to_lowercase()).collect();
        if let Some(name) = first_duplicate(&jobs) {
            bail!("two jobs are named {name:?}");
        }
        Ok(())
    }
}

fn first_duplicate(names: &[String]) -> Option<&String> {
    names
        .iter()
        .enumerate()
        .find(|(index, name)| names.iter().skip(index + 1).any(|other| other.eq_ignore_ascii_case(name)))
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::Inventory;
    use crate::JobContext;

    mod first {
        crate::config! {
            #[derive(Debug, Default)]
            pub struct SameConfig {
                pub port: u16,
            }
        }
    }

    mod second {
        crate::config! {
            #[derive(Debug, Default)]
            pub struct SameConfig {
                pub port: u16,
            }
        }
    }

    async fn uses_first(_ctx: &mut JobContext<'_, String, String>, _config: first::SameConfig) -> Result<()> {
        Ok(())
    }

    async fn uses_second(_ctx: &mut JobContext<'_, String, String>, _config: second::SameConfig) -> Result<()> {
        Ok(())
    }

    #[test]
    fn a_shared_short_name_needs_the_full_name() {
        let inventory = Inventory::new(Vec::new())
            .job("a", uses_first)
            .job("b", uses_first)
            .job("c", uses_second);
        let error = inventory.override_named("SameConfig", "port", "1").err().unwrap();
        assert!(error.to_string().contains("more than one config"), "{error}");
        let full = format!("{}::first::SameConfig", module_path!());
        assert!(inventory.override_named(&full, "port", "1").is_ok(), "the full name is enough");
    }
}
