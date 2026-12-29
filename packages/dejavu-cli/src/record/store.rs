use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};

use super::RunRecord;

/// Saved runs: one JSON file each, in `.dejavu/runs` under the working directory.
pub struct RunStore {
    dir: PathBuf,
}

/// A run read back from the store.
pub struct SavedRun {
    /// Its file name without `.json`, such as `20261220-101530-123-update_motd`.
    pub id: String,
    pub record: RunRecord,
}

impl RunStore {
    pub fn new() -> Self {
        Self {
            dir: PathBuf::from(".dejavu/runs"),
        }
    }

    /// Save `record`, over an earlier save of the same run. Gives its id.
    pub fn save(&self, record: &RunRecord) -> Result<String> {
        let id = run_id(record);
        fs::create_dir_all(&self.dir).with_context(|| format!("creating {}", self.dir.display()))?;
        let path = self.dir.join(format!("{id}.json"));
        let json = serde_json::to_vec_pretty(record)?;
        fs::write(&path, json).with_context(|| format!("saving the run to {}", path.display()))?;
        Ok(id)
    }

    /// Every saved run, newest first.
    pub fn list(&self) -> Result<Vec<SavedRun>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err).with_context(|| format!("reading {}", self.dir.display())),
        };
        let mut runs = Vec::new();
        for entry in entries {
            let path = entry?.path();
            let Some(id) = path
                .extension()
                .filter(|extension| *extension == "json")
                .and_then(|_| path.file_stem())
                .and_then(|stem| stem.to_str())
            else {
                continue;
            };
            let text = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let record = serde_json::from_slice(&text)
                .with_context(|| format!("{} is not a saved run; delete it", path.display()))?;
            runs.push(SavedRun {
                id: id.to_owned(),
                record,
            });
        }
        runs.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(runs)
    }

    /// Delete the saved run `id`.
    pub fn delete(&self, id: &str) -> Result<()> {
        let path = self.dir.join(format!("{id}.json"));
        fs::remove_file(&path).with_context(|| format!("deleting {}", path.display()))
    }

    /// Delete every saved run. Gives how many there were.
    pub fn clear(&self) -> Result<usize> {
        let runs = self.list()?;
        for run in &runs {
            self.delete(&run.id)?;
        }
        Ok(runs.len())
    }

    /// The newest run, the newest run of a job, or the run with an id that
    /// starts with `wanted`.
    pub fn find(&self, wanted: Option<&str>) -> Result<SavedRun> {
        let runs = self.list()?;
        if runs.is_empty() {
            bail!("no saved runs in {}", self.dir.display());
        }
        let found = runs.into_iter().find(|run| {
            wanted.is_none_or(|wanted| run.id.starts_with(wanted) || run.record.job.eq_ignore_ascii_case(wanted))
        });
        found.with_context(|| {
            format!(
                "no saved run of a job or with an id starting {:?}; see list-runs",
                wanted.unwrap_or_default()
            )
        })
    }
}

/// When the run started, to the millisecond, and its job; so ids sort by time.
fn run_id(record: &RunRecord) -> String {
    let started = record.started;
    let job: String = record
        .job
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    format!(
        "{}-{:03}-{job}",
        started.strftime("%Y%m%d-%H%M%S"),
        started.subsec_millisecond()
    )
}
