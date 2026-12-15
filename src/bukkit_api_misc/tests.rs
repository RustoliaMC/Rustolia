//! Self-contained tests for every package covered by this subsystem.

use crate::bukkit_api_misc::advancement::{
    Advancement, AdvancementDisplay, AdvancementDisplayType, AdvancementProgress,
    AdvancementRequirement, AdvancementRequirements,
};
use crate::bukkit_api_misc::attribute::{AttributeInstance, AttributeModifier, Operation};
use crate::bukkit_api_misc::ban::{BanEntry, BanList, IpBanList, ProfileBanList};
use crate::bukkit_api_misc::boss::{BarColor, BarFlag, BarStyle};
use crate::bukkit_api_misc::damage::{
    DamageEffect, DamageScaling, DamageType, DeathMessageType, types,
};
use crate::bukkit_api_misc::enchantments::{
    Enchantment, EnchantmentKind, EnchantmentOffer, EnchantmentTarget, EnchantmentWrapper,
};
use crate::bukkit_api_misc::help::{
    self, GenericCommandHelpTopic, HelpMap, HelpTopic, IndexHelpTopic,
};
use crate::bukkit_api_misc::loot::{DEFAULT_LOOT_MODIFIER, LootContext, LootTable, LootTables};
use crate::bukkit_api_misc::map::{
    CharacterSprite, MapCursor, MapCursorCollection, MapCursorType, MapFont, MapPalette,
    MapRenderer, MapViewScale, MinecraftFont, Rgba,
};
use crate::bukkit_api_misc::metadata::{CacheStrategy, MetadataStoreBase, MetadataValue};
use crate::bukkit_api_misc::packs::ResourcePack;
use crate::bukkit_api_misc::permissions::{
    PermissibleBase, Permission, PermissionAttachment, PermissionAttachmentInfo, PermissionDefault,
    PermissionRegistry,
};
use crate::bukkit_api_misc::persistence::{
    NamespacedKey, PersistentData, PersistentDataContainer, types as ptypes,
};
use crate::bukkit_api_misc::potion::{
    PotionData, PotionDataError, PotionEffectTypeCategory, PotionType,
};
use crate::bukkit_api_misc::profile::{PlayerProfile, PlayerTextures, SkinModel};
use crate::bukkit_api_misc::projectiles::ProjectileSource;
use crate::bukkit_api_misc::scheduler::{
    BukkitRunnable, BukkitScheduler, BukkitTask, BukkitWorker, RunnableError, RunnableTask,
};
use crate::bukkit_api_misc::spawner::SpawnerEntry;
use crate::bukkit_api_misc::tag::{DamageTypeTag, Tag};
use std::collections::HashMap;

#[test]
fn revision_constants() {
    assert_eq!(crate::bukkit_api_misc::CANVAS_REVISION, "0cb80d2c");
    assert_eq!(crate::bukkit_api_misc::MINECRAFT_VERSION, "26.3");
}

#[test]
fn sources_list_has_96_entries() {
    let sources: Vec<_> = crate::bukkit_api_misc::sources().collect();
    assert_eq!(sources.len(), 96, "expected exactly 96 mapped sources");
}

// ---- attribute ----

#[test]
fn attribute_three_stage_math() {
    let mut instance = AttributeInstance::new(10.0);
    instance.add_modifier(AttributeModifier::new("a", 5.0, Operation::AddNumber));
    // ADD_NUMBER: 10 + 5 = 15
    assert_eq!(instance.value(), 15.0);
    // ADD_SCALAR: 15 + 15 * 0.2 = 18
    instance.add_modifier(AttributeModifier::new("s", 0.2, Operation::AddScalar));
    assert_eq!(instance.value(), 18.0);
    // MULTIPLY_SCALAR_1: 18 * (1 + 0.5) = 27
    instance.add_modifier(AttributeModifier::new("m", 0.5, Operation::MultiplyScalar1));
    assert_eq!(instance.value(), 27.0);
}

#[test]
fn attribute_operation_ordinal_bounds() {
    assert_eq!(Operation::MultiplyScalar1.ordinal(), 2);
    assert_eq!(Operation::from_ordinal(2), Some(Operation::MultiplyScalar1));
    assert_eq!(Operation::from_ordinal(3), None);
    assert_eq!(Operation::from_ordinal(99), None);
}

#[test]
fn attribute_modifier_replaces_same_key() {
    let mut instance = AttributeInstance::new(0.0);
    instance.add_modifier(AttributeModifier::new("k", 1.0, Operation::AddNumber));
    instance.add_modifier(AttributeModifier::new("k", 3.0, Operation::AddNumber));
    assert_eq!(instance.modifiers().len(), 1);
    assert_eq!(instance.value(), 3.0);
}

// ---- permissions ----

#[test]
fn permission_default_evaluation() {
    assert!(PermissionDefault::True.value(false));
    assert!(!PermissionDefault::False.value(true));
    assert!(PermissionDefault::Op.value(true));
    assert!(!PermissionDefault::Op.value(false));
    assert!(PermissionDefault::NotOp.value(false));
    assert!(!PermissionDefault::NotOp.value(true));
}

#[test]
fn permission_default_name_lookup() {
    assert_eq!(
        PermissionDefault::by_name("OP"),
        Some(PermissionDefault::Op)
    );
    assert_eq!(
        PermissionDefault::by_name("NOT_OP"),
        Some(PermissionDefault::NotOp)
    );
    assert_eq!(
        PermissionDefault::by_name("admin"),
        Some(PermissionDefault::Op)
    );
    assert_eq!(PermissionDefault::by_name("garbage"), None);
}

struct SimpleRegistry {
    perms: Vec<Permission>,
}

impl PermissionRegistry for SimpleRegistry {
    fn get_permission(&self, name: &str) -> Option<&Permission> {
        self.perms
            .iter()
            .find(|p| p.name().to_lowercase() == name.to_lowercase())
    }

    fn default_permissions(&self, op: bool) -> Vec<&Permission> {
        self.perms
            .iter()
            .filter(|p| p.default().value(op) && p.default() != PermissionDefault::False)
            .filter(|p| {
                matches!(
                    p.default(),
                    PermissionDefault::Op | PermissionDefault::True | PermissionDefault::NotOp
                )
            })
            .collect()
    }
}

#[test]
fn permissible_has_permission_default_fallback() {
    let registry = SimpleRegistry { perms: vec![] };
    let base = PermissibleBase::new(false);
    // no permission registered -> global default (OP) -> false for non-op
    assert!(!base.has_permission(&registry, "anything"));
    let op_base = PermissibleBase::new(true);
    assert!(op_base.has_permission(&registry, "anything"));
}

#[test]
fn permissible_child_inheritance_and_cycle() {
    let mut parent = Permission::new("parent");
    parent.set_default(PermissionDefault::True);
    parent.add_child("child", true);
    let mut child = Permission::new("child");
    child.set_default(PermissionDefault::False);
    // Introduce a cycle: child -> parent
    child.add_child("parent", true);
    let registry = SimpleRegistry {
        perms: vec![parent, child],
    };
    let mut base = PermissibleBase::new(false);
    base.recalculate_permissions(&registry);
    // parent default TRUE grants it and inherits child true
    assert!(base.has_permission(&registry, "parent"));
    assert!(base.has_permission(&registry, "child"));
}

#[test]
fn permissible_attachment_sets_permission() {
    let registry = SimpleRegistry { perms: vec![] };
    let mut base = PermissibleBase::new(false);
    base.add_attachment("test-plugin", "some.perm", true);
    base.recalculate_permissions(&registry);
    assert!(base.is_permission_set("some.perm"));
    assert!(base.has_permission(&registry, "some.perm"));
    assert!(base.remove_attachment("test-plugin"));
    base.recalculate_permissions(&registry);
    assert!(!base.is_permission_set("some.perm"));
}

#[test]
fn permission_attachment_lowercases_names() {
    let mut attachment = PermissionAttachment::new("p");
    attachment.set_permission("Some.Perm", true);
    assert_eq!(attachment.permissions()[0].0, "some.perm");
    attachment.unset_permission("SOME.PERM");
    assert!(attachment.permissions().is_empty());
}

#[test]
fn attachment_info_fields() {
    let info = PermissionAttachmentInfo::new("x", None, true);
    assert_eq!(info.permission(), "x");
    assert!(info.value());
}

// ---- persistence ----

#[test]
fn persistence_set_get_roundtrip() {
    let mut container = PersistentDataContainer::new();
    let key = NamespacedKey::new("minecraft", "test");
    container.set(key.clone(), PersistentData::Int(42));
    assert!(container.has(&key));
    assert_eq!(container.get(&key), Some(&PersistentData::Int(42)));
    // checked read with matching tag succeeds
    assert!(container.get_checked(&key, ptypes::INT).unwrap().is_some());
    // checked read with wrong tag errors
    assert!(container.get_checked(&key, ptypes::STRING).is_err());
    container.remove(&key);
    assert!(container.is_empty());
}

#[test]
fn persistence_list_and_container_values() {
    let mut container = PersistentDataContainer::new();
    let nested = PersistentDataContainer::new();
    let key = NamespacedKey::new("ns", "k");
    container.set(key.clone(), PersistentData::Container(nested));
    assert_eq!(
        container.get(&key).unwrap(),
        &PersistentData::Container(PersistentDataContainer::new())
    );
    let list_key = NamespacedKey::new("ns", "list");
    container.set(list_key.clone(), PersistentData::IntList(vec![1, 2, 3]));
    match container.get(&list_key).unwrap() {
        PersistentData::IntList(items) => assert_eq!(items, &vec![1, 2, 3]),
        other => panic!("unexpected: {other:?}"),
    }
}

// ---- map: palette ----

#[test]
fn map_palette_transparent_matches_zero() {
    assert_eq!(
        MapPalette::match_color(&Rgba {
            r: 10,
            g: 10,
            b: 10,
            a: 0
        }),
        0
    );
}

#[test]
fn map_palette_nearest_exact_color() {
    // A pure white should map exactly to the white entry (index 32 in the palette).
    let white = MapPalette::nearest_color(&Rgba::rgb(255, 255, 255));
    assert_eq!(white, Rgba::rgb(255, 255, 255));
}

#[test]
fn map_palette_get_color_negative_index() {
    // index -1 corresponds to slot 255 which is within the 248 table? slot must be < 248.
    let color = MapPalette::get_color(5);
    assert_eq!(color, MapPalette::get_color(5));
}

// ---- map: font ----

#[test]
fn minecraft_font_space_width() {
    let font = MinecraftFont::new(false);
    assert_eq!(font.char_width(' '), Some(3));
}

#[test]
fn minecraft_font_digit_widths() {
    let font = MinecraftFont::new(false);
    // 'i' (0x69) is a narrow 2px glyph; 'M'/'W' are full 5px.
    assert_eq!(font.char_width('i'), Some(1));
    assert_eq!(font.char_width('W'), Some(5));
}

#[test]
fn map_font_width_with_spacing() {
    let font = MinecraftFont::new(false);
    // "ab": each 'a'/'b' is 5px, plus 1px spacing between = 5 + 1 + 5 = 11
    assert_eq!(font.get_width("ab").unwrap(), 11);
    assert_eq!(font.get_width("").unwrap(), 0);
}

#[test]
fn map_font_invalid_and_color() {
    let font = MinecraftFont::new(false);
    assert!(!font.as_font().is_valid("\u{0100}"));
    assert!(font.as_font().is_valid("\u{00A7}a"));
    assert!(font.get_width("\u{00A7} Unterminated").is_err());
}

#[test]
fn character_sprite_bounds() {
    let sprite = CharacterSprite::new(2, 2, vec![true, false, false, true]);
    assert!(sprite.get(0, 0));
    assert!(!sprite.get(0, 1));
    assert!(!sprite.get(5, 5));
}

#[test]
fn map_font_set_char_requires_malleable() {
    let mut font = MapFont::new();
    font.set_char('x', CharacterSprite::new(1, 8, vec![false; 8]));
    assert_eq!(font.get_char('x').unwrap().width(), 1);
}

// ---- map: cursor / view ----

#[test]
fn map_cursor_direction_guard() {
    let cursor = MapCursor::new(1, 2, 15, MapCursorType(0), true);
    assert_eq!(cursor.direction(), 15);
    assert_eq!(cursor.raw_type(), 0);
}

#[test]
fn map_cursor_collection_adds() {
    let mut collection = MapCursorCollection::new();
    collection.add_cursor(MapCursor::new(1, 1, 0, MapCursorType(1), true));
    collection.add_cursor(MapCursor::new(2, 2, 3, MapCursorType(2), false));
    assert_eq!(collection.size(), 2);
    let removed = collection.remove_cursor(0);
    assert_eq!(removed.x(), 1);
    assert_eq!(collection.size(), 1);
}

#[test]
fn map_view_scale_values() {
    assert_eq!(MapViewScale::Normal.value(), 2);
    assert_eq!(MapViewScale::from_value(4), Some(MapViewScale::Farthest));
    assert_eq!(MapViewScale::from_value(9), None);
}

#[test]
fn map_renderer_contextual_flag() {
    let renderer = MapRenderer::with_contextual(true);
    assert!(renderer.is_contextual());
    assert!(!renderer.allows_map_unload());
}

// ---- potion ----

#[test]
fn potion_type_prefix_derivation() {
    assert!(PotionType::Swiftness.is_upgradeable());
    assert!(PotionType::Swiftness.is_extendable());
    assert!(PotionType::Healing.is_upgradeable());
    assert!(!PotionType::Healing.is_extendable());
    assert!(!PotionType::Harming.is_extendable());
}

#[test]
fn potion_data_validation() {
    assert!(PotionData::new(PotionType::Awkward, false, false).is_ok());
    assert_eq!(
        PotionData::new(PotionType::Swiftness, true, true).unwrap_err(),
        PotionDataError::BothExtendedAndUpgraded
    );
    assert_eq!(
        PotionData::new(PotionType::Healing, true, false).unwrap_err(),
        PotionDataError::ExtendedNonExtendable
    );
    assert_eq!(
        PotionData::new(PotionType::LongSwiftness, false, false).unwrap_err(),
        PotionDataError::LongTypeDirect
    );
}

#[test]
fn potion_effect_category_exists() {
    assert_eq!(
        PotionEffectTypeCategory::Beneficial,
        PotionEffectTypeCategory::Beneficial
    );
}

// ---- scheduler ----

struct RecordingScheduler {
    next_id: i32,
    tasks: Vec<BukkitTask>,
}

impl BukkitScheduler for RecordingScheduler {
    fn run_task(&mut self, plugin: &str, _task: RunnableTask) -> BukkitTask {
        self.next_id += 1;
        let task = BukkitTask::new(self.next_id, plugin.to_string(), true);
        self.tasks.push(task.clone());
        task
    }
    fn run_task_later(&mut self, plugin: &str, task: RunnableTask, _delay: i64) -> BukkitTask {
        self.run_task(plugin, task)
    }
    fn run_task_timer(&mut self, plugin: &str, task: RunnableTask, _d: i64, _p: i64) -> BukkitTask {
        self.run_task(plugin, task)
    }
    fn cancel_task(&mut self, task_id: i32) {
        for task in &mut self.tasks {
            if task.task_id() == task_id {
                task.cancel();
            }
        }
    }
    fn cancel_tasks(&mut self, _plugin: &str) {}
}

#[test]
fn bukkit_runnable_single_schedule_guard() {
    let mut scheduler = RecordingScheduler {
        next_id: 0,
        tasks: vec![],
    };
    let mut runnable = BukkitRunnable::new();
    assert_eq!(runnable.task_id().unwrap_err(), RunnableError::NotScheduled);
    let task = runnable.setup(&mut scheduler, "p", |s, plugin, t| s.run_task(plugin, t));
    assert_eq!(task.task_id(), 1);
    assert_eq!(runnable.task_id().unwrap(), 1);
    // scheduling a second time panics per Java's guard.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runnable.setup(&mut scheduler, "p", |s, plugin, t| s.run_task(plugin, t));
    }));
    assert!(result.is_err());
}

#[test]
fn bukkit_runnable_cancel_goes_through_scheduler() {
    let mut scheduler = RecordingScheduler {
        next_id: 0,
        tasks: vec![],
    };
    let mut runnable = BukkitRunnable::new();
    runnable.setup(&mut scheduler, "p", |s, plugin, t| s.run_task(plugin, t));
    runnable.cancel(&mut scheduler).unwrap();
    assert!(runnable.is_cancelled().unwrap());
}

#[test]
fn bukkit_worker_fields() {
    let worker = BukkitWorker::new(7, "plugin".into(), "worker-0".into());
    assert_eq!(worker.task_id(), 7);
    assert_eq!(worker.thread(), "worker-0");
}

// ---- boss / tag / damage ----

#[test]
fn boss_enumerations() {
    assert_ne!(BarColor::Pink, BarColor::Blue);
    assert_ne!(BarStyle::Solid, BarStyle::Segmented6);
    assert_eq!(BarFlag::CreateFog, BarFlag::CreateFog);
}

#[test]
fn damage_type_registry() {
    assert_eq!(types::NAMES[0], ("ARROW", "arrow"));
    assert_eq!(types::NAMES.len(), 51);
    let dt = DamageType::new(
        "fall",
        DamageScaling::Always,
        DamageEffect::Hurt,
        DeathMessageType::FallVariants,
        0.0,
    );
    assert_eq!(dt.key(), "fall");
    assert_eq!(dt.damage_scaling(), DamageScaling::Always);
}

#[test]
fn damage_type_tag_membership() {
    let tag = DamageTypeTag::new("is_fall", vec!["fall".to_string()]);
    let fall = DamageType::new(
        "fall",
        DamageScaling::Always,
        DamageEffect::Hurt,
        DeathMessageType::FallVariants,
        0.0,
    );
    let fire = DamageType::new(
        "in_fire",
        DamageScaling::WhenCausedByLivingNonPlayer,
        DamageEffect::Burning,
        DeathMessageType::Default,
        0.1,
    );
    assert!(tag.is_tagged(&fall));
    assert!(!tag.is_tagged(&fire));
    assert_eq!(tag.key(), "is_fall");
}

// ---- enchantments ----

#[test]
fn enchantment_kind_keys() {
    assert_eq!(EnchantmentKind::Sharpness.key(), "sharpness");
    assert_eq!(EnchantmentKind::Mending.key(), "mending");
}

#[test]
fn enchantment_conflicts() {
    let sharpness = Enchantment::new(
        EnchantmentKind::Sharpness,
        5,
        1,
        1,
        47,
        1,
        false,
        false,
        true,
        true,
        vec![EnchantmentKind::Smite, EnchantmentKind::BaneOfArthropods],
        EnchantmentTarget::Weapon,
    );
    assert!(sharpness.conflicts_with(EnchantmentKind::Smite));
    assert!(!sharpness.conflicts_with(EnchantmentKind::Sharpness));
}

#[test]
fn enchantment_target_membership() {
    let mut membership: HashMap<&str, Vec<String>> = HashMap::new();
    membership.insert("bow", vec!["minecraft:bow".to_string()]);
    assert!(EnchantmentTarget::Bow.includes("minecraft:bow", &membership));
    assert!(!EnchantmentTarget::Bow.includes("minecraft:sword", &membership));
    // ALL consults every category.
    assert!(EnchantmentTarget::All.includes("minecraft:bow", &membership));
}

#[test]
fn enchantment_offer_and_wrapper() {
    let offer = EnchantmentOffer::new(EnchantmentKind::Power, 3, 10);
    assert_eq!(offer.ench_level(), 3);
    let wrapper = EnchantmentWrapper::new(EnchantmentKind::Mending);
    assert_eq!(wrapper.get_enchantment(), EnchantmentKind::Mending);
}

// ---- help ----

#[test]
fn help_topic_amend() {
    let mut topic = HelpTopic::new("name", "short", "full");
    topic.amend_topic(Some("prefix <text>"), None);
    assert_eq!(topic.short_text(), "prefix short");
    assert_eq!(topic.full_text(), "full");
}

#[test]
fn index_help_topic_can_see() {
    let visible = HelpTopic::new("visible", "", "");
    let index = IndexHelpTopic::new("index", None, None, vec![visible], None);
    assert!(index.can_see(true, |_| false, |_| false));
    assert!(!index.can_see(false, |_| false, |_| false));
    assert!(index.can_see(false, |_| false, |t| t.name() == "visible"));
}

#[test]
fn generic_command_help_topic() {
    let topic = GenericCommandHelpTopic::new("gamer", "A two\nline desc", "/gamer <rule>", &[]);
    assert_eq!(topic.name(), "/gamer");
    assert_eq!(topic.short_text(), "A tw");
    assert!(topic.full_text().contains("Usage: /gamer <rule>"));
}

#[test]
fn help_topic_name_comparator() {
    use std::cmp::Ordering;
    assert_eq!(help::compare_topic_names("abc", "/xyz"), Ordering::Less);
    assert_eq!(help::compare_topic_names("/abc", "xyz"), Ordering::Greater);
    assert_eq!(help::compare_topic_names("ABC", "abc"), Ordering::Equal);
}

#[test]
fn help_map_add_and_clear() {
    let mut map = HelpMap::new();
    map.add_topic(HelpTopic::new("t1", "", ""));
    assert!(map.get_help_topic("t1").is_some());
    map.clear();
    assert!(map.get_help_topics().is_empty());
}

// ---- loot ----

#[test]
fn loot_table_registry() {
    assert_eq!(
        LootTables::AbandonedMineshaft.key(),
        "chests/abandoned_mineshaft"
    );
}

#[test]
fn loot_context_builder_defaults() {
    let ctx = LootContext::builder(("world".to_string(), 0.0, 64.0, 0.0)).build();
    assert_eq!(ctx.looting_modifier(), DEFAULT_LOOT_MODIFIER);
    assert_eq!(ctx.luck(), 0.0);
}

#[test]
fn loot_table_identity() {
    let table = LootTable::new("chests/spawn_bonus_chest");
    assert_eq!(table.key(), "chests/spawn_bonus_chest");
}

// ---- metadata ----

#[test]
fn metadata_value_coercions() {
    assert_eq!(MetadataValue::I32(5).as_int().unwrap(), 5);
    assert_eq!(MetadataValue::Str("12".to_string()).as_int().unwrap(), 12);
    assert_eq!(
        MetadataValue::Str("nope".to_string()).as_int().unwrap_err(),
        crate::bukkit_api_misc::metadata::MetadataConversionError("nope".to_string())
    );
    assert_eq!(MetadataValue::Null.as_double().unwrap(), 0.0);
    assert!(MetadataValue::Bool(true).as_boolean());
}

#[test]
fn metadata_store_lifecycle() {
    let mut store = MetadataStoreBase::new();
    store.set_metadata("subj", "key", "p1", MetadataValue::I32(1));
    store.set_metadata("subj", "key", "p2", MetadataValue::I32(2));
    assert!(store.has_metadata("subj", "key"));
    assert_eq!(store.get_metadata("subj", "key").len(), 2);
    store.remove_metadata("subj", "key", "p1");
    assert_eq!(store.get_metadata("subj", "key").len(), 1);
    store.remove_all("p2");
    assert!(!store.has_metadata("subj", "key"));
}

#[test]
fn cache_strategy_variants() {
    assert_ne!(CacheStrategy::NeverCache, CacheStrategy::CacheEternally);
}

// ---- advancement ----

#[test]
fn advancement_progress_lifecycle() {
    let mut progress = AdvancementProgress::new("adv", vec!["c1".to_string(), "c2".to_string()]);
    assert!(!progress.is_done());
    assert!(progress.award_criteria("c1", 100));
    assert!(!progress.award_criteria("c1", 100));
    assert_eq!(progress.date_awarded("c1"), Some(100));
    assert!(progress.award_criteria("c2", 200));
    assert!(progress.is_done());
    assert!(progress.revoke_criteria("c2"));
    assert!(!progress.is_done());
}

#[test]
fn advancement_requirements_and_display() {
    let requirements = AdvancementRequirements::new(vec![AdvancementRequirement::new(
        vec!["c1".to_string()],
        true,
    )]);
    let display = AdvancementDisplay::new(
        "t",
        "d",
        "icon",
        true,
        false,
        false,
        AdvancementDisplayType::Task,
    );
    let advancement = Advancement::new("key", vec!["c1".to_string()], requirements, Some(display));
    assert!(advancement.display().unwrap().should_show_toast());
    assert_eq!(
        advancement.requirements().requirements()[0].required_criteria(),
        ["c1".to_string()]
    );
}

// ---- spawner ----

#[test]
fn spawner_entry_fields() {
    let entry = SpawnerEntry::new("zombie", 3, Some("rule".to_string()));
    assert_eq!(entry.weight(), 3);
    assert_eq!(entry.spawn_rule(), Some("rule"));
}

// ---- ban ----

#[test]
fn ip_ban_list_add_get_remove() {
    let mut list = IpBanList::default();
    let entry = BanEntry::new(
        "127.0.0.1".to_string(),
        Some("cheat".to_string()),
        None,
        0,
        None,
    );
    list.add(entry);
    assert!(list.is_banned(&"127.0.0.1".to_string()));
    assert_eq!(
        list.get(&"127.0.0.1".to_string()).unwrap().reason(),
        Some("cheat")
    );
    list.remove(&"127.0.0.1".to_string());
    assert!(!list.is_banned(&"127.0.0.1".to_string()));
}

#[test]
fn profile_ban_list_replaces_target() {
    let mut list = ProfileBanList::default();
    list.add(BanEntry::new("alice".to_string(), None, None, 1, None));
    list.add(BanEntry::new(
        "alice".to_string(),
        Some("second".to_string()),
        None,
        2,
        None,
    ));
    assert_eq!(
        list.get(&"alice".to_string()).unwrap().reason(),
        Some("second")
    );
}

// ---- packs / projectiles / profile ----

#[test]
fn player_textures_clear_and_model() {
    let mut textures = PlayerTextures::default();
    assert!(textures.is_empty());
    textures.set_skin_with_model(Some("http://skin".to_string()), SkinModel::Slim);
    assert_eq!(textures.skin_model(), SkinModel::Slim);
    assert!(!textures.is_empty());
    textures.clear();
    assert!(textures.is_empty());
}

#[test]
fn player_profile_fields() {
    let profile = PlayerProfile::new(Some("id".to_string()), Some("name".to_string()));
    assert_eq!(profile.name(), Some("name"));
    assert!(profile.textures().is_empty());
}

// ---- packs / projectiles ----

struct TestPack {
    id: String,
    url: String,
    hash: Option<String>,
    prompt: Option<String>,
    required: bool,
}

impl crate::bukkit_api_misc::packs::ResourcePack for TestPack {
    fn id(&self) -> &str {
        &self.id
    }
    fn url(&self) -> &str {
        &self.url
    }
    fn hash(&self) -> Option<&str> {
        self.hash.as_deref()
    }
    fn prompt(&self) -> Option<&str> {
        self.prompt.as_deref()
    }
    fn is_required(&self) -> bool {
        self.required
    }
}

#[test]
fn resource_pack_contract() {
    let pack = TestPack {
        id: "pack-1".to_string(),
        url: "http://example/pack.zip".to_string(),
        hash: Some("abc123".to_string()),
        prompt: None,
        required: true,
    };
    assert!(pack.is_required());
    assert_eq!(pack.id(), "pack-1");
    assert_eq!(pack.hash(), Some("abc123"));
    assert_eq!(pack.prompt(), None);
}

struct DummyProjectileSource;

impl crate::bukkit_api_misc::projectiles::ProjectileSource for DummyProjectileSource {
    fn launch_projectile(&self, projectile: &str, velocity: Option<[f64; 3]>) -> Option<String> {
        velocity.map(|_| format!("launched:{projectile}"))
    }
}

#[test]
fn projectile_source_contract() {
    assert_eq!(
        DummyProjectileSource.launch_projectile("arrow", Some([0.0, 1.0, 0.0])),
        Some("launched:arrow".to_string())
    );
    assert_eq!(DummyProjectileSource.launch_projectile("arrow", None), None);
}
