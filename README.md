# dejavu

Configure servers over SSH with plain Rust.

You describe your servers and what should be on them in a small Rust program.
dejavu connects to every host at once, changes only what differs, and shows
you what it did. If you know Ansible, think of it as playbooks written as async
Rust functions, with the compiler checking them.

There is nothing to install. Your setup is a normal Cargo project, and you run
it with `cargo run`. The [example](example/) is a complete one, so start there.

## Get started

You need Rust 1.89 or newer, and Podman to run the test hosts. Docker may work,
but the test hosts boot systemd, which Podman handles best.

**1. Start four test hosts**

```sh
cd example
podman compose up -d --build
```

These are Debian containers that listen for SSH on ports 2222 to 2225. They
trust a test key that is committed in [test-host/](example/test-host/), so
there is nothing to set up.

**2. Run it**

```sh
cargo run
```

This opens the interactive view. Pick a job, such as `update_sshd`, type
`remote` to select the four test hosts, and press `Ctrl+Y`. The keys you can use
are always listed at the bottom of the screen.

Run the same job a second time. It reports no changes, because the hosts are
already as the job describes them.

To run jobs on your own machine too, see [Your own machine](#your-own-machine).

## Commands

Always run them from the project directory (`example/`). Everything after `--`
goes to dejavu rather than to Cargo.

| Command | What it does |
| --- | --- |
| `cargo run` | Opens the interactive view |
| `cargo run -- list-hosts` | Lists the hosts with their address and tags |
| `cargo run -- list-jobs` | Lists the jobs and the configs they read |
| `cargo run -- show-config update_motd` | Shows the config each host gets, and which overrides set it |
| `cargo run -- job update_motd` | Runs a job on every host |
| `cargo run -- job update_motd --limit remote` | Runs it only on some hosts or tags, comma-separated |
| `cargo run -- job update_sshd --step` | Shows each change and waits for your approval before applying it |
| `cargo run -- job update_motd --plain` | Prints the run as text and exits, for scripts and CI |
| `cargo run -- job update_motd -e MotdConfig.owner=Ana` | Sets a config field on every host, so the job does not ask for it |
| `cargo run -- list-runs` | Lists earlier runs |
| `cargo run -- load` | Opens the newest run again |

Every run is saved in `.dejavu/runs/` under the directory you run from. Add
`--help` to any command to see all its options.

## Your own machine

dejavu reaches every host over SSH, your own machine included. There is no
separate local mode. The example has a `Localhost` entry in
[main.rs](example/src/main.rs), commented out, that logs in to `127.0.0.1:22`
as you, with your key `~/.ssh/id_ed25519`. To use it, uncomment it, then:

1. Run an SSH server, such as `openssh-server`.
2. Let your key log in:
   `cat ~/.ssh/id_ed25519.pub >> ~/.ssh/authorized_keys`
3. Check it with `ssh 127.0.0.1 true`, then run
   `cargo run -- job get_kernels --limit localhost`.

Jobs run as the user you log in as. The example jobs write to `/etc`, so they
fail on your machine unless you log in as root.

> **Careful:** `update_sshd` replaces your SSH server's config and removes
> its other drop-in files. Don't run it on your own machine unless you mean
> to.

## Concepts

You only need a few ideas to read the example.

- **Inventory**: everything dejavu knows about: your hosts, their configs and
  your jobs. It is built in [main.rs](example/src/main.rs).
- **Host**: one server and how to reach it over SSH. You declare hosts once with
  `dejavu::hosts!`.
- **Tag**: a label for a group of hosts, such as `production` or `database`.
  A host can have many tags. Each is a type, `pub struct Production;` with
  `impl Tag for Production {}`, so a misspelled one does not compile. List
  every tag you use on the inventory with `.tag(Production)`, lowest priority
  first. `Global`, `Local` and `Remote` are there already.
- **Job**: an async function that brings one host to the state you want. The
  same job runs on every selected host at the same time.
- **Config**: a struct with the values a job needs, such as a port number,
  marked `#[derive(Debug, Default, Config)]`. A job receives it already resolved for the
  host it runs on. An `Option` field that no override sets can be asked for
  while the job runs.
- **Override**: a change to a config for one tag or one host. Overrides apply
  in order: the config's default first, then the tags in the order you listed
  them, then the host itself. Later ones win.
- **Targets**: the hosts you picked for a run, either all of them or those
  matching `--limit`.
- **Run**: one job run on its targets. A run is saved, so you can open it again.
- **Step**: one change to a host, such as writing a file or running a command.
  Steps are what step mode asks you to approve and what the report counts as
  changes.

## Write a job

A job is an async function that takes `ctx`, the handle to the host it is
running on, and optionally its config.

```rust
// example/src/jobs/install_banner.rs
use anyhow::Result;
use dejavu::{Config, JobContext};
use dejavu_std::{FileOpts, FileState, file};

#[derive(Debug, Default, Config)]
pub struct BannerConfig {
    pub text: String,
}

pub async fn install_banner(ctx: &mut JobContext<'_>, config: BannerConfig) -> Result<()> {
    let contents = FileState::Contents(format!("{}\n", config.text).into());
    file(ctx, "/etc/issue.net", contents, FileOpts::default()).await?;
    Ok(())
}
```

Then add it in two places:

1. Add `pub mod install_banner;` to [jobs/mod.rs](example/src/jobs/mod.rs).
2. Add the job to the inventory in [main.rs](example/src/main.rs), along with
   any overrides it needs:

```rust
.override_config(Production, |c: &mut BannerConfig| c.text = "Production. Be careful.".into())
.job("install_banner", install_banner)
```

Check that the config looks right with `cargo run -- show-config install_banner`,
then run the job. `-e BannerConfig.text=Hello` sets a field on every host for
one run, over the inventory's overrides.

To ask whoever runs the job for a value, make the field an `Option` and read it
with `prompt`, `confirm` or `select`. It is asked for only where no override,
including `-e`, set it, and once per run for every host that needs it:

```rust
let owner = prompt(ctx, "Who looks after these hosts?", |c: &MotdConfig| &c.owner).await?;
```

### Passwords and other secrets

Make the field a `Secret`. It is then not shown while it is typed, and dejavu
writes `********` wherever its text would appear: in the run's log, diffs,
commands, their output, errors and `show-config`.

```rust
/// Asked for where no override sets it.
pub password: Option<Secret>,
```

```rust
let password = prompt(ctx, "Password of the app user?", |c: &AppConfig| &c.password).await?;
let conf = Template::new(include_str!("../../templates/app.conf")).set("password", password);
template(ctx, conf, "/etc/app.conf", FileOpts { mode: 0o600, ..FileOpts::default() }).await?;
```

- **Changing a secret, such as escaping it, makes a new text.** Use `map`, so
  that is masked too: `password.map(|text| text.replace('\'', "''"))`.
- **Give it to a command on stdin**, with `stdin` in its `CommandOpts`. A
  command line can be seen by other users of the host. `password.reveal()`
  gives the real text.
- **When a file with a secret changes, its old contents are not shown**, as
  they may hold the old secret.
- **For what dejavu cannot know is secret**, such as a file full of passwords
  or a key made on the host, set `no_log: true` in the `FileOpts` or
  `CommandOpts`. The log then shows what ran and how it ended, but no diff,
  output or error details.
- **`-e AppConfig.password=...` ends up in your shell's history.** Prefer to be
  asked.

### What a job can use

The building blocks are in `dejavu_std`:

| Function | What it does |
| --- | --- |
| `file(ctx, path, state, opts)` | Makes sure a path has the given contents, is a directory, holds only some files, or is absent |
| `copy(ctx, include_bytes!("..."), remote, opts)` | Copies a file from your project to the host |
| `template(ctx, template, remote, opts)` | Writes a file with its `{name}` placeholders filled in: `Template::new(include_str!("...")).set("port", 22)` |
| `check(ctx, "sshd", &["-t"])` | Runs a program that only looks at the host, and returns its output. Never counts as a change |
| `run(ctx, "systemctl", &["reload", "ssh"])` | Runs a program that changes the host. Always counts as a change |
| `command(ctx, "a \| b", opts)` | Runs a shell command line, or a program with options such as a directory or stdin |
| `prompt`, `confirm`, `select` | Read an `Option` config field, and ask for it once per run if no override set it |
| `debug(ctx, "text")` | Writes a line to the run's log |

`include_str!` and `include_bytes!` are Rust's own: they build the file into
your program, so it is found whatever directory you run from. The path is
relative to the `.rs` file you write it in, and a wrong one does not compile.
Change a template and `cargo run` rebuilds.

`file`, `copy` and `template` return an outcome with `.changed()`, so you can
act only when something actually changed.

`FileOpts` says who owns the file and who may use it. Set only what you care
about:

```rust
let sudoers = FileOpts {
    owner: "root",
    group: "root",
    mode: 0o440,
    validate: "visudo -cqf %s",
    ..FileOpts::default()
};
```

| Left out | New file | Existing file |
| --- | --- | --- |
| `owner`, `group` | The user of the SSH login | Stay as they are |
| `mode` | What the host gives new files, usually `0644` | Stays as it is |
| `validate` | No check | No check |

`validate` runs a command on the new contents before they replace the file, with
`%s` as their path. If it fails, the old file stays. An empty owner or a mode of
`0` is the same as leaving it out, so check values that come from a config.

From `ctx` you can also read the host's tags, the whole inventory and the run's
targets. One job can run another by calling it: see
[update_host.rs](example/src/jobs/update_host.rs).

### Sharing data between hosts

Hosts in a run can collect data together. Make a type that implements
`dejavu::Shared`, add to it with `ctx.shared(...)`, and call `ctx.sync()` to
wait until every host has added its part. Then one host can print the
result. [get_kernels.rs](example/src/jobs/get_kernels.rs) shows the whole
pattern.

## Collections

A collection is a crate that shares jobs, steps and their configs, such as
everything needed to run PostgreSQL. It is a normal Rust library, so you add
it like any other dependency.

The example uses one: [example/collection/](example/collection/), named
`dejavu-team`, gives a team an account on every host. Run
`cargo run -- job setup_team` twice, and see how [main.rs](example/src/main.rs)
adds it and [update_host.rs](example/src/jobs/update_host.rs) calls it.

### Use a collection

Add it with Cargo, from crates.io, git or a folder:

```sh
cargo add dejavu-team
cargo add dejavu-team --git https://example.com/dejavu-team
cargo add dejavu-team --path collection
```

Then add the jobs you want to the inventory, under any name, and override
their configs as you do your own. Every job is in the collection's `jobs`
module, so typing `dejavu_team::jobs::` in your editor lists them.

```rust
use dejavu_team::{TeamConfig, jobs};

Inventory::new(Host::all())
    .override_config(Global, |c: &mut TeamConfig| c.members = vec!["ana".into(), "bo".into()])
    .job("setup_team", jobs::setup_team)
```

Its steps are functions you call from your own jobs, like those of
`dejavu_std`: `dejavu_team::steps::user(ctx, "deploy", UserOpts::default()).await?`.

If two configs have the same name, `-e` asks for the full one, such as
`-e dejavu_team::jobs::setup_team::TeamConfig.members=ana`.

### Write a collection

Make a library crate that depends on `dejavu` and `dejavu-std`, named
`dejavu-<name>` by convention, with its files next to its `Cargo.toml`. Copy
[example/collection/](example/collection/) to start:

```
collection/
  Cargo.toml
  README.md                what it has, for its users
  src/lib.rs               exports the jobs, steps and configs
  src/jobs/mod.rs          lists the jobs, and nothing else
  src/jobs/setup_team.rs   a job and its config
  src/steps/account.rs     steps for users too: user and group
  templates/team.sh        built into the program, private
```

A job that grows gets a folder of its own, with everything only it uses:

```
src/
  jobs/
    mod.rs
    setup_cluster/
      mod.rs            the job: its stages in order, so read this first
      config.rs         its config
      tasks/            its stages, private to it
        packages.rs
        primary.rs
        standby.rs
      steps/            small actions several of its tasks use
        psql.rs
  tasks/                only what several jobs share
  steps/                only what several jobs share, or users may call
```

- **Code lives in the job that uses it**, and moves up to `src/` only when a
  second job needs it. So what is in `src/tasks/` is shared, and a change to it
  affects several jobs.
- **`jobs` exports only jobs.** Export configs from `lib.rs`, and keep `tasks`
  private, so nobody adds half a job to their inventory.

- **Export a tag for what only some hosts are**, such as which run the
  database: `pub struct PostgresNode;` with `impl Tag for PostgresNode {}`.
  Users import it, list it with `.tag(PostgresNode)` and give it to their
  hosts. Your jobs can look for it with `ctx.has_tag(PostgresNode)`.
- **Put every other difference between hosts in a config**, which the user
  overrides by tag or host. A field's type must implement `dejavu::FromArg`;
  implement it for your own enums.
- **Give configs names that are unique**, such as `PostgresConfig` rather
  than `Config`, so `-e` needs no full name.
- **Files stay private.** `include_str!` and `include_bytes!` build them into
  the program from the collection's own folder. Users cannot replace them, so make
  anything that should differ a config field.
- **Steps** are written as [dejavu-std's lib.rs](packages/dejavu-std/src/lib.rs)
  describes, and exported as functions.
- **Lints:** jobs and steps are futures that are not `Send`, so add
  `#![expect(clippy::future_not_send, reason = "...")]` to `lib.rs` if you
  deny `clippy::nursery`.

## Good practice: make jobs safe to run again

The best job can run a hundred times in a row. The first run fixes the host,
and every run after it changes nothing. This property is called idempotence.
It is what lets you run a job on all your hosts without worrying.

1. **Describe the result, not the actions.** Use `file`, `copy` and `template`
   to say what a file should contain. Avoid shell commands like `echo ... >> file`,
   which append again on every run.
2. **Treat `run` and `command` as a last resort.** dejavu cannot tell whether a
   command changed anything, so they always count as a change. If a command only
   looks, such as `uname -r`, use `check`, or set `read_only: true` in its
   `CommandOpts`.
3. **Check before you change.** If you must use a command, first look at the
   host with a read-only command, and only act when needed. Prefer commands
   that are safe to repeat, such as `mkdir -p` or `systemctl enable`.
4. **React to changes.** Restart or reload a service only when its config
   changed: `if outcome.changed() { ... }`. This replaces Ansible's handlers.
5. **Validate before replacing.** Use `FileOpts { validate: "sshd -t -f %s", .. }`
   for configs that can lock you out. A broken file is then never put in place.
6. **Own whole directories when you can.** `FileState::DirectoryOnly(names)`
   removes anything you did not put there, so old files do not linger.
7. **Keep values that change on every run out of files.** A timestamp in a
   template rewrites the file every time. The example motd does this on
   purpose, so you can see a change; real jobs should not.
8. **Put differences between hosts in configs and overrides.** Avoid code like
   `if host is X`. The job then stays the same everywhere, and `show-config`
   explains every value.
9. **Test by running twice.** On the second run the report should say nothing
   changed. If it does not, find out why.
10. **Step through risky changes.** Use `--step` to see each diff before it is
    applied, and `--limit` to try a job on one host before running it on all.

## Coming from Ansible

Most ideas map directly. The main difference is that everything is Rust code,
checked by the compiler before anything touches a host.

| Ansible | dejavu |
| --- | --- |
| Inventory file (INI or YAML) | `hosts!` and `Inventory` in `main.rs` |
| Group | Tag |
| `group_vars`, `host_vars` | A `Config` struct with overrides per tag or host |
| Playbook, role | Job: an async function |
| Task, module | Step: `file`, `copy`, `template`, `command` |
| `include_role`, `import_playbook` | Call the other job function |
| Jinja2 templates | `{name}` placeholders. Logic goes in Rust before the template |
| `register:` | The return value of the step |
| `when:` | `if` |
| `loop:` | `for` |
| Handlers, `notify:` | `if outcome.changed() { ... }` |
| Facts | Not gathered automatically. Read them with `check` |
| `no_log: true` | A `Secret` config field, or `no_log: true` in `FileOpts` or `CommandOpts` |
| `vars_prompt` | An `Option` config field read with `prompt`, `confirm` or `select` |
| `--limit` | `--limit` (hosts or tags) |
| `--check --diff` | `--step` shows each diff and waits for your approval |
| `run_once`, `delegate_to: localhost` | `Shared` values with `ctx.sync()` |
| `connection: local` | Over SSH to `127.0.0.1`, see [Your own machine](#your-own-machine) |
| `ansible-playbook site.yml` | `cargo run -- job site` |

Some things work differently:

- **`-e` sets one config field.** `-e Config.field=value` names the config
  and the field, such as `-e SshdConfig.port=2200`, and wins over the
  inventory's overrides. A list takes commas: `-e SshdConfig.allowed_users=root,ana`.
- **All targets run at the same time.** There are no `forks` and no `serial`.
- **One failure stops the run.** If a job fails on one host, the other hosts
  stop at their next step. A step that has started always finishes. A host
  that cannot be reached is only reported and does not stop the others.
- **No check mode.** dejavu does not pretend to run. Use `--step` to see the
  diffs and approve them one at a time instead.
- **Nothing to install.** No Python is needed on the hosts and no tool on your
  machine. You only need SSH and a shell on the hosts, and Cargo locally.

## Repository layout

| Path | What it is |
| --- | --- |
| [example/](example/) | A complete project with test hosts. Copy it to start your own |
| [example/collection](example/collection/) | A small collection the example uses. Copy it to start your own |
| [packages/dejavu](packages/dejavu/) | The engine: inventory, jobs, steps and SSH |
| [packages/dejavu-derive](packages/dejavu-derive/) | `#[derive(Config)]`, which `dejavu` exports |
| [packages/dejavu-std](packages/dejavu-std/) | Ready-made steps (`file`, `template`, `command`, ...) and questions |
| [packages/dejavu-apt](packages/dejavu-apt/) | Steps that manage Debian packages with apt |
| [packages/dejavu-systemd](packages/dejavu-systemd/) | Steps that manage systemd units |
| [packages/dejavu-cli](packages/dejavu-cli/) | The command line and the interactive view |

To start your own project, copy `example/`, fix the `path = ...` dependencies
in its `Cargo.toml` (drop `dejavu-team` and the `[workspace]` section if you
do not want the collection), and replace the hosts in `main.rs` with your own. Point
`private_key` at your own SSH key: the test key is public. To learn
how to write your own kind of step, read the docs at the top of
[dejavu-std's lib.rs](packages/dejavu-std/src/lib.rs).
