use super::*;

fn status(load: &str, active: &str, file: &str) -> UnitStatus {
    UnitStatus {
        load: load.to_owned(),
        active: active.to_owned(),
        file: file.to_owned(),
        needs_reload: false,
    }
}

fn step(state: ServiceState, opts: ServiceOpts) -> ServiceStep {
    ServiceStep {
        name: "nginx".to_owned(),
        state,
        opts,
    }
}

fn enabled(on: bool) -> ServiceOpts {
    ServiceOpts {
        at_boot: if on { AtBoot::Enabled } else { AtBoot::Disabled },
        ..ServiceOpts::default()
    }
}

#[test]
fn does_nothing_when_already_there() {
    let running = status("loaded", "active", "enabled");
    assert_eq!(step(ServiceState::Started, enabled(true)).converge(&running).unwrap(), Vec::new());
    let stopped = status("loaded", "failed", "disabled");
    assert_eq!(step(ServiceState::Stopped, enabled(false)).converge(&stopped).unwrap(), Vec::new());
}

#[test]
fn enables_before_starting() {
    let stopped = status("loaded", "inactive", "disabled");
    assert_eq!(step(ServiceState::Started, enabled(true)).converge(&stopped).unwrap(), vec![
        ServiceAction::Enable,
        ServiceAction::Start,
    ]);
}

#[test]
fn restarts_and_reloads_every_time() {
    let running = status("loaded", "active", "enabled");
    let stopped = status("loaded", "inactive", "enabled");
    let restart = step(ServiceState::Restarted, ServiceOpts::default());
    assert_eq!(restart.converge(&running).unwrap(), vec![ServiceAction::Restart]);
    let reload = step(ServiceState::Reloaded, ServiceOpts::default());
    assert_eq!(reload.converge(&running).unwrap(), vec![ServiceAction::Reload]);
    assert_eq!(reload.converge(&stopped).unwrap(), vec![ServiceAction::Start]);
}

#[test]
fn leaves_static_units_alone() {
    let unit = status("loaded", "inactive", "static");
    assert_eq!(step(ServiceState::Any, enabled(true)).converge(&unit).unwrap(), Vec::new());
    assert_eq!(step(ServiceState::Any, enabled(false)).converge(&unit).unwrap(), Vec::new());
}

#[test]
fn stops_before_masking() {
    let running = status("loaded", "active", "enabled");
    let opts = ServiceOpts {
        mask: Mask::Masked,
        ..ServiceOpts::default()
    };
    assert_eq!(step(ServiceState::Stopped, opts).converge(&running).unwrap(), vec![
        ServiceAction::Stop,
        ServiceAction::Mask,
    ]);
}

#[test]
fn unmasks_and_reloads_first() {
    let mut masked = status("masked", "inactive", "masked");
    masked.needs_reload = true;
    let opts = ServiceOpts {
        mask: Mask::Unmasked,
        daemon_reload: true,
        ..ServiceOpts::default()
    };
    assert_eq!(step(ServiceState::Started, opts).prepare(&masked), vec![
        ServiceAction::DaemonReload,
        ServiceAction::Unmask,
    ]);
    assert_eq!(step(ServiceState::Started, ServiceOpts::default()).prepare(&masked), Vec::new());
}

#[test]
fn refuses_what_cannot_be() {
    let masked = status("masked", "inactive", "masked");
    step(ServiceState::Started, ServiceOpts::default()).converge(&masked).unwrap_err();
    let missing = status("not-found", "inactive", "");
    step(ServiceState::Started, ServiceOpts::default()).converge(&missing).unwrap_err();
    assert_eq!(step(ServiceState::Stopped, enabled(false)).converge(&missing).unwrap(), Vec::new());
    let opts = ServiceOpts {
        mask: Mask::Masked,
        at_boot: AtBoot::Enabled,
        daemon_reload: false,
    };
    step(ServiceState::Any, opts).check().unwrap_err();
}

#[test]
fn previews_the_result() {
    let stopped = status("loaded", "inactive", "disabled");
    let after = step(ServiceState::Started, enabled(true)).after(&stopped);
    assert_eq!(after, status("loaded", "active", "enabled"));
}

#[test]
fn summarizes() {
    let opts = ServiceOpts {
        daemon_reload: true,
        ..enabled(true)
    };
    assert_eq!(step(ServiceState::Started, opts).summary(), "systemd nginx (daemon-reload, enabled, started)");
    assert_eq!(step(ServiceState::Any, enabled(false)).summary(), "systemd nginx (disabled)");
}
