use anyhow::{Result, ensure};
use dejavu::{HostCommand, SshClient};

use crate::exec_checked;

/// A unit as systemd has it, from `systemctl show`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitStatus {
    /// `LoadState`, such as `loaded`, `not-found` or `masked`.
    pub load: String,
    /// `ActiveState`, such as `active`, `inactive` or `failed`.
    pub active: String,
    /// `UnitFileState`, such as `enabled`, `disabled` or `static`. Empty for
    /// a unit without a file.
    pub file: String,
    /// Whether its file changed on disk since systemd last read it.
    pub needs_reload: bool,
}

impl UnitStatus {
    /// Whether there is no such unit.
    pub fn missing(&self) -> bool {
        self.load == "not-found"
    }

    /// Whether it is masked, so it cannot be started.
    pub fn masked(&self) -> bool {
        self.load == "masked" || matches!(self.file.as_str(), "masked" | "masked-runtime")
    }

    /// Whether it is running, or on its way up, so starting it does nothing.
    pub fn running(&self) -> bool {
        matches!(self.active.as_str(), "active" | "activating" | "reloading" | "refreshing")
    }

    /// Whether it is down, so stopping it does nothing. A missing unit is.
    pub fn stopped(&self) -> bool {
        self.missing() || matches!(self.active.as_str(), "inactive" | "failed" | "")
    }

    /// Whether it is enabled, so `systemctl disable` would change it.
    pub fn enabled(&self) -> bool {
        matches!(self.file.as_str(), "enabled" | "enabled-runtime")
    }

    /// Whether it can be enabled but is not. Units with no `[Install]`
    /// section, such as `static` or `generated` ones, can be neither.
    pub fn disabled(&self) -> bool {
        matches!(self.file.as_str(), "disabled" | "linked" | "linked-runtime")
    }

    /// The lines step mode shows for it.
    pub fn lines(&self) -> String {
        let file = if self.file.is_empty() { "(no unit file)" } else { &self.file };
        format!("load: {}\nactive: {}\nunit file: {file}\n", self.load, self.active)
    }
}

/// Read the output of `systemctl show -p ...`: one `Key=Value` a line.
pub fn parse_show(output: &str) -> Result<UnitStatus> {
    let mut status = UnitStatus::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.to_owned();
        match key {
            "LoadState" => status.load = value,
            "ActiveState" => status.active = value,
            "UnitFileState" => status.file = value,
            "NeedDaemonReload" => status.needs_reload = value == "yes",
            _ => {}
        }
    }
    ensure!(!status.load.is_empty(), "cannot read the systemctl output {output:?}");
    Ok(status)
}

/// Fail unless `name` can be a unit name, such as `nginx`, `nginx.service`
/// or `getty@tty1.service`. This also keeps names from being read as options.
pub fn check_name(name: &str) -> Result<()> {
    let valid = !name.is_empty()
        && !name.starts_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.' | '\\' | '@'));
    ensure!(valid, "{name:?} is not a unit name");
    Ok(())
}

/// What systemd has of the unit `name`.
pub async fn query(client: &SshClient, name: &str) -> Result<UnitStatus> {
    check_name(name)?;
    let command = ["LoadState", "ActiveState", "UnitFileState", "NeedDaemonReload"]
        .iter()
        .fold(HostCommand::new("systemctl").arg("show"), |command, property| {
            command.arg("-p").arg(property)
        })
        .arg("--")
        .arg(name);
    let output = exec_checked(client, &command, &format!("looking up {name}")).await?;
    parse_show(&output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_unit() {
        let output = "LoadState=loaded\nActiveState=active\nUnitFileState=enabled\nNeedDaemonReload=no\n";
        let status = parse_show(output).unwrap();
        assert_eq!(status, UnitStatus {
            load: "loaded".to_owned(),
            active: "active".to_owned(),
            file: "enabled".to_owned(),
            needs_reload: false,
        });
        assert!(status.running() && status.enabled() && !status.masked() && !status.stopped());
    }

    #[test]
    fn parses_a_missing_and_a_masked_unit() {
        let missing = parse_show("LoadState=not-found\nActiveState=unknown\nUnitFileState=static\n").unwrap();
        assert!(missing.missing() && missing.stopped() && !missing.disabled());
        let masked = parse_show("UnitFileState=masked\nLoadState=masked\nActiveState=inactive\n").unwrap();
        assert!(masked.masked() && !masked.enabled() && !masked.disabled());
    }

    #[test]
    fn rejects_unknown_output() {
        parse_show("nonsense\n").unwrap_err();
    }

    #[test]
    fn checks_names() {
        check_name("nginx").unwrap();
        check_name("getty@tty1.service").unwrap();
        check_name(r"dev-disk-by\x2duuid.device").unwrap();
        check_name("-x").unwrap_err();
        check_name("").unwrap_err();
        check_name("a b").unwrap_err();
        check_name("a;b").unwrap_err();
    }
}
