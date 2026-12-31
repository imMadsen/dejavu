# Changelog

## 0.2.0-dev

Almost every job needs changes to upgrade. What a job does on a host is the
same as before.

### Upgrading

| 0.1.0 | 0.2.0 |
| --- | --- |
| `JobContext<'_, THost, TTag>`, with `<THost, TTag>` and a `where` block on the function | `JobContext<'_>`, with neither |
| `dejavu::tags! { pub enum Tag { Production } }` | `pub struct Production;` and `impl Tag for Production {}`, listed with `Inventory::new(..).tag(Production)` |
| `Tag::Global`, `Tag::Local`, `Tag::Remote` | `dejavu::Global`, `dejavu::Local`, `dejavu::Remote`, which need no `.tag(..)` |
| `pub enum Host: Tag { A => ssh, [Tag::Production] }` | `pub enum Host { A => ssh, [Production] }` |
| `.override_(..)` | `.override_config(..)` |
| `ctx.host()`, and `entry.host` of an `InventoryHost` | `ctx.host_name()` and `entry.name` |
| `ctx.has_tag(&Tag::Production)` | `ctx.has_tag(Production)` |
| `dejavu::config! { #[derive(Debug, Default)] pub struct C { .. } }` | `#[derive(Debug, Default, Config)] pub struct C { .. }`, with `use dejavu::Config` |
| `template!(ctx, "templates/a.conf", dest, &vars! { port = 22 }, opts)` | `template(ctx, Template::new(include_str!("../templates/a.conf")).set("port", 22), dest, opts)` |
| `copy!(ctx, "files/a", dest, opts)` | `copy(ctx, include_bytes!("../files/a"), dest, opts)` |
| `FileOpts { owner: Some("root".into()), mode: Some(0o644), .. }` | `FileOpts { owner: "root", mode: 0o644, .. }` |
| `CommandOpts { chdir: Some("/srv".into()), .. }` | `CommandOpts { chdir: "/srv", .. }` |
| `command(ctx, "sshd -t", CommandOpts { read_only: true, .. })` | `check(ctx, "sshd", &["-t"])` |
| `command(ctx, "systemctl reload ssh", CommandOpts::default())` | `run(ctx, "systemctl", &["reload", "ssh"])` |
| `ServiceOpts { enabled: Some(true), masked: Some(false), .. }` | `ServiceOpts { at_boot: AtBoot::Enabled, mask: Mask::Unmasked, .. }` |
| `AptUpdateOpts { max_age: Some(duration) }` | `AptUpdateOpts { if_older_than: duration }` |
| `TemplateVars`, `render` | `Template`, with `set` and `render` |

- **`include_str!` and `include_bytes!` paths are relative to the `.rs` file**,
  not to the `Cargo.toml` as before.
- **Overrides of later `.tag(..)`s win over earlier ones**, as the order of the
  `Tag` enum did. A tag that is used but not listed is an error at startup.
- **An empty text, or a mode of `0`, means "leave it as it is"** in options, as
  `None` did.
- `command` still takes a shell command line, so existing calls with pipes or
  `quote` keep working.

### Added

- **Secrets.** A `Secret` is masked in everything a run logs, and is not shown
  while it is typed. Use it as the type of a config field. Change one with
  `map`, so the result is masked too. See "Passwords and other secrets" in the
  [README](README.md).
- `no_log` in `FileOpts` and `CommandOpts`, for output and contents that dejavu
  cannot tell are secret. `Step::no_log` does the same for your own steps.
- `stdin` in `CommandOpts`, which is never logged.
- `check` and `run`, which take a program and its arguments. Nothing in them
  needs quoting.
- `HostCommand::args`, and `command` takes a `HostCommand` as well as a text.
- Tags are types, so a collection can export its own.
- `SshClient::exec_unlogged`, `mask` and `has_secret`, for your own steps.

### Changed

- Collections export their jobs from a `jobs` module, and a larger job has a
  folder with its own tasks. See "Write a collection" in the [README](README.md).
- The log shows the destination of a template or copied file, no longer its
  source.
- When a file with a `Secret` in it changes, its diff hides the old contents.

### Fixed

- A password was shown while it was typed, and could end up in the saved run
  under `.dejavu/runs`. **Runs saved by 0.1.0 may still hold one:** delete them
  with `rm -r .dejavu/runs`.

## 0.1.0-dev

The first release.
