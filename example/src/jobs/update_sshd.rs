//! Example job to configure sshd.

use anyhow::Result;
use dejavu::JobContext;
use dejavu_std::{CommandOpts, FileOpts, FileState, command, confirm, file, template, vars};

dejavu::config! {
    /// The variables of this job. Override them in the inventory, or with
    /// `-e SshdConfig.port=2200` on the command line.
    #[derive(Debug)]
    pub struct SshdConfig {
        pub port: u16,
        pub allowed_users: Vec<String>,
        /// Whether to reload sshd where its config changed; asked for once
        /// per run where no override sets it.
        pub reload: Option<bool>,
    }
}

impl Default for SshdConfig {
    fn default() -> Self {
        Self {
            port: 22,
            allowed_users: vec!["root".into()],
            reload: None,
        }
    }
}

const TARGET_SSHD_CONFIG: &str = "/etc/ssh/sshd_config";
const TARGET_DROP_IN_DIR: &str = "/etc/ssh/sshd_config.d";
const TARGET_DROP_IN: &str = "dejavu.conf";

/// Writes `/etc/ssh/sshd_config` and our drop-in from the templates, removes
/// any other drop-in, and reloads sshd if anything changed and the user agrees.
/// `-e SshdConfig.reload=yes` agrees without asking.
pub async fn update_sshd(ctx: &mut JobContext<'_>, config: SshdConfig) -> Result<()> {
    // An invalid sshd_config is never put in place.
    let validated = FileOpts {
        validate: Some("sshd -t -f %s".into()),
        ..FileOpts::default()
    };
    let vars = vars! { port = config.port };
    let main = template!(ctx, "templates/sshd_config", TARGET_SSHD_CONFIG, &vars, validated).await?;

    // Only our drop-in, so every host ends up the same.
    let only_ours = FileState::DirectoryOnly(vec![TARGET_DROP_IN.into()]);
    let dir = file(ctx, TARGET_DROP_IN_DIR, only_ours, FileOpts::default()).await?;

    let vars = vars! { users = config.allowed_users.join(",") };
    let dest = format!("{TARGET_DROP_IN_DIR}/{TARGET_DROP_IN}");
    let drop_in = template!(ctx, "templates/sshd_drop_in_config", &dest, &vars, FileOpts::default()).await?;

    // A drop-in cannot be checked on its own, so check the whole config, on
    // every run: a broken config keeps failing the job until it is fixed.
    let check = CommandOpts {
        read_only: true,
        ..CommandOpts::default()
    };
    command(ctx, "sshd -t", check).await?;
    let changed = main.changed() || dir.changed() || drop_in.changed();
    if changed && confirm(ctx, "Reload sshd where its config changed?", |c: &SshdConfig| &c.reload).await? {
        command(ctx, "systemctl reload ssh", CommandOpts::default()).await?;
    }
    Ok(())
}
