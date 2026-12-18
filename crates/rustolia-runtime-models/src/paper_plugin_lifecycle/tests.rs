use std::{
    io,
    path::{Path, PathBuf},
};

use super::{
    classloading::Classloading,
    dependency::{CyclePolicy, DependencyContext, LoadingStrategy, Rejection, resolve},
    event::{
        EventOrder, EventOwner, HandlerOrder, LifecycleError, LifecycleEvent,
        LifecycleEventManager, LifecycleEventType, OwnerFilter, OwnerKind, TagPhase,
    },
    host::{
        BootstrapHandle, Cleanup, EntryContext, HandlerHandle, LibraryStore, LoaderHandle,
        PluginHandle, PluginHost, PluginNotification, ProviderContext, ProviderId,
    },
    metadata::{
        ApiVersion, DependencyPhase, EnablePhase, LoadOrder, MetadataError, PAPER_DESCRIPTOR,
        PluginKind, PluginMeta,
    },
    permission::{PermissibleHandle, Permission, PermissionDefault, PermissionManager},
    source::{DescriptorArchive, PluginInitializer, PluginSource, inspect},
    storage::{Entrypoint, Operation, PluginRegistry, ProviderStatus, RegistryError},
};

fn parse(kind: PluginKind, name: &str, fields: &str) -> PluginMeta {
    PluginMeta::parse(
        kind,
        &format!(
            "name: '{name}'\nmain: example.Plugin\nversion: 1.0\napi-version: '26.3'\n{fields}"
        ),
    )
    .unwrap()
}

fn paper(name: &str, fields: &str) -> PluginMeta {
    parse(PluginKind::Paper, name, fields)
}
fn spigot(name: &str, fields: &str) -> PluginMeta {
    parse(PluginKind::Spigot, name, fields)
}

fn source(meta: PluginMeta) -> PluginSource {
    PluginSource {
        path: PathBuf::from(format!("plugins/{}.jar", meta.name())),
        meta,
    }
}

#[test]
fn modern_paper_metadata_uses_dependency_phase_and_canvas_flag() {
    let yaml = r#"
name: Demo
main: example.Plugin
version: 1.0
api-version: '26.3'
has-open-classloader: true
folia-supported: false
canvas-supported: true
author: Extra
authors: [Primary]
defaultPerm: false
dependencies:
  bootstrap:
    BootBase: {load: BEFORE}
  server:
    Base: {load: BEFORE, join-classpath: false}
    Optional: {load: AFTER, required: false}
    NoOrder: {}
permissions:
  root:
    default: true
    children:
      nested:
        children: {child: false}
"#;
    let meta = PluginMeta::from_descriptors(Some(yaml), Some("depend: [Ignored]")).unwrap();
    assert_eq!(meta.kind(), PluginKind::Paper);
    assert_eq!(meta.version(), "1.0");
    assert_eq!(meta.api_version, Some(ApiVersion::CURRENT));
    assert!(meta.open_classloader);
    assert!(meta.validate_for_canvas().is_ok());
    assert_eq!(meta.authors, ["Primary", "Extra"]);
    assert_eq!(
        meta.dependencies(DependencyPhase::Bootstrap)[0].name,
        "BootBase"
    );
    let deps = meta.dependencies(DependencyPhase::Server);
    assert_eq!(deps[0].load, LoadOrder::Before);
    assert!(deps[0].required && !deps[0].join_classpath);
    assert_eq!(deps[1].load, LoadOrder::After);
    assert!(!deps[1].required && deps[1].join_classpath);
    assert_eq!(deps[2].load, LoadOrder::Omit);
    assert!(deps[2].required && deps[2].join_classpath);
    assert_eq!(meta.permission_default, PermissionDefault::False);
    assert_eq!(
        meta.permissions
            .iter()
            .map(|permission| permission.name.as_str())
            .collect::<Vec<_>>(),
        ["nested", "root"]
    );
    assert_eq!(meta.permissions[0].default, PermissionDefault::True);
    assert_eq!(meta.permissions[0].children, [("child".to_owned(), false)]);
}

#[test]
fn descriptors_validate_identity_namespace_and_versions_without_falling_back() {
    let valid = "name: Good\nmain: example.Main\nversion: custom-alpha\nfolia-supported: true";
    assert!(PluginMeta::from_descriptors(None, Some(valid)).is_ok());
    assert!(PluginMeta::from_descriptors(Some("name: Invalid"), Some(valid)).is_err());
    for name in ["PaPeR", "Two Words", "Bad/Name", "", ".."] {
        let yaml = format!("name: '{name}'\nmain: example.Main\nversion: 1\napi-version: '26.3'");
        assert!(
            PluginMeta::parse(PluginKind::Paper, &yaml).is_err(),
            "{name}"
        );
        assert!(
            PluginMeta::parse(PluginKind::Spigot, &yaml).is_err(),
            "{name}"
        );
    }
    for version in ["'1.18.2'", "'unknown'", "'1.19.3.4'"] {
        let yaml = format!("name: Good\nmain: example.Main\nversion: 1\napi-version: {version}");
        assert!(
            PluginMeta::parse(PluginKind::Paper, &yaml).is_err(),
            "{version}"
        );
    }
    assert!(
        PluginMeta::parse(
            PluginKind::Spigot,
            "name: Good\nmain: example.Main\nversion: ''"
        )
        .is_err()
    );
    assert!(
        PluginMeta::parse(
            PluginKind::Paper,
            "name: Good\nmain: org.bukkit.Plugin\nversion: 1\napi-version: '26.3'"
        )
        .is_err()
    );
    let future = PluginMeta::parse(
        PluginKind::Paper,
        "name: Good\nmain: example.Main\nversion: 1\napi-version: '26.4'\nfolia-supported: true",
    )
    .unwrap();
    assert!(matches!(
        future.validate_for_canvas(),
        Err(MetadataError::UnsupportedApi(_))
    ));
}

#[test]
fn legacy_metadata_keeps_folder_names_and_ordering_flags() {
    let old = paper(
        "Legacy",
        r#"
folia-supported: 'yes'
dependencies:
  - {name: Both, required: true}
  - {name: Boot, bootstrap: true}
load-after:
  - {name: Both}
  - {name: Boot, bootstrap: true}
load-before:
  - {name: Both}
  - {name: Extra}
"#,
    );
    assert!(old.supports_folia());
    let server = old.dependencies(DependencyPhase::Server);
    assert_eq!(server[0].load, LoadOrder::After);
    assert!(server[0].required && server[0].join_classpath);
    assert_eq!(server[1].name, "Extra");
    assert!(!server[1].required && !server[1].join_classpath);
    let bootstrap = &old.dependencies(DependencyPhase::Bootstrap)[0];
    assert_eq!(bootstrap.load, LoadOrder::Before);
    assert!(!bootstrap.required && bootstrap.join_classpath);

    let meta = spigot(
        "Demo",
        "depend: ['Old Name']\nsoftdepend: [Optional]\nloadbefore: [Optional]\npaper-skip-libraries: true\nlibraries: [one:two:three]\n",
    );
    assert_eq!(
        meta.dependencies(DependencyPhase::Server)[0].name,
        "Old_Name"
    );
    assert_eq!(
        meta.dependencies(DependencyPhase::Server)[1].load,
        LoadOrder::After
    );
    assert!(meta.libraries.is_empty());
}

#[test]
fn canvas_and_folia_flags_use_provider_specific_rules() {
    for kind in [PluginKind::Paper, PluginKind::Spigot] {
        let unsupported = parse(kind, "Unsupported", "");
        assert!(matches!(
            unsupported.validate_for_canvas(),
            Err(MetadataError::UnsupportedFolia(_))
        ));
        for flags in [
            "folia-supported: true",
            "canvas-supported: true",
            "folia-supported: 'FALSE'\ncanvas-supported: true",
        ] {
            assert!(
                parse(kind, "Supported", flags)
                    .validate_for_canvas()
                    .is_ok()
            );
        }
    }
    assert!(
        !spigot(
            "Unsupported",
            "folia-supported: malformed\ncanvas-supported: true"
        )
        .supports_folia()
    );
}

fn names<'a>(plugins: &[&'a PluginMeta]) -> Vec<&'a str> {
    plugins.iter().map(|plugin| plugin.name()).collect()
}

#[test]
fn load_order_uses_aliases_and_ignores_omit_and_absent_optional_targets() {
    let plugin = paper(
        "Demo",
        r#"
dependencies:
  server:
    BaseAlias: {load: BEFORE, join-classpath: false}
    After: {load: AFTER, required: false}
    Omitted: {load: OMIT, required: true}
    AbsentOptional: {load: BEFORE, required: false}
"#,
    );
    let after = paper("After", "");
    let base = paper("Base", "provides: [BaseAlias]");
    let omitted = paper("Omitted", "dependencies: {server: {Demo: {load: BEFORE}}}");
    let plan = resolve(
        &[&plugin, &after, &base, &omitted],
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Modern,
        CyclePolicy::Reject,
    )
    .unwrap();
    let order = names(&plan.ordered);
    assert_eq!(order, ["Base", "Demo", "Omitted", "After"]);
    assert!(plan.context.has_dependency("BaseAlias"));
    assert!(!plan.context.has_dependency("AbsentOptional"));
    assert!(!plan.context.is_transitive_dependency(&plugin, &base));
    assert!(plan.context.is_transitive_dependency(&plugin, &omitted));
    assert!(plan.rejected.is_empty());
}

#[test]
fn missing_required_dependencies_are_reported_through_rejected_providers() {
    let first = paper(
        "First",
        "dependencies: {server: {Alias: {load: OMIT, join-classpath: false}}}",
    );
    let second = paper(
        "Second",
        "provides: [Alias]\ndependencies: {server: {Missing: {}}}",
    );
    let plan = resolve(
        &[&first, &second],
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Modern,
        CyclePolicy::Reject,
    )
    .unwrap();
    assert!(plan.ordered.is_empty());
    assert!(!plan.context.has_dependency("Alias"));
    assert_eq!(
        plan.rejected,
        [
            Rejection::Missing {
                plugin: "Second".to_owned(),
                dependencies: vec!["Missing".to_owned()]
            },
            Rejection::Missing {
                plugin: "First".to_owned(),
                dependencies: vec!["Alias".to_owned()]
            },
        ]
    );
}

#[test]
fn modern_cycle_can_be_rejected_or_recovered_in_pinned_order() {
    let a = paper("A", "dependencies: {server: {B: {load: BEFORE}}}");
    let b = paper("B", "dependencies: {server: {C: {load: BEFORE}}}");
    let c = paper("C", "dependencies: {server: {A: {load: BEFORE}}}");
    let inputs = [&a, &b, &c];
    let error = resolve(
        &inputs,
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Modern,
        CyclePolicy::Reject,
    )
    .unwrap_err();
    assert_eq!(error.identifiers, ["A", "B", "C", "A"]);
    let plan = resolve(
        &inputs,
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Modern,
        CyclePolicy::Paper,
    )
    .unwrap();
    assert_eq!(names(&plan.ordered), ["C", "B", "A"]);
    assert_eq!(plan.recovered_cycles, [error]);
}

#[test]
fn spigot_reciprocal_order_and_legacy_soft_cycle_handling() {
    let a = spigot("A", "softdepend: [B]");
    let b = spigot("B", "softdepend: [A]");
    let inputs = [&a, &b];
    let modern = resolve(
        &inputs,
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Modern,
        CyclePolicy::Reject,
    )
    .unwrap();
    assert_eq!(names(&modern.ordered), ["B", "A"]);
    let legacy = resolve(
        &inputs,
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Legacy,
        CyclePolicy::Reject,
    )
    .unwrap();
    assert_eq!(names(&legacy.ordered), ["A", "B"]);
    let a = spigot("A", "depend: [B]");
    let b = spigot("B", "depend: [A]");
    let independent = spigot("Independent", "");
    let plan = resolve(
        &[&a, &b, &independent],
        &[],
        DependencyPhase::Server,
        LoadingStrategy::Legacy,
        CyclePolicy::Paper,
    )
    .unwrap();
    assert_eq!(names(&plan.ordered), ["Independent"]);
    assert_eq!(plan.rejected.len(), 2);
    assert!(
        resolve(
            &[&a, &b],
            &[],
            DependencyPhase::Server,
            LoadingStrategy::Legacy,
            CyclePolicy::Reject
        )
        .is_err()
    );
}

#[test]
fn classloader_groups_use_phase_specific_transitive_access() {
    let peer = spigot("Peer", "provides: [Alias]");
    let isolated = paper("Private", "");
    let open = paper("Open", "has-open-classloader: true");
    let requester = paper(
        "Requester",
        r#"
dependencies:
  bootstrap: {Alias: {join-classpath: false}}
  server: {Alias: {join-classpath: false}}
"#,
    );
    let inputs = [&peer, &isolated, &open, &requester];
    let bootstrap = DependencyContext::new(DependencyPhase::Bootstrap, inputs);
    let server = DependencyContext::new(DependencyPhase::Server, inputs);
    let mut classes = Classloading::default();
    for (index, meta) in inputs.into_iter().enumerate() {
        classes.configure(LoaderHandle(index as u64), meta, &bootstrap);
    }
    let candidates =
        |classes: &Classloading, id| classes.candidates(LoaderHandle(id), "example.Class", true);
    assert_eq!(
        candidates(&classes, 3)
            .iter()
            .map(|entry| entry.loader.0)
            .collect::<Vec<_>>(),
        [3, 0]
    );
    assert!(
        candidates(&classes, 3)
            .iter()
            .all(|entry| entry.include_libraries)
    );
    assert!(
        candidates(&classes, 0)
            .iter()
            .any(|entry| entry.loader == LoaderHandle(2) && !entry.include_libraries)
    );
    classes.configure(LoaderHandle(3), &requester, &server);
    assert_eq!(candidates(&classes, 3).len(), 1);
    assert!(
        classes
            .candidates(LoaderHandle(3), "org.bukkit.Plugin", true)
            .is_empty()
    );
    classes.unregister(LoaderHandle(3));
    assert!(candidates(&classes, 3).is_empty());
}

#[derive(Default)]
struct TestEvent {
    owner: Option<EventOwner>,
    invalidated: bool,
}
impl LifecycleEvent for TestEvent {
    fn set_owner(&mut self, owner: Option<EventOwner>) {
        self.owner = owner;
    }
    fn invalidate(&mut self) {
        self.invalidated = true;
    }
}

fn event_type(order: EventOrder) -> LifecycleEventType {
    LifecycleEventType {
        name: "test".into(),
        owners: OwnerFilter::Either,
        order,
        bootstrap_blocks_reload: true,
    }
}

#[test]
fn lifecycle_priorities_monitors_and_reentrant_guard() {
    let manager = LifecycleEventManager::default();
    let event_type = manager.define(event_type(EventOrder::Prioritized)).unwrap();
    let owner = EventOwner {
        provider: ProviderId(1),
        kind: OwnerKind::Bootstrap,
    };
    manager.open(owner).unwrap();
    for (id, order) in [
        (1, Some(0)),
        (2, Some(0)),
        (3, Some(-5)),
        (4, None),
        (5, Some(0)),
    ] {
        manager
            .register(
                event_type,
                owner,
                HandlerHandle(id),
                HandlerOrder::Priority(order),
            )
            .unwrap();
    }
    manager.lock(owner).unwrap();
    assert!(manager.blocks_reloading());
    assert_eq!(
        manager.register(
            event_type,
            owner,
            HandlerHandle(6),
            HandlerOrder::Priority(None)
        ),
        Err(LifecycleError::RegistrationClosed)
    );
    let mut trace = Vec::new();
    let mut event = TestEvent::default();
    manager
        .fire(
            event_type,
            &mut event,
            |_| true,
            |handler, event| {
                assert_eq!(event.owner, Some(owner));
                assert_eq!(
                    manager.unregister(owner.provider),
                    Err(LifecycleError::DispatchInProgress)
                );
                assert_eq!(
                    manager.fire(
                        event_type,
                        &mut TestEvent::default(),
                        |_| true,
                        |_, _| Ok(())
                    ),
                    Err(LifecycleError::DispatchInProgress)
                );
                trace.push(handler.0);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(trace, [3, 1, 2, 5, 4]);
    assert!(event.invalidated && event.owner.is_none());
    manager.unregister(owner.provider).unwrap();
    assert!(!manager.has_handlers(event_type));
}

#[test]
fn lifecycle_monitor_order_survives_removal_and_failed_dispatch_clears_owner() {
    let manager = LifecycleEventManager::default();
    let event = manager.define(event_type(EventOrder::Monitorable)).unwrap();
    let first = EventOwner {
        provider: ProviderId(1),
        kind: OwnerKind::Plugin,
    };
    let second = EventOwner {
        provider: ProviderId(2),
        kind: OwnerKind::Plugin,
    };
    manager.open(first).unwrap();
    manager.open(second).unwrap();
    for (owner, id, monitor) in [(second, 1, true), (first, 2, false), (first, 3, false)] {
        manager
            .register(
                event,
                owner,
                HandlerHandle(id),
                HandlerOrder::Monitor(monitor),
            )
            .unwrap();
    }
    manager.unregister(first.provider).unwrap();
    manager
        .register(
            event,
            second,
            HandlerHandle(4),
            HandlerOrder::Monitor(false),
        )
        .unwrap();
    let mut trace = Vec::new();
    let mut payload = TestEvent::default();
    let result = manager.fire(
        event,
        &mut payload,
        |_| true,
        |handler, _| {
            trace.push(handler.0);
            if handler == HandlerHandle(1) {
                Err("failed".into())
            } else {
                Ok(())
            }
        },
    );
    assert_eq!(trace, [4, 1]);
    assert!(matches!(result, Err(LifecycleError::Handler { owner, .. }) if owner == second));
    assert!(payload.owner.is_none());
    assert!(!payload.invalidated);
    assert!(manager.unregister(second.provider).is_ok());
    let pre = manager.tag_type("blocks", TagPhase::PreFlatten).unwrap();
    assert_eq!(manager.tag_type("blocks", TagPhase::PreFlatten), Ok(pre));
    assert_ne!(manager.tag_type("blocks", TagPhase::PostFlatten), Ok(pre));
}

#[test]
fn permission_defaults_children_invert_and_attachments_override() {
    let meta = spigot(
        "Demo",
        r#"
permissions:
  Grant:
    default: true
    children:
      middle: false
  middle:
    default: false
    children: {leaf: true, reverse: false}
"#,
    );
    let mut manager = PermissionManager::default();
    let player = PermissibleHandle(17);
    manager.subscribe_to_defaults(false, player);
    assert!(manager.add_all(meta.permissions).unwrap().contains(&player));
    assert_eq!(manager.defaults(true).len(), 1);
    assert_eq!(manager.defaults(false).len(), 1);
    let effective = manager.effective(false, &[]);
    assert!(effective["grant"]);
    assert!(!effective["middle"]);
    assert!(!effective["leaf"]);
    assert!(effective["reverse"]);
    let attached = manager.effective(false, &[vec![("MIDDLE".into(), true)]]);
    assert!(attached["leaf"]);
    assert!(!attached["reverse"]);
    assert!(!manager.has_permission(&attached, "unknown", false));
    assert!(manager.has_permission(&attached, "unknown", true));
    manager.subscribe("Grant", player);
    assert_eq!(manager.subscribers("GRANT").collect::<Vec<_>>(), [player]);
    manager.unsubscribe("GRANT", player);
    assert_eq!(manager.subscribers("grant").count(), 0);
}

#[test]
fn permission_cycles_and_duplicate_batches_are_safe() {
    let mut manager = PermissionManager::default();
    let first = Permission {
        name: "One".into(),
        description: String::new(),
        default: PermissionDefault::True,
        children: vec![("two".into(), false)],
    };
    let second = Permission {
        name: "Two".into(),
        description: String::new(),
        default: PermissionDefault::False,
        children: vec![("one".into(), true)],
    };
    manager.add(first.clone()).unwrap();
    assert!(manager.defaults(false).is_empty());
    assert!(manager.add_all([second.clone(), first]).is_err());
    assert!(manager.get("two").is_none());
    manager.add(second).unwrap();
    let effective = manager.effective(true, &[]);
    assert!(effective["one"]);
    assert!(!effective["two"]);
    manager.update_default("one", PermissionDefault::NotOp);
    assert!(manager.defaults(true).is_empty());
    assert_eq!(manager.defaults(false)[0].name, "One");
}

#[derive(Default)]
struct Host {
    trace: Vec<String>,
    bootstrap_failure: Option<ProviderId>,
    load_failure: Option<ProviderId>,
    enable_failure: Option<ProviderId>,
}
impl Host {
    fn callback(&mut self, operation: &str, provider: ProviderId) {
        self.trace.push(format!("{operation}:{}", provider.0));
    }
}
impl PluginHost for Host {
    type Error = &'static str;

    fn prepare_loader(
        &mut self,
        context: &ProviderContext<'_>,
        _: &mut LibraryStore,
    ) -> Result<LoaderHandle, Self::Error> {
        self.callback("prepare", context.id);
        Ok(LoaderHandle(context.id.0))
    }
    fn create_bootstrap(
        &mut self,
        loader: LoaderHandle,
        context: &EntryContext<'_>,
    ) -> Result<BootstrapHandle, Self::Error> {
        self.callback("create_bootstrap", context.provider.id);
        Ok(BootstrapHandle(loader.0))
    }
    fn bootstrap(
        &mut self,
        _: BootstrapHandle,
        context: &EntryContext<'_>,
    ) -> Result<(), Self::Error> {
        self.callback("bootstrap", context.provider.id);
        if self.bootstrap_failure == Some(context.provider.id) {
            Err("bootstrap failed")
        } else {
            Ok(())
        }
    }
    fn create_plugin(
        &mut self,
        loader: LoaderHandle,
        bootstrap: Option<BootstrapHandle>,
        context: &EntryContext<'_>,
    ) -> Result<PluginHandle, Self::Error> {
        self.callback(
            if bootstrap.is_some() {
                "create_from_bootstrap"
            } else {
                "create_main"
            },
            context.provider.id,
        );
        Ok(PluginHandle(loader.0))
    }
    fn on_load(&mut self, _: PluginHandle, context: &EntryContext<'_>) -> Result<(), Self::Error> {
        self.callback("load", context.provider.id);
        if self.load_failure == Some(context.provider.id) {
            Err("onLoad failed")
        } else {
            Ok(())
        }
    }
    fn set_enabled(
        &mut self,
        _: PluginHandle,
        enabled: bool,
        context: &EntryContext<'_>,
    ) -> Result<(), Self::Error> {
        self.callback(
            if enabled { "enable" } else { "disable" },
            context.provider.id,
        );
        if enabled && self.enable_failure == Some(context.provider.id) {
            Err("onEnable failed")
        } else {
            Ok(())
        }
    }
    fn notify(
        &mut self,
        plugin: PluginHandle,
        event: PluginNotification,
    ) -> Result<(), Self::Error> {
        self.callback(
            if event == PluginNotification::Enabled {
                "enabled_event"
            } else {
                "disabling_event"
            },
            ProviderId(plugin.0),
        );
        Ok(())
    }
    fn cleanup(&mut self, plugin: PluginHandle, step: Cleanup) -> Result<(), Self::Error> {
        self.callback(&format!("{step:?}"), ProviderId(plugin.0));
        Ok(())
    }
    fn close_loader(&mut self, loader: LoaderHandle) -> Result<(), Self::Error> {
        self.callback("close", ProviderId(loader.0));
        Ok(())
    }
}

#[test]
fn entrypoints_construct_before_on_load_and_disable_in_reverse() {
    let mut host = Host::default();
    let mut registry = PluginRegistry::new("plugins");
    assert!(matches!(
        registry.enter(Entrypoint::Plugin, &mut host),
        Err(RegistryError::WrongEntrypoint)
    ));
    assert!(
        registry
            .register(source(spigot("Unsupported", "")))
            .is_err()
    );
    let consumer = registry.register(source(paper("Consumer", "folia-supported: true\nbootstrapper: example.Boot\ndependencies: {server: {BaseAlias: {load: BEFORE}}}"))).unwrap();
    let base = registry
        .register(source(spigot(
            "Base",
            "folia-supported: true\nprovides: [BaseAlias]\nload: STARTUP",
        )))
        .unwrap();
    host.load_failure = Some(consumer);
    assert_eq!(registry.registered(Entrypoint::Bootstrapper).count(), 1);
    assert_eq!(
        registry
            .enter(Entrypoint::Bootstrapper, &mut host)
            .unwrap()
            .initialized,
        [consumer]
    );
    let report = registry.enter(Entrypoint::Plugin, &mut host).unwrap();
    assert_eq!(report.initialized, [base, consumer]);
    assert_eq!(report.failures[0].operation, Operation::Load);
    assert_eq!(
        registry.lookup("BASEALIAS"),
        Some((base, PluginHandle(base.0)))
    );
    assert_eq!(
        host.trace,
        [
            "prepare:0",
            "prepare:1",
            "create_bootstrap:0",
            "bootstrap:0",
            "create_main:1",
            "create_from_bootstrap:0",
            "load:1",
            "load:0"
        ]
    );
    assert!(
        registry
            .enable_phase(EnablePhase::Startup, &mut host)
            .is_empty()
    );
    assert_eq!(
        registry.status(consumer, Entrypoint::Plugin),
        Some(ProviderStatus::Initialized)
    );
    assert!(
        registry
            .enable_phase(EnablePhase::PostWorld, &mut host)
            .is_empty()
    );
    assert!(registry.shutdown(&mut host, true).is_empty());
    let events: Vec<_> = host
        .trace
        .iter()
        .filter(|entry| entry.contains("disabl"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        events,
        [
            "disabling_event:0",
            "disable:0",
            "disabling_event:1",
            "disable:1"
        ]
    );
    assert!(
        !host
            .trace
            .iter()
            .any(|entry| entry.starts_with("ChunkTickets"))
    );
    assert!(registry.lookup("Base").is_none());
}

#[test]
fn bootstrap_failure_filters_server_provider_and_runtime_checks_required_dependencies() {
    let mut host = Host::default();
    let mut registry = PluginRegistry::new("plugins");
    let failed = registry
        .register(source(paper(
            "Failed",
            "folia-supported: true\nbootstrapper: example.Boot",
        )))
        .unwrap();
    let base = registry
        .register(source(spigot(
            "Base",
            "folia-supported: true\nprovides: [BaseAlias]",
        )))
        .unwrap();
    host.bootstrap_failure = Some(failed);
    assert_eq!(
        registry
            .enter(Entrypoint::Bootstrapper, &mut host)
            .unwrap()
            .failures[0]
            .operation,
        Operation::Bootstrap
    );
    assert_eq!(
        registry
            .enter(Entrypoint::Plugin, &mut host)
            .unwrap()
            .initialized,
        [base]
    );
    assert_eq!(
        registry.status(failed, Entrypoint::Plugin),
        Some(ProviderStatus::Errored)
    );

    assert!(matches!(
        registry.runtime_single(
            [source(paper("LatePaper", "folia-supported: true"))],
            &mut host
        ),
        Err(RegistryError::RuntimePaperPlugin)
    ));
    assert!(
        matches!(registry.runtime_single([source(spigot("Missing", "folia-supported: true\ndepend: [Absent]"))], &mut host),
        Err(RegistryError::UnknownRuntimeDependency(missing)) if missing == ["Absent"])
    );
    let plugin = registry
        .runtime_single(
            [source(spigot(
                "Late",
                "folia-supported: true\ndepend: [BaseAlias]",
            ))],
            &mut host,
        )
        .unwrap()
        .unwrap();
    host.enable_failure = Some(plugin);
    assert_eq!(
        registry.enable(plugin, &mut host)[0].operation,
        Operation::Enable
    );
    assert_eq!(
        registry.status(plugin, Entrypoint::Plugin),
        Some(ProviderStatus::Disabled)
    );
    registry.reset_for_reload(&mut host).unwrap();
    assert_eq!(registry.registered(Entrypoint::Plugin).count(), 0);
}

#[derive(Default)]
struct Archive {
    reads: Vec<String>,
}
impl DescriptorArchive for Archive {
    fn read_descriptor(&mut self, jar: &Path, entry: &str) -> io::Result<Option<String>> {
        self.reads.push(entry.into());
        Ok((entry == PAPER_DESCRIPTOR).then(|| {
            let name = if jar.file_name().unwrap() == "unrelated.jar" { "Other" } else { "Demo" };
            format!("name: {name}\nmain: example.Plugin\nversion: 1\napi-version: '26.3'\ncanvas-supported: true")
        }))
    }
}

#[test]
fn discovery_skips_hidden_files_and_updates_matching_plugin_identity() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("plugins");
    let initializer = PluginInitializer::new(&directory);
    let update = initializer.update_directory.as_ref().unwrap();
    std::fs::create_dir_all(update).unwrap();
    let old = directory.join("old.jar");
    let fresh = update.join("fresh.jar");
    std::fs::write(&old, "old").unwrap();
    std::fs::write(&fresh, "fresh").unwrap();
    std::fs::write(update.join("unrelated.jar"), "unrelated").unwrap();
    std::fs::write(directory.join(".hidden.jar"), "hidden").unwrap();
    let mut archive = Archive::default();
    assert_eq!(inspect(&old, &mut archive).unwrap().meta.name(), "Demo");
    let discovery = initializer.discover(&mut archive);
    assert!(discovery.errors.is_empty(), "{:?}", discovery.errors);
    assert_eq!(discovery.providers.len(), 1);
    assert_eq!(discovery.providers[0].path, directory.join("fresh.jar"));
    assert_eq!(
        std::fs::read_to_string(&discovery.providers[0].path).unwrap(),
        "fresh"
    );
    assert!(!old.exists() && !fresh.exists());
    assert!(update.join("unrelated.jar").exists());
    assert!(archive.reads.iter().all(|entry| entry == PAPER_DESCRIPTOR));
}

#[test]
fn ordinary_events_follow_priority_cancellation_and_thread_ownership() {
    use super::event::{
        EventDispatchError, EventPriority, Listener, ListenerHost, ServerEvent, ServerEventManager,
    };

    struct Event {
        cancelled: bool,
    }
    impl ServerEvent for Event {
        fn handler_list(&self) -> &str {
            "example.events"
        }
        fn asynchronous(&self) -> bool {
            false
        }
        fn cancelled(&self) -> bool {
            self.cancelled
        }
    }

    #[derive(Default)]
    struct Listeners(Vec<u64>);
    impl ListenerHost<Event> for Listeners {
        fn enabled(&self, plugin: PluginHandle) -> bool {
            plugin != PluginHandle(3)
        }
        fn invoke(&mut self, listener: Listener, event: &mut Event) -> Result<(), String> {
            self.0.push(listener.handler.0);
            if listener.handler == HandlerHandle(1) {
                event.cancelled = true;
            }
            Ok(())
        }
        fn report_failure(&mut self, _: Listener, _: &Event, error: String) {
            panic!("{error}");
        }
    }

    let mut manager = ServerEventManager::default();
    let mut listeners = Listeners::default();
    let mut event = Event { cancelled: false };
    assert!(
        manager
            .fire(&mut event, false, false, &mut listeners)
            .is_ok()
    );
    for (id, priority, ignore_cancelled) in [
        (4, EventPriority::Monitor, false),
        (2, EventPriority::Normal, true),
        (1, EventPriority::Lowest, false),
        (3, EventPriority::High, false),
    ] {
        manager
            .register(
                "example.events",
                Listener {
                    plugin: PluginHandle(id),
                    handler: HandlerHandle(id),
                    priority,
                    ignore_cancelled,
                },
                true,
            )
            .unwrap();
    }
    assert_eq!(
        manager.fire(&mut event, false, false, &mut listeners),
        Err(EventDispatchError::WrongThread)
    );
    manager
        .fire(&mut event, true, false, &mut listeners)
        .unwrap();
    assert_eq!(listeners.0, [1, 4]);
}

#[test]
fn class_lookup_uses_local_then_library_then_group() {
    use super::classloading::{ClassLoaderHost, ClassLookup};

    #[derive(Default)]
    struct Vm(Vec<String>);
    impl ClassLoaderHost for Vm {
        type Class = u64;
        type Error = &'static str;
        fn parent_or_archive(
            &mut self,
            loader: LoaderHandle,
            _: &str,
            _: bool,
        ) -> Result<Option<Self::Class>, Self::Error> {
            self.0.push(format!("local:{}", loader.0));
            Ok(None)
        }
        fn library(
            &mut self,
            loader: LoaderHandle,
            _: &str,
        ) -> Result<Option<Self::Class>, Self::Error> {
            self.0.push(format!("library:{}", loader.0));
            Ok(None)
        }
        fn candidate(
            &mut self,
            candidate: ClassLookup,
            _: &str,
            resolve: bool,
        ) -> Result<Option<Self::Class>, Self::Error> {
            self.0
                .push(format!("group:{}:{resolve}", candidate.loader.0));
            assert!(candidate.include_libraries);
            Ok((candidate.loader == LoaderHandle(1)).then_some(1))
        }
    }
    let requester = paper("Requester", "has-open-classloader: true");
    let general = paper("General", "has-open-classloader: true");
    let context = DependencyContext::new(DependencyPhase::Server, [&general, &requester]);
    let mut classloading = Classloading::default();
    classloading.configure(LoaderHandle(1), &general, &context);
    classloading.configure(LoaderHandle(2), &requester, &context);
    let mut vm = Vm::default();
    assert_eq!(
        classloading.load_class(&mut vm, LoaderHandle(2), "example.Target", true, true),
        Ok(Some(1))
    );
    assert_eq!(
        vm.0,
        ["local:2", "library:2", "group:2:false", "group:1:true"]
    );
}
