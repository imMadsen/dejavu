use std::any::{Any, TypeId};
use std::collections::HashMap;

use anyhow::{Context as _, Result, bail};

use crate::into_job::IntoJob;
use crate::job::Job;
use crate::ssh::SshConfig;
use crate::tags::{AnyTag, Global, Local, Remote, Tag};
use crate::vars::{Config, Vars as _, names_config, short_type_name};

/// The managed environment: its hosts with their tags, the overrides of their
/// configuration, and the jobs that can run on them.
pub struct Inventory {
    hosts: Vec<InventoryHost>,
    /// Every tag, lowest first: overrides of later ones win.
    tags: Vec<AnyTag>,
    overrides: HashMap<TypeId, Vec<Override>>,
    jobs: Vec<Job>,
}

/// A host of the inventory.
pub struct InventoryHost {
    /// Its name, such as `app-server`.
    pub name: String,
    /// How to reach it.
    pub ssh_config: SshConfig,
    /// Its tags, in the inventory's order.
    pub tags: Vec<AnyTag>,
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
struct Override {
    target: OverrideTarget,
    apply: ApplyFn,
}

/// Which hosts an override is for. Pass a [`Tag`](crate::Tag), or a host of
/// [`hosts!`](crate::hosts), in its place.
pub enum OverrideTarget {
    /// The hosts with this tag.
    Tag(AnyTag),
    /// The host with this name.
    Host(String),
}

impl<TTag: Tag> From<TTag> for OverrideTarget {
    fn from(tag: TTag) -> Self {
        Self::Tag(tag.into())
    }
}

impl Inventory {
    /// An inventory of `hosts`, as [`hosts!`](crate::hosts) declares them with `all()`.
    #[must_use]
    pub fn new(hosts: Vec<InventoryHost>) -> Self {
        Self {
            hosts,
            tags: vec![AnyTag::of::<Global>(), AnyTag::of::<Local>(), AnyTag::of::<Remote>()],
            overrides: HashMap::new(),
            jobs: Vec::new(),
        }
    }

    /// Add `tag` to the tags this inventory uses, after the ones before it.
    ///
    /// The order is which tag's overrides win where a host has several: those
    /// of later tags win over earlier ones. `Global`, `Local` and `Remote`
    /// come first by themselves, and overrides of a host win over every tag.
    #[must_use]
    pub fn tag<TTag: Tag>(mut self, tag: TTag) -> Self {
        self.tags.push(tag.into());
        let tags = &self.tags;
        for host in &mut self.hosts {
            host.tags.sort_by_key(|tag| rank(tags, *tag));
        }
        self
    }

    /// Change `TConfig` on the hosts of `target`: a tag or a host.
    #[must_use]
    pub fn override_config<TConfig, TTarget, TApply>(mut self, target: TTarget, apply: TApply) -> Self
    where
        TConfig: Config,
        TTarget: Into<OverrideTarget>,
        TApply: Fn(&mut TConfig) + 'static,
    {
        self.add_override(target, AnyOverride::new(apply));
        self
    }

    /// Add `with` on the hosts of `target`, over the overrides added before
    /// it for the same hosts.
    pub fn add_override<TTarget: Into<OverrideTarget>>(&mut self, target: TTarget, with: AnyOverride) {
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
    pub fn hosts(&self) -> &[InventoryHost] {
        &self.hosts
    }

    /// Every tag, in the order that [`Self::tag`] gives them.
    #[must_use]
    pub fn tags(&self) -> &[AnyTag] {
        &self.tags
    }

    /// Every job, in the order they were added.
    #[must_use]
    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    /// The job named `name`, without regard to case.
    #[must_use]
    pub fn job_named(&self, name: &str) -> Option<&Job> {
        self.jobs.iter().find(|job| job.name.eq_ignore_ascii_case(name))
    }

    /// The inventory's entry for the host named `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&InventoryHost> {
        self.hosts.iter().find(|entry| entry.name == name)
    }

    /// The hosts with `tag`.
    pub fn hosts_with_tag<TTag: Tag>(&self, tag: TTag) -> impl Iterator<Item = &InventoryHost> {
        let tag = AnyTag::from(tag);
        self.hosts.iter().filter(move |entry| entry.tags.contains(&tag))
    }

    /// Add `job` as `name`. It takes a [`JobContext`](crate::JobContext),
    /// and optionally the configs it reads as a second parameter.
    #[must_use]
    pub fn job<TMarker, TJob: IntoJob<TMarker>>(mut self, name: &str, job: TJob) -> Self {
        self.jobs.push(Job {
            name: name.to_owned(),
            configs: TJob::Vars::type_names(),
            explain: TJob::Vars::explain,
            override_named: TJob::Vars::override_named,
            run: job.into_job_fn(),
        });
        self
    }

    /// `TConfig` for `host`, with the layers that applied, lowest first.
    pub(crate) fn resolve<TConfig: Config>(&self, host: &str) -> (TConfig, Vec<String>) {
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
        // Tags by their order, then the host.
        matching.sort_by_key(|o| match &o.target {
            OverrideTarget::Tag(tag) => (false, rank(&self.tags, *tag)),
            OverrideTarget::Host(_) => (true, 0),
        });
        let layers = matching
            .into_iter()
            .map(|o| {
                (o.apply)(&mut value);
                match &o.target {
                    OverrideTarget::Tag(tag) => format!("tag {}", self.tag_name(*tag)),
                    OverrideTarget::Host(host) => format!("host {host}"),
                }
            })
            .collect();
        (value, layers)
    }

    /// The name of `tag` that tells it from the inventory's other tags: its
    /// short name, or its full type name if another tag has the same one.
    #[must_use]
    pub fn tag_name(&self, tag: AnyTag) -> String {
        let name = tag.to_string();
        if self.tags.iter().any(|other| *other != tag && other.to_string() == name) {
            tag.type_name().to_owned()
        } else {
            name
        }
    }

    /// Check that no two hosts and no two jobs have the same name, that every
    /// tag in use is listed once with [`Self::tag`], and that overrides are
    /// for hosts that exist.
    ///
    /// # Errors
    ///
    /// Naming the first problem found.
    pub fn check(&self) -> Result<()> {
        let hosts: Vec<String> = self.hosts.iter().map(|entry| entry.name.clone()).collect();
        if let Some(name) = first_duplicate(&hosts) {
            bail!("two hosts are named {name:?}");
        }
        let jobs: Vec<String> = self.jobs.iter().map(|job| job.name.to_lowercase()).collect();
        if let Some(name) = first_duplicate(&jobs) {
            bail!("two jobs are named {name:?}");
        }
        let tags: Vec<String> = self.tags.iter().map(|tag| tag.type_name().to_owned()).collect();
        if let Some(name) = first_duplicate(&tags) {
            bail!("the tag {name} is listed twice; keep one `.tag(...)`. Global, Local and Remote are listed already");
        }
        for entry in &self.hosts {
            for tag in &entry.tags {
                self.check_listed(*tag, &format!("the host {}", entry.name))?;
            }
        }
        for target in self.overrides.values().flatten().map(|o| &o.target) {
            match target {
                OverrideTarget::Tag(tag) => self.check_listed(*tag, "an override")?,
                OverrideTarget::Host(name) if self.get(name).is_none() => {
                    bail!("an override is for the host {name:?}, which is not in the inventory")
                }
                OverrideTarget::Host(_) => {}
            }
        }
        Ok(())
    }

    fn check_listed(&self, tag: AnyTag, user: &str) -> Result<()> {
        if self.tags.contains(&tag) {
            return Ok(());
        }
        let short = short_type_name(tag.type_name());
        bail!(
            "{user} uses the tag {}, which is not listed: add `.tag({short})` to the inventory, after the tags it wins over",
            tag.type_name()
        )
    }
}

/// Where `tag` is in `tags`; an unlisted one, which [`Inventory::check`]
/// rejects, comes last.
fn rank(tags: &[AnyTag], tag: AnyTag) -> usize {
    tags.iter().position(|other| *other == tag).unwrap_or(tags.len())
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
    use std::path::PathBuf;

    use anyhow::Result;

    use super::{Inventory, InventoryHost, OverrideTarget};
    use crate::{AnyTag, JobContext, SshConfig, Tag};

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

    async fn uses_first(_ctx: &mut JobContext<'_>, _config: first::SameConfig) -> Result<()> {
        Ok(())
    }

    async fn uses_second(_ctx: &mut JobContext<'_>, _config: second::SameConfig) -> Result<()> {
        Ok(())
    }

    struct Low;

    impl Tag for Low {}

    struct High;

    impl Tag for High {}

    mod other {
        pub struct Low;

        impl crate::Tag for Low {}
    }

    fn host(name: &str, tags: Vec<AnyTag>) -> InventoryHost {
        InventoryHost {
            name: name.to_owned(),
            ssh_config: SshConfig {
                host: String::new(),
                port: 22,
                user: String::new(),
                private_key: PathBuf::new(),
                known_hosts: PathBuf::new(),
                accept_new_host_key: false,
            },
            tags,
        }
    }

    fn port(inventory: &Inventory, host: &str) -> u16 {
        inventory.resolve::<first::SameConfig>(host).0.port
    }

    #[test]
    fn later_tags_win_and_hosts_win_over_tags() {
        let hosts = || vec![host("a", vec![High.into(), Low.into()]), host("b", vec![Low.into()])];
        // Neither the order of the overrides nor that on the host matters.
        let inventory = Inventory::new(hosts())
            .tag(Low)
            .tag(High)
            .override_config(OverrideTarget::Host("b".into()), |c: &mut first::SameConfig| c.port = 3)
            .override_config(High, |c: &mut first::SameConfig| c.port = 2)
            .override_config(Low, |c: &mut first::SameConfig| c.port = 1);
        inventory.check().unwrap();
        assert_eq!(port(&inventory, "a"), 2, "the later tag wins");
        assert_eq!(port(&inventory, "b"), 3, "the host wins");
        let tags = &inventory.get("a").unwrap().tags;
        assert_eq!(tags, &[AnyTag::from(Low), AnyTag::from(High)], "a host's tags are in order");
    }

    #[test]
    fn rejects_unlisted_and_repeated_tags() {
        let error = Inventory::new(vec![host("a", vec![Low.into()])]).check().unwrap_err().to_string();
        assert!(error.contains(".tag(Low)"), "a host's tag: {error}");
        let unlisted = Inventory::new(Vec::new()).override_config(High, |_: &mut first::SameConfig| ());
        assert!(unlisted.check().is_err(), "an override's tag");
        assert!(Inventory::new(Vec::new()).tag(Low).tag(Low).check().is_err(), "listed twice");
        let missing = Inventory::new(Vec::new())
            .override_config(OverrideTarget::Host("x".into()), |_: &mut first::SameConfig| ());
        assert!(missing.check().is_err(), "no such host");
    }

    #[test]
    fn tags_of_the_same_name_are_different() {
        let inventory = Inventory::new(vec![host("a", vec![other::Low.into()])]).tag(Low).tag(other::Low).tag(High);
        inventory.check().unwrap();
        assert_eq!(inventory.hosts_with_tag(Low).count(), 0, "another tag of that name");
        assert_eq!(inventory.hosts_with_tag(other::Low).count(), 1, "the tag itself");
        assert_eq!(inventory.tag_name(High.into()), "high", "short when it is enough");
        assert!(inventory.tag_name(Low.into()).ends_with("tests::Low"), "full when it is not");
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
