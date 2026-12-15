use std::{
    any::Any,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use super::super::{
    plugin::{java::*, messaging::*, *},
    util::permissions::PermissionDefault,
};

fn description(name: &str, extra: &str) -> PluginDescriptionFile {
    PluginDescriptionFile::from_yaml(&format!(
        "name: {name}\nversion: 1.20\nmain: example.Plugin\n{extra}"
    ))
    .unwrap()
}

#[test]
fn plugin_description_matches_canvas_yaml_fields() {
    let descriptor = description(
        "Example Plugin",
        r#"api-version: 26.30
load: post-world
author: First
authors: [Second, Third]
contributors: [Contributor]
depend: [Hard Dependency]
softdepend: [Optional]
provides: [Another Name]
loadbefore: [Late]
prefix: Display
website: https://example.org
description: Example
class-loader-of: Host
commands:
  hello:
    aliases: [hi, null, hey]
    description: A greeting
  empty:
default-permission: not-op
permissions:
  example.use:
    children:
      example.read: false
      example.write:
        default: true
libraries: [org.example:library:1.0]
paper-plugin-loader: example.Loader
paper-skip-libraries: true
folia-supported: false
canvas-supported: true
awareness: [!@UTF8 '', !@FUTURE '']
"#,
    );
    assert_eq!(descriptor.full_name(), "Example_Plugin v1.20");
    assert_eq!(descriptor.raw_name, "Example Plugin");
    assert_eq!(descriptor.api_version.as_deref(), Some("26.30"));
    assert_eq!(descriptor.load_order, PluginLoadOrder::PostWorld);
    assert_eq!(descriptor.authors, ["First", "Second", "Third"]);
    assert_eq!(descriptor.depend, ["Hard_Dependency"]);
    assert_eq!(descriptor.soft_depend, ["Optional"]);
    assert_eq!(descriptor.provides, ["Another_Name"]);
    assert_eq!(descriptor.load_before, ["Late"]);
    assert_eq!(
        descriptor.commands["hello"]["aliases"],
        serde_json::json!(["hi", "hey"])
    );
    assert!(descriptor.commands["empty"].is_empty());
    assert_eq!(descriptor.permissions[0].name, "example.write");
    assert_eq!(descriptor.permissions[0].default, PermissionDefault::True);
    assert!(!descriptor.permissions[1].children["example.read"]);
    assert_eq!(descriptor.default_permission, PermissionDefault::NotOp);
    assert!(descriptor.libraries.is_empty());
    assert!(descriptor.folia_supported);
    assert_eq!(descriptor.awareness.len(), 2);
    assert!(descriptor.awareness.contains(&PluginAwareness::Utf8));
    assert!(
        descriptor
            .awareness
            .contains(&PluginAwareness::Unknown("FUTURE".into()))
    );
}

#[test]
fn plugin_description_validation() {
    for invalid in [
        "name: invalid/name\nversion: 1\nmain: a.b\n",
        "name: Demo\nversion: 1\nmain: org.bukkit.Plugin\n",
        "name: Demo\nversion: 1\nmain: a.b\ncommands: []\n",
        "name: Demo\nversion: 1\nmain: a.b\ndepend: scalar\n",
        "name: Demo\nversion: 1\nmain: a.b\nload: bad\n",
        "name: Demo\nversion: 1\n",
    ] {
        assert!(
            PluginDescriptionFile::from_yaml(invalid).is_err(),
            "{invalid}"
        );
    }
    assert_eq!(
        description("Test", "load: startup\n").load_order,
        PluginLoadOrder::Startup
    );
}

#[test]
fn services_use_descending_priority_and_java_midpoint_ties() {
    let mut services = SimpleServicesManager::default();
    let first = Arc::new(1_u32);
    let second = Arc::new(2_u32);
    let third = Arc::new(3_u32);
    let plugin = PluginId::new("Provider");
    services.register(first.clone(), plugin.clone(), ServicePriority::Normal);
    services.register(second.clone(), plugin.clone(), ServicePriority::Normal);
    services.register(
        third.clone(),
        PluginId::new("Other"),
        ServicePriority::Normal,
    );
    services.register(Arc::new(4_u32), plugin.clone(), ServicePriority::Highest);
    services.register(Arc::new(5_u32), plugin.clone(), ServicePriority::Lowest);

    assert_eq!(
        services
            .registrations::<u32>()
            .iter()
            .map(|entry| *entry.provider)
            .collect::<Vec<_>>(),
        [4, 3, 2, 1, 5]
    );
    assert_eq!(*services.load::<u32>().unwrap(), 4);
    assert_eq!(services.unregister(&second), 1);
    assert_eq!(services.unregister_all(&plugin), 3);
    assert!(Arc::ptr_eq(&services.load::<u32>().unwrap(), &third));
    assert_eq!(services.drain_events().count(), 9);
    assert_eq!(services.unregister(&third), 1);
    assert!(services.known_services().is_empty());
}

#[test]
fn messenger_channel_validation_matches_canvas() {
    for (channel, normalized) in [
        ("BungeeCord", "bungeecord:main"),
        ("bungeecord:main", "BungeeCord"),
        (":", ":"),
        ("a:b:c", "a:b:c"),
        ("α:😀", "α:😀"),
        ("explicit:lower", "explicit:lower"),
    ] {
        assert_eq!(validate_and_correct_channel(channel).unwrap(), normalized);
    }
    assert_eq!(
        validate_and_correct_channel("A:a"),
        Err(MessagingError::UppercaseChannel)
    );
    assert_eq!(
        validate_and_correct_channel("no_colon"),
        Err(MessagingError::MissingSeparator)
    );
    let messenger = StandardMessenger::<()>::with_max_channel_size(3);
    assert!(messenger.is_reserved_channel(":😀").is_ok());
    assert!(
        matches!(messenger.is_reserved_channel("a:😀"), Err(MessagingError::ChannelNameTooLong(error)) if error.length == 4)
    );
    let mut messenger = StandardMessenger::<()>::default();
    assert!(messenger.is_reserved_channel("minecraft:register").unwrap());
    assert!(
        messenger
            .is_reserved_channel("minecraft:unregister")
            .unwrap()
    );
    assert!(matches!(
        messenger.register_outgoing(PluginId::new("P"), "minecraft:register"),
        Err(MessagingError::ReservedChannel(_))
    ));
}

#[test]
fn messenger_tracks_registration_and_dispatches_aliases() {
    let mut messenger = StandardMessenger::<u128>::default();
    let mut plugin = PluginBase::new(description("Demo", ""), PathBuf::new());
    let events = Arc::new(Mutex::new(Vec::new()));
    let events_for_listener = events.clone();
    let listener: Arc<dyn PluginMessageListener<u128>> =
        Arc::new(move |channel: &str, source: &u128, data: &[u8]| {
            events_for_listener
                .lock()
                .unwrap()
                .push((channel.to_owned(), *source, data.to_vec()));
            Ok(())
        });
    let registration = messenger
        .register_incoming(plugin.id().clone(), "BungeeCord", listener.clone())
        .unwrap();
    assert!(messenger.is_registration_valid(&registration));
    assert!(!StandardMessenger::<u128>::default().is_registration_valid(&registration));
    assert!(matches!(
        messenger.register_incoming(plugin.id().clone(), "BungeeCord", listener),
        Err(MessagingError::DuplicateRegistration)
    ));
    assert!(
        messenger
            .dispatch_incoming(&7, "bungeecord:main", b"ok")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        *events.lock().unwrap(),
        [("BungeeCord".into(), 7, b"ok".to_vec())]
    );

    messenger
        .register_outgoing(plugin.id().clone(), "example:out")
        .unwrap();
    assert_eq!(
        messenger.validate_plugin_message(&plugin, "example:out", b"ok"),
        Err(MessagingError::PluginDisabled)
    );
    plugin.set_enabled(true);
    assert!(
        messenger
            .validate_plugin_message(&plugin, "example:out", b"ok")
            .is_ok()
    );
    assert!(matches!(
        messenger.validate_plugin_message(&plugin, "example:other", b"ok"),
        Err(MessagingError::ChannelNotRegistered(_))
    ));
    assert!(matches!(
        messenger.validate_plugin_message(&plugin, "example:out", &vec![0; MAX_MESSAGE_SIZE + 1]),
        Err(MessagingError::MessageTooLarge(_))
    ));
    messenger
        .unregister_incoming(plugin.id(), None, None)
        .unwrap();
    assert!(!messenger.is_registration_valid(&registration));
}

struct MockEvent {
    cancelled: bool,
}

impl Event for MockEvent {
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[test]
fn plugin_dependency_loading_events_and_disable_cleanup() {
    let mut manager = SimplePluginManager::default();
    let plugin = |name, extra| {
        Box::new(PluginBase::new(description(name, extra), PathBuf::new())) as Box<dyn Plugin>
    };
    let ids = manager.load_all(vec![
        plugin("A", "depend: [Shared]\n"),
        plugin("Z", "provides: [Shared]\n"),
        plugin("Missing", "depend: [Absent]\n"),
    ]);
    assert_eq!(ids[0], Ok(PluginId::new("Z")));
    assert_eq!(ids[1], Ok(PluginId::new("A")));
    assert!(matches!(&ids[2], Err(PluginError::UnknownDependency(error)) if error.0 == "Absent"));
    manager.enable("A").unwrap();
    let low = RegisteredListener {
        plugin: PluginId::new("A"),
        priority: EventPriority::Low,
        ignore_cancelled: false,
        executor: Arc::new(|event| {
            event
                .as_any_mut()
                .downcast_mut::<MockEvent>()
                .unwrap()
                .cancelled = true;
            Ok(())
        }),
    };
    let high = RegisteredListener {
        plugin: PluginId::new("A"),
        priority: EventPriority::High,
        ignore_cancelled: true,
        executor: Arc::new(|_| Err("unexpected dispatch".to_owned())),
    };
    manager.register_event::<MockEvent>(high).unwrap();
    manager.register_event::<MockEvent>(low.clone()).unwrap();
    assert!(
        manager
            .call_event(&mut MockEvent { cancelled: false })
            .is_empty()
    );
    let mut timed = TimedRegisteredListener::new(low);
    timed
        .call_event(&mut MockEvent { cancelled: false })
        .unwrap();
    assert_eq!(timed.count, 1);
    assert!(timed.event_type.is_some());
    timed.reset();
    assert_eq!(timed.count, 0);
    manager
        .services
        .register(Arc::new(4_u32), PluginId::new("A"), ServicePriority::Normal);
    manager
        .messenger
        .register_outgoing(PluginId::new("A"), "a:out")
        .unwrap();
    manager.disable("A").unwrap();
    assert!(!manager.plugin("A").unwrap().is_enabled());
    assert!(!manager.services.is_provided_for::<u32>());
    assert!(manager.messenger.outgoing_channels(None).is_empty());
}

struct MockHost;

impl JavaPluginHost for MockHost {
    fn descriptor(&self, _: &Path) -> Result<String, InvalidDescriptionException> {
        Ok("name: Test\nversion: 1\nmain: example.Test\n".to_owned())
    }

    fn instantiate(
        &self,
        artifact: &Path,
        description: PluginDescriptionFile,
    ) -> Result<JavaPlugin, InvalidPluginException> {
        let mut plugin = JavaPlugin::new(
            PluginBase::new(description, PathBuf::new()),
            artifact.to_owned(),
            Box::new(()),
        );
        plugin.insert_resource("data/test".into(), b"contents".to_vec());
        Ok(plugin)
    }
}

#[test]
fn java_adapter_loads_metadata_and_exposes_resources() {
    let loader = JavaPluginLoader::new(Arc::new(MockHost));
    assert!(!loader.can_load(Path::new("plugin.zip")));
    let plugin = loader.load(Path::new("plugin.jar")).unwrap();
    assert_eq!(plugin.name(), "Test");
    assert_eq!(plugin.resource("data\\test"), Some(b"contents".as_slice()));
    assert_eq!(
        LibraryCoordinate::parse("org.example:item:2")
            .unwrap()
            .artifact,
        "item"
    );
    assert!(LibraryCoordinate::parse("org.example:item").is_none());

    let logged = Arc::new(Mutex::new(String::new()));
    let sink = logged.clone();
    let logger = PluginLogger::new(
        &description("Test", "prefix: Demo\n"),
        Arc::new(move |_, message| {
            *sink.lock().unwrap() = message.to_owned();
        }),
    );
    logger.log(LogLevel::Info, "ready");
    assert_eq!(*logged.lock().unwrap(), "[Demo] ready");
}

#[test]
fn missing_hard_dependencies_propagate_to_dependents() {
    let make = |name, extra| {
        Box::new(PluginBase::new(description(name, extra), PathBuf::new())) as Box<dyn Plugin>
    };
    let mut manager = SimplePluginManager::default();
    let results = manager.load_all(vec![
        make("Downstream", "depend: [Upstream]\n"),
        make("Upstream", "depend: [Absent]\n"),
    ]);
    assert_eq!(
        results,
        [
            Err(PluginError::UnknownDependency(UnknownDependencyException(
                "Absent".into()
            ))),
            Err(PluginError::UnknownDependency(UnknownDependencyException(
                "Upstream".into()
            ))),
        ]
    );
    assert!(manager.plugins().is_empty());
}

#[test]
fn awareness_without_yaml_payload() {
    let descriptor = description("Demo", "awareness:\n  - !@UTF8\n");
    assert!(descriptor.awareness.contains(&PluginAwareness::Utf8));
}

#[test]
fn service_registry_accepts_trait_object_providers() {
    trait Greeting: Send + Sync {
        fn greeting(&self) -> &'static str;
    }

    impl Greeting for () {
        fn greeting(&self) -> &'static str {
            "ready"
        }
    }

    let provider: Arc<dyn Greeting> = Arc::new(());
    let mut manager = SimpleServicesManager::default();
    manager.register(
        provider.clone(),
        PluginId::new("Demo"),
        ServicePriority::Normal,
    );
    assert_eq!(manager.load::<dyn Greeting>().unwrap().greeting(), "ready");
    assert_eq!(manager.unregister(&provider), 1);
    assert!(!manager.is_provided_for::<dyn Greeting>());
}
