//! An SSH connection to a host, built on russh.

use std::cell::Cell;
use std::future::{self, Future};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use russh::keys::known_hosts::{known_host_keys_path, learn_known_hosts_path};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate, load_secret_key};
use russh::{ChannelMsg, Disconnect, Sig, client};

use crate::command::{HostCommand, HostCommandOutput, HostExitStatus};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How to reach and log in to a host.
#[derive(Clone)]
pub struct SshConfig {
    /// The host name or address to connect to.
    pub host: String,
    /// The SSH port, usually 22.
    pub port: u16,
    /// The user to log in as.
    pub user: String,
    /// The private key file to log in with.
    pub private_key: PathBuf,
    /// The `known_hosts` file the host key is checked against.
    pub known_hosts: PathBuf,
    /// Trust and record the host key if this host has not been seen before.
    /// A key that differs from the recorded one is always rejected.
    pub accept_new_host_key: bool,
}

/// Called with every command an [`SshClient`] has run, and its output.
pub type CommandObserver = Box<dyn Fn(&HostCommand, &HostCommandOutput)>;

/// A host key that was not known before, and was recorded on connecting.
#[derive(Clone)]
pub struct LearnedHostKey {
    /// The key's SHA-256 fingerprint.
    pub fingerprint: String,
    /// The `known_hosts` file it was recorded in.
    pub known_hosts: PathBuf,
}

/// An open SSH connection.
pub struct SshClient {
    config: SshConfig,
    session: client::Handle<HostKeyVerifier>,
    observer: Option<CommandObserver>,
    /// Whether the observer sees commands without their output.
    output_hidden: Cell<bool>,
    learned_host_key: Option<LearnedHostKey>,
}

impl SshClient {
    /// How this connection reached and logged in to its host.
    #[must_use]
    pub const fn config(&self) -> &SshConfig {
        &self.config
    }

    /// The host key this connection recorded as new, if it did.
    #[must_use]
    pub const fn learned_host_key(&self) -> Option<&LearnedHostKey> {
        self.learned_host_key.as_ref()
    }

    /// Connect to the host `target` names and log in with its key. A new host
    /// key is recorded only once the login has succeeded.
    ///
    /// # Errors
    ///
    /// If the key cannot be loaded, the host cannot be reached within ten
    /// seconds, its host key is not trusted, it rejects the key, or a new host
    /// key cannot be recorded.
    pub async fn connect(target: &SshConfig) -> Result<Self> {
        let key = load_secret_key(&target.private_key, None)
            .with_context(|| format!("loading private key {}", target.private_key.display()))?;

        let config = Arc::new(client::Config {
            keepalive_interval: Some(Duration::from_secs(15)),
            ..Default::default()
        });
        let new_key = Arc::new(OnceLock::new());
        let verifier = HostKeyVerifier {
            host: target.host.clone(),
            port: target.port,
            known_hosts: target.known_hosts.clone(),
            accept_new: target.accept_new_host_key,
            new_key: Arc::clone(&new_key),
        };

        let address = (target.host.as_str(), target.port);
        let connecting = client::connect(config, address, verifier);
        let mut session = tokio::time::timeout(CONNECT_TIMEOUT, connecting)
            .await
            .context("timed out")
            .flatten()
            .with_context(|| format!("connecting to {}:{}", target.host, target.port))?;

        // Only matters for RSA keys: pick the best signature hash the server supports.
        let rsa_hash = session.best_supported_rsa_hash().await?.flatten();
        let auth = session
            .authenticate_publickey(
                &target.user,
                PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash),
            )
            .await?;
        if !auth.success() {
            bail!("server rejected the key for user {:?}", target.user);
        }

        let learned_host_key = new_key.get().map(|key| learn(target, key)).transpose()?;
        Ok(Self {
            config: target.clone(),
            session,
            observer: None,
            output_hidden: Cell::new(false),
            learned_host_key,
        })
    }

    /// Call `observer` after every command that runs to the end.
    pub(crate) fn set_observer(&mut self, observer: CommandObserver) {
        self.observer = Some(observer);
    }

    /// Whether to hide the output of the commands that follow from the observer.
    pub(crate) fn hide_output(&self, hidden: bool) {
        self.output_hidden.set(hidden);
    }

    /// Run a command as [`Self::exec`] does, but log only the command and how
    /// it ended, not its output. For reading what must not be seen but is no
    /// [`Secret`](crate::Secret) yet, such as a file with an old password.
    ///
    /// # Errors
    ///
    /// As [`Self::exec`] does.
    pub async fn exec_unlogged(&self, command: &HostCommand) -> Result<HostCommandOutput> {
        let hidden = self.output_hidden.replace(true);
        let output = self.exec(command).await;
        self.output_hidden.set(hidden);
        output
    }

    /// Disconnect from the host.
    ///
    /// # Errors
    ///
    /// If the disconnect message cannot be sent.
    pub async fn close(&self) -> Result<()> {
        self.session
            .disconnect(Disconnect::ByApplication, "", "en")
            .await?;
        Ok(())
    }

    /// Run a command. A non-zero exit status is not an error here.
    ///
    /// # Errors
    ///
    /// If the connection fails, or the command ends without an exit status.
    pub async fn exec(&self, command: &HostCommand) -> Result<HostCommandOutput> {
        self.exec_with_input(command, &[]).await
    }

    /// Run a command with `input` as its stdin. A non-zero exit status is
    /// not an error here.
    ///
    /// All of `input` is sent before any output is read, so this suits commands
    /// that read their input before writing much, such as `cat > file`.
    ///
    /// # Errors
    ///
    /// If the connection fails, or the command ends without an exit status.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "`ChannelMsg` is non-exhaustive and no other message matters here"
    )]
    pub async fn exec_with_input(&self, command: &HostCommand, input: &[u8]) -> Result<HostCommandOutput> {
        let mut channel = self.session.channel_open_session().await?;
        channel.exec(true, command.wire()).await?;
        if !input.is_empty() {
            channel.data(input).await?;
        }
        channel.eof().await?;

        let mut status = None;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        // Output may still arrive after the exit status, so read until the channel closes.
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => status = Some(HostExitStatus::Code(exit_status)),
                ChannelMsg::ExitSignal { signal_name, .. } => {
                    status = Some(HostExitStatus::Signal(signal_text(&signal_name)));
                }
                _ => {}
            }
        }

        let output = HostCommandOutput {
            status: status.context("command ended without an exit status")?,
            stdout,
            stderr,
        };
        if let Some(observer) = &self.observer {
            if self.output_hidden.get() {
                observer(command, &hidden_output(&output));
            } else {
                observer(command, &output);
            }
        }
        Ok(output)
    }
}

/// What the log shows of an output that is hidden.
fn hidden_output(output: &HostCommandOutput) -> HostCommandOutput {
    let hide = |text: &[u8]| if text.is_empty() { Vec::new() } else { b"(hidden)\n".to_vec() };
    HostCommandOutput {
        status: output.status.clone(),
        stdout: hide(&output.stdout),
        stderr: hide(&output.stderr),
    }
}

fn signal_text(signal: &Sig) -> String {
    // russh keeps the signal's name private; Debug gives it for the others.
    if let Sig::Custom(name) = signal {
        name.clone()
    } else {
        format!("{signal:?}")
    }
}

/// Record `key` as the host key of `target`.
fn learn(target: &SshConfig, key: &PublicKey) -> Result<LearnedHostKey> {
    learn_known_hosts_path(&target.host, target.port, key, &target.known_hosts)
        .with_context(|| format!("writing {}", target.known_hosts.display()))?;
    Ok(LearnedHostKey {
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        known_hosts: target.known_hosts.clone(),
    })
}

struct HostKeyVerifier {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    accept_new: bool,
    /// A key not seen before, to record once the login has succeeded.
    new_key: Arc<OnceLock<PublicKey>>,
}

impl client::Handler for HostKeyVerifier {
    type Error = anyhow::Error;

    fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> impl Future<Output = Result<bool>> + Send {
        future::ready(self.verify(server_public_key))
    }
}

impl HostKeyVerifier {
    /// Trust `presented` if `known_hosts` records it for this host, or keep it
    /// to record if the host is new and new keys are accepted.
    fn verify(&self, presented: &PublicKeyOrCertificate) -> Result<bool> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = presented else {
            bail!("host certificates are not supported");
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256);
        let file = self.known_hosts.display();

        let recorded = known_host_keys_path(&self.host, self.port, &self.known_hosts)
            .with_context(|| format!("reading {file}"))?;
        if recorded.iter().any(|(_, known)| known == key) {
            return Ok(true);
        }
        if !recorded.is_empty() {
            bail!("HOST KEY MISMATCH: got {fingerprint}, which is not the key recorded in {file}");
        }
        if !self.accept_new {
            bail!("unknown host key {fingerprint}; accept new host keys to trust it");
        }

        if self.new_key.set(key.clone()).is_err() {
            bail!("the host presented a second key");
        }
        Ok(true)
    }
}
