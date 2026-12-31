use anyhow::{Result, bail, ensure};
use dejavu::{JobContext, SshClient, Step, StepOutcome, StepPreview, quote};

use crate::{AptOutcome, apt_get, exec_checked};

/// What [`apt()`] makes of a list of packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageState {
    /// Installed, in any version. Installed packages are left as they are.
    Present,
    /// Installed, in the newest version the package lists offer. Run
    /// [`apt_update`](crate::apt_update) first to learn of new versions.
    Latest,
    /// Not installed. Their config files are kept, as `apt-get remove` does.
    Absent,
    /// Not installed, and their config files deleted, as `apt-get purge` does.
    Purged,
}

impl PackageState {
    /// The word for it in a step's summary.
    const fn name(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Latest => "latest",
            Self::Absent => "absent",
            Self::Purged => "purged",
        }
    }
}

/// How [`apt()`] installs packages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AptOpts {
    /// Install only the packages and what they need to work. By default apt
    /// also installs what they recommend, which is often more than you want.
    pub skip_recommends: bool,
}

/// Make a list of packages on the host match a [`PackageState`], installing
/// or removing only those that differ.
///
/// Step mode shows each package with its version before and after.
#[derive(Clone, Debug)]
pub struct AptStep {
    /// The package names, such as `nginx`, or `libc6:i386` for another
    /// architecture.
    pub packages: Vec<String>,
    /// What should be true of them.
    pub state: PackageState,
    /// How to install them.
    pub opts: AptOpts,
}

/// How dpkg has a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    /// Not installed, nor any of its files.
    NotInstalled,
    /// Removed, but its config files are still there.
    ConfigFiles,
    /// Installed and set up.
    Installed,
    /// Partly installed or removed, such as after a failed install.
    Broken,
}

/// A package as the host has it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Package {
    /// The name it was asked for by.
    name: String,
    /// How dpkg has it.
    status: Status,
    /// The installed version, empty if there is none.
    version: String,
    /// The version apt would install, if it was asked for and there is one.
    candidate: Option<String>,
}

impl Package {
    /// One line for step mode: the name and what the host has of it.
    fn line(&self) -> String {
        match self.status {
            Status::NotInstalled => format!("{} (not installed)", self.name),
            Status::ConfigFiles => format!("{} (config files only)", self.name),
            Status::Installed => format!("{} {}", self.name, self.version),
            Status::Broken => format!("{} {} (half installed)", self.name, self.version),
        }
    }

    /// The line it will have after the step, in `state`.
    fn line_after(&self, state: PackageState) -> String {
        let candidate = self.candidate.as_deref().unwrap_or("(newest)");
        match (state, self.status) {
            (PackageState::Present, Status::Installed) | (PackageState::Purged, Status::NotInstalled) => {
                self.line()
            }
            (PackageState::Absent, Status::NotInstalled | Status::ConfigFiles) => self.line(),
            (PackageState::Present | PackageState::Latest, _) => format!("{} {candidate}", self.name),
            (PackageState::Absent, Status::Installed | Status::Broken) => {
                format!("{} (config files only)", self.name)
            }
            (PackageState::Purged, Status::ConfigFiles | Status::Installed | Status::Broken) => {
                format!("{} (not installed)", self.name)
            }
        }
    }

    /// Whether apt must act on it to bring it to `state`.
    fn needs(&self, state: PackageState) -> Result<bool> {
        Ok(match state {
            PackageState::Present => self.status != Status::Installed,
            PackageState::Latest => match (&self.candidate, self.status) {
                (Some(candidate), Status::Installed) => *candidate != self.version,
                (Some(_), Status::NotInstalled | Status::ConfigFiles | Status::Broken) => true,
                // Installed from elsewhere, such as a .deb file: keep it.
                (None, Status::Installed) => false,
                (None, Status::NotInstalled | Status::ConfigFiles | Status::Broken) => {
                    bail!("no version of {:?} can be installed; is the name right, and the package lists up to date?", self.name)
                }
            },
            PackageState::Absent => matches!(self.status, Status::Installed | Status::Broken),
            PackageState::Purged => self.status != Status::NotInstalled,
        })
    }
}

/// Fail unless `name` can be a Debian package name, optionally with an
/// architecture: lowercase letters, digits, `+`, `-`, `.` and `:`, starting
/// with a letter or digit. This also keeps names from being read as options.
fn check_name(name: &str) -> Result<()> {
    let valid_start = name.chars().next().is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
    let valid_rest = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ':'));
    ensure!(valid_start && valid_rest, "{name:?} is not a package name");
    Ok(())
}

/// A shell script that prints one line for each package:
/// name, dpkg's status, installed version and, if `candidates`, the version
/// apt would install, separated by tabs.
fn query_script(names: &[String], candidates: bool) -> String {
    let prefix = concat!(
        "q() { ",
        "s=$(dpkg-query -W -f='${db:Status-Abbrev}\\t${Version}\\n' \"$1\" 2>/dev/null | head -n 1); ",
        "[ -n \"$s\" ] || s=$(printf 'un \\t'); ",
        "c=; [ \"$2\" = 1 ] && c=$(apt-cache policy \"$1\" 2>/dev/null | sed -n 's/^ *Candidate: //p' | head -n 1); ",
        "printf '%s\\t%s\\t%s\\n' \"$1\" \"$s\" \"$c\"; ",
        "}",
    );
    let flag = if candidates { "1" } else { "0" };
    let calls: Vec<String> = names.iter().map(|name| ["; q", &quote(name), flag].join(" ")).collect();
    prefix.to_owned() + &calls.concat()
}

/// Read the output of [`query_script`].
fn parse_query(output: &str) -> Result<Vec<Package>> {
    output
        .lines()
        .map(|line| {
            let mut fields = line.splitn(4, '\t');
            let (Some(name), Some(abbrev), Some(version), Some(candidate)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                bail!("cannot read the package query output {line:?}");
            };
            let status = match abbrev.chars().nth(1) {
                Some('i') => Status::Installed,
                Some('c') => Status::ConfigFiles,
                Some('n') | None => Status::NotInstalled,
                Some(_) => Status::Broken,
            };
            let candidate = Some(candidate).filter(|candidate| !candidate.is_empty() && *candidate != "(none)");
            Ok(Package {
                name: name.to_owned(),
                status,
                version: version.to_owned(),
                candidate: candidate.map(str::to_owned),
            })
        })
        .collect()
}

impl AptStep {
    /// What the host has of each package, in the order of [`Self::packages`].
    async fn query(&self, client: &SshClient, candidates: bool) -> Result<Vec<Package>> {
        for name in &self.packages {
            check_name(name)?;
        }
        let command = dejavu::HostCommand::shell(&query_script(&self.packages, candidates));
        let output = exec_checked(client, &command, "looking up packages").await?;
        let packages = parse_query(&output)?;
        ensure!(
            packages.len() == self.packages.len(),
            "looked up {} packages but got {} back",
            self.packages.len(),
            packages.len()
        );
        Ok(packages)
    }
}

/// One line for each package, for step mode.
fn lines<TLines: Iterator<Item = String>>(packages: TLines) -> String {
    packages.map(|line| line + "\n").collect()
}

impl Step for AptStep {
    type Output = AptOutcome;

    fn summary(&self) -> String {
        let recommends = if self.opts.skip_recommends { ", without recommends" } else { "" };
        format!("apt {} ({}{recommends})", self.packages.join(" "), self.state.name())
    }

    async fn preview(&self, client: &SshClient) -> Result<Option<StepPreview>> {
        let packages = self.query(client, true).await?;
        Ok(Some(StepPreview {
            before: Some(lines(packages.iter().map(Package::line))),
            after: Some(lines(packages.iter().map(|package| package.line_after(self.state)))),
        }))
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<AptOutcome>> {
        let packages = self.query(client, self.state == PackageState::Latest).await?;
        let mut todo = Vec::new();
        for package in packages {
            if package.needs(self.state)? {
                todo.push(package.name);
            }
        }
        if todo.is_empty() {
            return Ok(StepOutcome {
                output: AptOutcome::default(),
                changed: false,
            });
        }
        let action = match self.state {
            PackageState::Present | PackageState::Latest => "install",
            PackageState::Absent => "remove",
            PackageState::Purged => "purge",
        };
        let mut command = apt_get();
        if self.opts.skip_recommends {
            command = command.arg("--no-install-recommends");
        }
        command = todo.iter().fold(command.arg(action), |command, name| command.arg(name));
        exec_checked(client, &command, &format!("apt-get {action} {}", todo.join(" "))).await?;
        Ok(StepOutcome {
            output: AptOutcome { packages: todo },
            changed: true,
        })
    }
}

/// Make `packages` on the job's host what `state` says. Only the packages
/// that differ are installed or removed, all in one `apt-get` run.
///
/// # Errors
///
/// If a name is not a package name, the SSH connection fails, a package to
/// install has no version in the package lists, or `apt-get` fails.
pub async fn apt(
    ctx: &mut JobContext<'_>,
    packages: &[&str],
    state: PackageState,
    opts: AptOpts,
) -> Result<AptOutcome> {
    ctx
        .step(AptStep {
            packages: packages.iter().map(|&name| name.to_owned()).collect(),
            state,
            opts,
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(status: Status, version: &str, candidate: Option<&str>) -> Package {
        Package {
            name: "nginx".to_owned(),
            status,
            version: version.to_owned(),
            candidate: candidate.map(str::to_owned),
        }
    }

    #[test]
    fn parses_each_status() {
        let output = "nginx\tii \t1.26\t1.27\ncurl\tun \t\t8.0\nvim\trc \t9.1\t\nbad\tiF \t2\t(none)\n";
        let packages = parse_query(output).unwrap();
        assert_eq!(packages.len(), 4);
        assert_eq!(packages[0], Package {
            name: "nginx".to_owned(),
            status: Status::Installed,
            version: "1.26".to_owned(),
            candidate: Some("1.27".to_owned()),
        });
        assert_eq!(packages[1].status, Status::NotInstalled);
        assert_eq!(packages[2].status, Status::ConfigFiles);
        assert_eq!(packages[2].candidate, None);
        assert_eq!(packages[3].status, Status::Broken);
        assert_eq!(packages[3].candidate, None);
    }

    #[test]
    fn rejects_short_lines() {
        parse_query("nginx\tii \n").unwrap_err();
    }

    #[test]
    fn decides_what_to_do() {
        let installed = package(Status::Installed, "1.26", Some("1.27"));
        assert!(!installed.needs(PackageState::Present).unwrap());
        assert!(installed.needs(PackageState::Latest).unwrap());
        assert!(installed.needs(PackageState::Absent).unwrap());
        assert!(installed.needs(PackageState::Purged).unwrap());

        let newest = package(Status::Installed, "1.27", Some("1.27"));
        assert!(!newest.needs(PackageState::Latest).unwrap());

        let removed = package(Status::ConfigFiles, "1.26", Some("1.27"));
        assert!(removed.needs(PackageState::Present).unwrap());
        assert!(!removed.needs(PackageState::Absent).unwrap());
        assert!(removed.needs(PackageState::Purged).unwrap());

        let missing = package(Status::NotInstalled, "", None);
        assert!(!missing.needs(PackageState::Absent).unwrap());
        assert!(!missing.needs(PackageState::Purged).unwrap());
        missing.needs(PackageState::Latest).unwrap_err();

        let local = package(Status::Installed, "1.0-local", None);
        assert!(!local.needs(PackageState::Latest).unwrap());
    }

    #[test]
    fn checks_names() {
        check_name("nginx").unwrap();
        check_name("libc6:i386").unwrap();
        check_name("g++").unwrap();
        check_name("-o").unwrap_err();
        check_name("Nginx").unwrap_err();
        check_name("").unwrap_err();
        check_name("a b").unwrap_err();
    }

    #[test]
    fn quotes_names_in_the_script() {
        let script = query_script(&["nginx".to_owned()], true);
        assert!(script.ends_with("; q nginx 1"), "{script}");
        let script = query_script(&["a b".to_owned()], false);
        assert!(script.ends_with("; q 'a b' 0"), "{script}");
    }
}
