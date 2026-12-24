use super::{PlayerData, child, child_mut, integer, invalid, string};
use crate::books::{self, RichWritten, Writable};
use crate::crafting::fireworks::{self, Explosion, Fireworks};
use crate::crafting::pot;
use crate::crafting::stew::{self, StewEffect};
use crate::item_components_crafting::{
    HolderSet, Identifier,
    equipment::{Equippable, Sound},
    wire::StreamCodec,
};
use crate::nbt::{Compound, Tag};
use crate::registry::{ItemMetadata, RegistrySnapshot};
use std::io;

pub(super) mod banner;
mod bundle;
mod container;
mod fish;
mod hive;
mod maps;
mod patrol;
mod profile;
mod resistance;
pub(super) mod stand;

fn valid_identifier(namespace: &str, path: &str) -> bool {
    let valid =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-');
    !namespace.is_empty()
        && !path.is_empty()
        && namespace.bytes().all(valid)
        && path.bytes().all(|b| valid(b) || b == b'/')
}

/// Network ids from MapPostProcessing.STREAM_CODEC. Only crafting previews
/// carry this component, and DataComponentPatch.CODEC omits it on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i8)]
pub enum MapPostProcessing {
    Lock = 0,
    Scale = 1,
}

impl MapPostProcessing {
    pub(crate) const COMPONENT: &str = "minecraft:map_post_processing";
}

/// A stack and its component patch. Unrecognized fields stay in the backing
/// inventory entry across count and component updates.
#[derive(Clone, Debug, Eq)]
pub struct Item {
    pub id: String,
    pub count: u8,
    components: Compound,
    // The live slot codec cannot project this component yet. Keep it on the
    // authoritative stack and include it in the persistent component patch.
    debug_stick_state: Option<Compound>,
    // Preserve patch order and stack comparisons, but never mistake an
    // unknown field from a save for a server-created transient component.
    map_preview: bool,
    // BundleContents.equals compares its items only. The selected
    // index follows an active stack but never changes its identity.
    bundle_selection: Option<u8>,
    // Identity of a launching stack for the lifetime of a Riptide spin.
    riptide_launch: Option<std::sync::Arc<()>>,
}

pub(crate) struct InstrumentDefinition<'a> {
    pub sound: Sound,
    pub use_duration: f32,
    pub range: f32,
    pub durability_damage: i32,
    pub description: Option<&'a Tag>,
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.count == other.count
            && self.id == other.id
            && self.components == other.components
            && self.debug_stick_state == other.debug_stick_state
            && self.map_preview == other.map_preview
    }
}

impl Item {
    pub(crate) const KNOWLEDGE_BOOK: &str = "minecraft:knowledge_book";
    pub(crate) const RECIPES: &str = "minecraft:recipes";

    pub(crate) fn recipe_keys(&self) -> Option<Vec<String>> {
        if self.id != Self::KNOWLEDGE_BOOK {
            return None;
        }
        let Some(value) = self.components.get(Self::RECIPES) else {
            return Some(Vec::new());
        };
        let Tag::List(names) = value else { return None };
        if names.len() > 256 {
            return None;
        }
        // A registry holder is resolved only when the book is used. Even a
        // missing key survives a save and reload and invalidates the whole list.
        let mut remaining = 4090usize - 6;
        names
            .iter()
            .map(|tag| {
                let Tag::String(name) = tag else { return None };
                remaining = remaining.checked_sub(name.as_utf16().len() + 2)?;
                let name = String::from_utf16(name.as_utf16()).ok()?;
                let (namespace, path) = name.split_once(':')?;
                valid_identifier(namespace, path).then_some(name)
            })
            .collect()
    }

    pub(crate) fn set_recipe_keys(&mut self, value: Tag) -> bool {
        if self.id != Self::KNOWLEDGE_BOOK {
            return false;
        }
        if matches!(&value, Tag::List(values) if values.is_empty()) {
            self.components.remove(Self::RECIPES);
        } else {
            self.components.insert(Self::RECIPES, value);
        }
        self.recipe_keys().is_some()
    }

    pub(crate) const INSTRUMENT: &str = "minecraft:instrument";
    pub(crate) const NO_INSTRUMENT: &str = "!minecraft:instrument";
    pub(crate) const HORN: &str = "minecraft:goat_horn";
    // Instruments.bootstrap maps holders to item.goat_horn.sound.0..7.
    // Registry ids may be in a different order.
    pub(crate) const HORNS: [&str; 8] = [
        "minecraft:ponder_goat_horn",
        "minecraft:sing_goat_horn",
        "minecraft:seek_goat_horn",
        "minecraft:feel_goat_horn",
        "minecraft:admire_goat_horn",
        "minecraft:call_goat_horn",
        "minecraft:yearn_goat_horn",
        "minecraft:dream_goat_horn",
    ];

    pub(crate) fn instrument_id(tag: &Tag) -> Option<Identifier> {
        let Tag::String(name) = tag else { return None };
        let name = String::from_utf16(name.as_utf16()).ok()?;
        Identifier::parse(&name)
            .ok()
            .filter(|id| !id.as_str().ends_with(':'))
    }

    pub(crate) fn instrument_definition(fields: &Compound) -> Option<InstrumentDefinition<'_>> {
        fn number(tag: &Tag) -> Option<f32> {
            let value = match *tag {
                Tag::Float(bits) => f32::from_bits(bits),
                Tag::Double(bits) => f64::from_bits(bits) as f32,
                Tag::Long(value) => value as f32,
                Tag::Int(value) => value as f32,
                Tag::Short(value) => f32::from(value),
                Tag::Byte(value) => f32::from(value),
                _ => return None,
            };
            value.is_finite().then_some(value)
        }

        let sound = match fields.get("sound_event")? {
            Tag::Compound(sound) => Sound::Direct {
                sound_id: Self::instrument_id(sound.get("sound_id")?)?,
                range: match sound.get("range") {
                    Some(value) => Some(number(value)?),
                    None => None,
                },
            },
            key => Sound::Reference(Self::instrument_id(key)?),
        };
        let use_duration = match fields.get("use_duration") {
            Some(value) => number(value)?,
            None => 7.0,
        };
        let range = number(fields.get("range")?)?;
        let durability_damage = match fields.get("durability_damage") {
            None => 0,
            Some(Tag::Byte(n)) => i32::from(*n),
            Some(Tag::Short(n)) => i32::from(*n),
            Some(Tag::Int(n)) => *n,
            Some(Tag::Long(n)) => i32::try_from(*n).ok()?,
            _ => return None,
        };
        (use_duration >= 0. && range > 0. && durability_damage >= 0).then_some(
            InstrumentDefinition {
                sound,
                use_duration,
                range,
                durability_damage,
                description: fields.get("description"),
            },
        )
    }

    pub(crate) fn set_instrument(&mut self, name: &str) -> io::Result<()> {
        self.set_instrument_component(Tag::String(name.into()))
    }

    pub(crate) fn set_instrument_component(&mut self, value: Tag) -> io::Result<()> {
        let value = match value {
            Tag::Compound(ref fields) if Self::instrument_definition(fields).is_some() => value,
            Tag::String(_) => {
                let name = Self::instrument_id(&value)
                    .ok_or_else(|| invalid("invalid instrument identifier"))?;
                if self.id == Self::HORN && name.as_str() == Self::HORNS[0] {
                    self.components.remove(Self::INSTRUMENT);
                    self.components.remove(Self::NO_INSTRUMENT);
                    return Ok(());
                }
                Tag::String(name.as_str().into())
            }
            _ => return Err(invalid("invalid instrument definition")),
        };
        self.components.remove(Self::NO_INSTRUMENT);
        self.components.insert(Self::INSTRUMENT, value);
        Ok(())
    }

    pub(crate) fn remove_instrument(&mut self, template: bool) {
        self.components.remove(Self::INSTRUMENT);
        if template || self.id == Self::HORN {
            self.components
                .insert(Self::NO_INSTRUMENT, Tag::Compound(Compound::new()));
        }
    }

    pub(crate) const MAP_ID: &str = "minecraft:map_id";
    pub(crate) const PAINTING: &str = "minecraft:painting";
    pub(crate) const PAINTING_VARIANT: &str = "minecraft:painting/variant";
    pub(crate) const PAINTING_TABLE: &str = "minecraft:painting_variant";

    pub(crate) fn painting_variant(&self) -> Option<String> {
        if self.id != Self::PAINTING {
            return None;
        }
        let Tag::String(name) = self.components.get(Self::PAINTING_VARIANT)? else {
            return None;
        };
        let key = String::from_utf16(name.as_utf16()).ok()?;
        let (namespace, path) = key.split_once(':')?;
        valid_identifier(namespace, path).then_some(key)
    }

    pub(crate) fn set_painting_variant(&mut self, key: &str) -> io::Result<()> {
        if self.id != Self::PAINTING
            || !key
                .split_once(':')
                .is_some_and(|(ns, path)| valid_identifier(ns, path))
        {
            return Err(invalid("invalid painting variant"));
        }
        self.components
            .insert(Self::PAINTING_VARIANT, Tag::String(key.into()));
        Ok(())
    }
    pub(crate) const LORE: &str = "minecraft:lore";

    fn conflicting_lore_key(&self) -> bool {
        ["!minecraft:lore", "!lore", "lore"]
            .iter()
            .any(|key| self.components.get(key).is_some())
    }

    /// Keep the original component tree, including styles and sibling order.
    /// The caller validates text when decoding or before sending the stack.
    pub(crate) fn add_text_name(&mut self, key: &str, tag: Tag) -> io::Result<()> {
        if !matches!(key, crate::anvil::CUSTOM_NAME | Self::PATROL_NAME)
            || self.components.get(key).is_some()
        {
            return Err(invalid("invalid or duplicate item name"));
        }
        self.components.insert(key, tag);
        Ok(())
    }

    /// The wire decoder has validated the component lines. A nested
    /// ItemStackTemplate retains an explicit default in its patch.
    pub(crate) fn add_lore(&mut self, lines: Vec<Tag>, template: bool) -> io::Result<()> {
        if self.conflicting_lore_key() || self.components.get(Self::LORE).is_some() {
            return Err(invalid("conflicting item lore"));
        }
        if !lines.is_empty() || template {
            self.components.insert(Self::LORE, Tag::List(lines));
        }
        Ok(())
    }

    pub fn new(id: &str, count: u8) -> io::Result<Self> {
        let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
        if !valid_identifier(namespace, path) {
            return Err(invalid("invalid item identifier"));
        }
        let id = format!("{namespace}:{path}");
        if id == "minecraft:air" || !(1..=99).contains(&count) {
            return Err(invalid("empty or invalid item stack"));
        }
        Ok(Self {
            id,
            count,
            components: Compound::new(),
            debug_stick_state: None,
            map_preview: false,
            bundle_selection: None,
            riptide_launch: None,
        })
    }

    pub(crate) fn mark_riptide_launch(&mut self) {
        self.riptide_launch = Some(std::sync::Arc::new(()));
    }

    pub(crate) fn same_riptide_launch(&self, other: &Self) -> bool {
        self.riptide_launch
            .as_ref()
            .zip(other.riptide_launch.as_ref())
            .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
    }

    pub(crate) fn blocks_attacks(
        &self,
        registry: Option<&crate::registry::RegistrySnapshot>,
    ) -> Option<crate::item_components_crafting::component::BlocksAttacks> {
        use crate::item_components_crafting::{component::BlocksAttacks, wire::StreamCodec};

        if self.components.get(BlocksAttacks::REMOVED).is_some() {
            return None;
        }
        match self.components.get(BlocksAttacks::ID) {
            // Older versions of the creative patch reader persisted the stream payload.
            Some(Tag::ByteArray(bytes)) => BlocksAttacks::decode(bytes, registry?).ok(),
            Some(tag) => BlocksAttacks::from_tag(tag),
            None => {
                let item = crate::item_behaviors_inventory::ItemId::by_name(&self.id)?.item();
                serde_json::from_str(item.component(BlocksAttacks::ID)?).ok()
            }
        }
    }

    pub fn components(&self) -> &Compound {
        &self.components
    }

    pub(crate) fn insert_patch_component(&mut self, key: &str, value: Tag) {
        self.components.insert(key, value);
    }

    const DEBUG_STICK_STATE: &str = "minecraft:debug_stick_state";

    pub(crate) fn debug_stick_property(&self, block: &str) -> Option<String> {
        let Tag::String(property) = self.debug_stick_state.as_ref()?.get(block)? else {
            return None;
        };
        Some(property.to_string_lossy())
    }

    pub(crate) fn set_debug_stick_property(&mut self, block: &str, property: &str) {
        self.debug_stick_state
            .get_or_insert_with(Compound::new)
            .insert(block, Tag::String(property.into()));
    }

    fn saved_components(&self) -> Compound {
        let mut components = self.components.clone();
        if let Some(state) = &self.debug_stick_state {
            components.insert(Self::DEBUG_STICK_STATE, Tag::Compound(state.clone()));
        }
        components
    }

    pub(crate) const MAX_STACK_SIZE: &str = "minecraft:max_stack_size";
    pub(crate) const MAX_DAMAGE: &str = "minecraft:max_damage";
    pub(crate) const UNBREAKABLE: &str = "minecraft:unbreakable";
    pub(crate) const LODESTONE_TRACKER: &str = "minecraft:lodestone_tracker";

    fn normalize_lodestone_tracker(&mut self) {
        let Some(Tag::Compound(tracker)) = self.components.get_mut(Self::LODESTONE_TRACKER) else {
            return;
        };
        if tracker.get("tracked").is_none() {
            tracker.insert("tracked", Tag::Byte(1));
        }
        // BlockPos accepts either NBT representation of its integer list.
        if let Some(Tag::Compound(target)) = tracker.get_mut("target")
            && let Some(Tag::List(pos)) = target.get("pos")
            && let [Tag::Int(x), Tag::Int(y), Tag::Int(z)] = pos.as_slice()
        {
            target.insert("pos", Tag::IntArray(vec![*x, *y, *z]));
        }
    }

    pub(crate) fn unbreakable(&self) -> bool {
        matches!(self.components.get(Self::UNBREAKABLE), Some(Tag::Compound(tag)) if tag.is_empty())
    }

    pub(crate) fn set_unbreakable(&mut self) {
        self.components
            .insert(Self::UNBREAKABLE, Tag::Compound(Compound::new()));
    }

    pub(crate) fn durability(&self, default: u32) -> u32 {
        match self.components.get(Self::MAX_DAMAGE) {
            Some(Tag::Int(n)) if *n > 0 => *n as u32,
            _ if self.components.get("!minecraft:max_damage").is_some() => 0,
            _ => default,
        }
    }

    pub(crate) fn set_durability(&mut self, maximum: u32, default: u32) -> io::Result<()> {
        if maximum == default {
            self.components.remove(Self::MAX_DAMAGE);
        } else {
            self.set_number(Self::MAX_DAMAGE, maximum)?;
        }
        Ok(())
    }

    // RepairItemRecipe and GrindstoneMenu both use the greater capacity
    // and a five-percent bonus. Each input has its own amount remaining.
    pub(crate) fn merge_durability(
        &mut self,
        first: &Self,
        second: &Self,
        registry: &RegistrySnapshot,
    ) -> Option<()> {
        let default = registry.item_metadata(registry.id("minecraft:item", &self.id)?)?;
        let a = first.durability(default.max_damage);
        let b = second.durability(default.max_damage);
        if a == 0 || b == 0 || self.stack_size(default.max_stack_size)? != 1 {
            return None;
        }
        let limit = a.max(b) as i32;
        let remaining = (a.saturating_sub(first.damage()) as i32)
            .wrapping_add(b.saturating_sub(second.damage()) as i32)
            .wrapping_add(limit.wrapping_mul(5) / 100);
        self.set_durability(limit as u32, default.max_damage).ok()?;
        self.set_damage(limit.wrapping_sub(remaining).clamp(0, limit) as u32)
            .ok()
    }

    pub(crate) fn stack_size(&self, default: u8) -> Option<u8> {
        match self.components.get(Self::MAX_STACK_SIZE) {
            None if self.components.get("!minecraft:max_stack_size").is_some() => Some(1),
            None => Some(default),
            Some(Tag::Int(size)) if (1..=99).contains(size) => Some(*size as u8),
            _ => None,
        }
    }

    pub(crate) const EQUIPPABLE: &str = "minecraft:equippable";

    pub(crate) fn equipment_fields(tag: &Tag) -> Option<Equippable> {
        let Tag::Compound(fields) = tag else { return None };
        let mut json = crate::paper_components_moonrise::adventure::tag_as_json(tag);
        for key in [
            "dispensable",
            "swappable",
            "damage_on_hurt",
            "equip_on_interact",
            "can_be_sheared",
        ] {
            if let Some(Tag::Byte(value)) = fields.get(key) {
                json[key] = (*value != 0).into();
            }
        }
        serde_json::from_value(json).ok()
    }

    pub(crate) fn equippable(&self, registry: &RegistrySnapshot) -> Option<Equippable> {
        if self.components.get("!minecraft:equippable").is_some() {
            return None;
        }
        match self.components.get(Self::EQUIPPABLE) {
            Some(Tag::ByteArray(bytes)) => Equippable::decode(bytes, registry).ok(),
            Some(tag) => Self::equipment_fields(tag),
            None => {
                let base = crate::item_behaviors_inventory::Items::by_name(&self.id)?;
                serde_json::from_str(base.component(Self::EQUIPPABLE)?).ok()
            }
        }
    }

    pub(crate) fn player_equipment(&self, registry: &RegistrySnapshot) -> Option<Equippable> {
        let gear = self.equippable(registry)?;
        let allowed = match &gear.allowed_entities {
            None => true,
            Some(HolderSet::Direct(ids)) => ids.iter().any(|id| id.as_str() == "minecraft:player"),
            Some(HolderSet::Tag(tag)) => {
                let player = registry.id("minecraft:entity_type", "minecraft:player")?;
                registry
                    .tag_ids("minecraft:entity_type", tag.as_str())
                    .ok()??
                    .contains(&player)
            }
        };
        allowed.then_some(gear)
    }

    /// ItemStack.validateComponents forbids combining MAX_DAMAGE and
    /// a stack size greater than one. Inventory-bearing containers must
    /// also stay single until their mutation can split a stacked holder.
    pub(crate) fn metadata(&self, registry: &RegistrySnapshot) -> Option<ItemMetadata> {
        let id = registry.id("minecraft:item", &self.id)?;
        let mut meta = *registry.item_metadata(id)?;
        if self.components.get("!minecraft:equippable").is_some() {
            meta.equipment_slot = None;
        } else if self.components.get(Self::EQUIPPABLE).is_some() {
            // EquipmentSlot stream IDs differ from the Java enum ordinals.
            let gear = self.equippable(registry)?;
            meta.equipment_slot = crate::armor::EQUIPMENT_SLOTS
                .iter()
                .position(|&slot| slot == gear.slot)
                .map(|slot| slot as u8);
        }
        if self.components.get("!minecraft:max_damage").is_some() {
            meta.max_damage = 0;
        }
        if self.components.get(Self::MAX_DAMAGE).is_some() {
            // On a non-tool, explicit DAMAGE (even zero) is what opts
            // the item into durability. Don't infer a hidden component.
            if meta.max_damage == 0 && self.components.get("minecraft:damage").is_none() {
                return None;
            }
            meta.max_damage = self.durability(0);
            if meta.max_damage == 0 {
                return None;
            }
        }
        if self.components.get(Self::MAX_STACK_SIZE).is_some()
            || self.components.get("!minecraft:max_stack_size").is_some()
            || self.components.get(Self::MAX_DAMAGE).is_some()
        {
            meta.max_stack_size = self.stack_size(meta.max_stack_size)?;
            if meta.max_stack_size > 1
                && (meta.max_damage != 0 || self.is_bundle() || self.is_shulker_box())
            {
                return None;
            }
        }
        Some(meta)
    }

    pub(crate) fn set_stack_size(&mut self, size: u8, default: u8, template: bool) {
        if size == default && !template {
            self.components.remove(Self::MAX_STACK_SIZE);
        } else {
            self.components
                .insert(Self::MAX_STACK_SIZE, Tag::Int(i32::from(size)));
        }
    }

    pub(crate) fn set_use_component(&mut self, key: &str, value: Compound) {
        self.components.insert(key, Tag::Compound(value));
        self.normalize_use_component(key);
    }

    pub(crate) fn remove_use_component(&mut self, key: &str, template: bool) {
        if template || crate::consumption::custom::removal::has_default(&self.id, key) {
            self.components.insert(key, Tag::Compound(Compound::new()));
        }
    }

    pub(crate) fn set_potion_scale(&mut self, value: f32) {
        self.components.insert(
            crate::consumption::drink::SCALE,
            Tag::Float(value.to_bits()),
        );
        self.normalize_use_component(crate::consumption::drink::SCALE);
    }

    fn normalize_use_component(&mut self, key: &str) {
        use crate::consumption::{custom, drink};
        let Some(tag) = self.components.get(key) else {
            return;
        };
        if key == drink::SCALE {
            if drink::scale(tag).is_some_and(|n| Some(n) == drink::default_scale(&self.id)) {
                self.components.remove(key);
            }
            return;
        }
        let default = match custom::Component::parse(key, tag, None) {
            Some(custom::Component::DeathProtection(steps)) => {
                self.id == custom::TOTEM && steps == custom::totem_effects()
            }
            Some(custom::Component::UseEffects(sprint, vibrations, speed)) => {
                if self.id.ends_with("_spear") {
                    sprint && !vibrations && speed == 1.
                } else {
                    !sprint && vibrations && speed == 0.2
                }
            }
            Some(custom::Component::Cooldown(value)) if value.group.is_none() => {
                match self.id.as_str() {
                    "minecraft:wind_charge" => value.seconds == 0.5,
                    "minecraft:ender_pearl" | "minecraft:chorus_fruit" => value.seconds == 1.,
                    _ => false,
                }
            }
            Some(custom::Component::Remainder(item))
                if item.count == 1 && !item.has_components() =>
            {
                custom::default_remainder(&self.id) == Some(item.id.as_str())
            }
            _ => false,
        };
        if default {
            self.components.remove(key);
        }
    }

    pub(crate) const OMINOUS_AMPLIFIER: &str = "minecraft:ominous_bottle_amplifier";

    pub(crate) fn ominous_amplifier(&self) -> Option<u8> {
        match self.components.get(Self::OMINOUS_AMPLIFIER) {
            None if self.id == "minecraft:ominous_bottle"
                && self.components.get(crate::consumption::custom::removal::NO_OMINOUS_AMPLIFIER).is_none() =>
            {
                Some(0)
            }
            Some(&Tag::Int(n @ 0..=4)) => Some(n as u8),
            _ => None,
        }
    }

    pub(crate) fn set_ominous_amplifier(&mut self, value: u32) -> io::Result<()> {
        if value > 4 {
            return Err(invalid("invalid ominous bottle amplifier"));
        }
        self.components.remove(crate::consumption::custom::removal::NO_OMINOUS_AMPLIFIER);
        // Amplifier zero is the item prototype, so it has no component patch.
        if value == 0 && self.id == "minecraft:ominous_bottle" {
            self.components.remove(Self::OMINOUS_AMPLIFIER);
        } else {
            self.set_number(Self::OMINOUS_AMPLIFIER, value)?;
        }
        Ok(())
    }

    pub fn has_components(&self) -> bool {
        !self.components.is_empty() || self.debug_stick_state.is_some()
    }

    pub fn map_id(&self) -> Option<i32> {
        if !self.is_map() {
            return None;
        }
        match self.components.get(Self::MAP_ID) {
            Some(&Tag::Int(id)) => Some(id),
            _ => None,
        }
    }

    fn check_map(&self) -> io::Result<()> {
        if !self.is_map()
            || !matches!(self.components.get(Self::MAP_ID), None | Some(Tag::Int(_)))
            || [
                "!minecraft:map_id",
                "map_id",
                "!map_id",
                "!minecraft:map_post_processing",
                "map_post_processing",
                "!map_post_processing",
            ]
            .iter()
            .any(|name| self.components.get(name).is_some())
            || (!self.map_preview && self.components.get(MapPostProcessing::COMPONENT).is_some())
        {
            return Err(invalid("unsupported map stack"));
        }
        Ok(())
    }

    pub fn set_map_id(&mut self, id: i32) -> io::Result<()> {
        self.check_map()?;
        self.components.insert(Self::MAP_ID, Tag::Int(id));
        Ok(())
    }

    pub fn map_post_processing(&self) -> Option<MapPostProcessing> {
        if !self.map_preview || !self.is_map() {
            return None;
        }
        match self.components.get(MapPostProcessing::COMPONENT)? {
            Tag::Byte(0) => Some(MapPostProcessing::Lock),
            Tag::Byte(1) => Some(MapPostProcessing::Scale),
            _ => None,
        }
    }

    pub fn set_map_post_processing(&mut self, value: Option<MapPostProcessing>) -> io::Result<()> {
        self.check_map()?;
        self.map_preview = value.is_some();
        if let Some(action) = value {
            self.components
                .insert(MapPostProcessing::COMPONENT, Tag::Byte(action as i8));
        } else {
            self.components.remove(MapPostProcessing::COMPONENT);
        }
        Ok(())
    }

    pub fn repair_cost(&self) -> i32 {
        match self.components.get("minecraft:repair_cost") {
            Some(Tag::Int(n)) if *n >= 0 => *n,
            _ => 0,
        }
    }

    pub fn set_repair_cost(&mut self, cost: i32) -> io::Result<()> {
        if cost < 0 {
            return Err(invalid("negative repair cost"));
        }
        if cost == 0 {
            self.components.remove("minecraft:repair_cost");
        } else {
            self.components
                .insert("minecraft:repair_cost", Tag::Int(cost));
        }
        Ok(())
    }

    /// Plain text only. Rich components remain in the saved patch and
    /// cannot be overwritten using the ordinary stack API.
    pub fn custom_name(&self) -> Option<String> {
        match self.components.get(crate::anvil::CUSTOM_NAME) {
            Some(Tag::String(name)) => String::from_utf16(name.as_utf16()).ok(),
            _ => None,
        }
    }

    pub fn set_custom_name(&mut self, name: Option<&str>) -> io::Result<()> {
        use crate::anvil::{CUSTOM_NAME, valid_name};
        if self
            .components
            .get(CUSTOM_NAME)
            .is_some_and(|tag| !matches!(tag,Tag::String(value) if valid_name(value)))
        {
            return Err(invalid("unsupported custom item name"));
        }
        if let Some(name) = name {
            let text = name.into();
            if !valid_name(&text) {
                return Err(invalid("invalid plain custom name"));
            }
            self.components.insert(CUSTOM_NAME, Tag::String(text));
        } else {
            self.components.remove(CUSTOM_NAME);
        }
        Ok(())
    }

    pub(crate) fn set_dyed_color(&mut self, rgb: i32) {
        self.components
            .insert(crate::crafting::dye::COMPONENT, Tag::Int(rgb));
    }

    pub fn set_explosion(&mut self, value: &Explosion) -> io::Result<()> {
        if self.id != fireworks::STAR
            || self
                .components
                .get(fireworks::EXPLOSION)
                .is_some_and(|old| Explosion::parse(old).is_none())
        {
            return Err(invalid("unsupported firework star"));
        }
        let tag = value
            .to_nbt()
            .ok_or_else(|| invalid("invalid firework explosion"))?;
        self.components.insert(fireworks::EXPLOSION, tag);
        Ok(())
    }

    pub fn writable_book(&self) -> Option<Writable> {
        if self.id != books::WRITABLE || self.components.get(books::WRITTEN_CONTENT).is_some() {
            return None;
        }
        match self.components.get(books::WRITABLE_CONTENT) {
            Some(tag) => Writable::parse(tag),
            None => Some(Writable::default()),
        }
    }

    pub fn written_book(&self) -> Option<RichWritten> {
        if self.id != books::WRITTEN || self.components.get(books::WRITABLE_CONTENT).is_some() {
            return None;
        }
        RichWritten::parse(self.components.get(books::WRITTEN_CONTENT)?)
    }

    pub fn set_writable_book(&mut self, value: &Writable) -> io::Result<()> {
        if self.writable_book().is_none() {
            return Err(invalid("unsupported writable book"));
        }
        if value.pages.is_empty() {
            self.components.remove(books::WRITABLE_CONTENT);
        } else {
            let tag = value
                .to_nbt()
                .ok_or_else(|| invalid("invalid book draft"))?;
            self.components.insert(books::WRITABLE_CONTENT, tag);
        }
        Ok(())
    }

    /// Signing transmutes the draft and removes its old pages. Cloning
    /// updates only written content, preserving the rest of the stack patch.
    pub fn set_written_book(&mut self, value: impl Into<RichWritten>) -> io::Result<()> {
        let signing = self.id == books::WRITABLE;
        if (signing && self.writable_book().is_none())
            || (!signing
                && (self.id != books::WRITTEN
                    || self.components.get(books::WRITABLE_CONTENT).is_some()
                    || self
                        .components
                        .get(books::WRITTEN_CONTENT)
                        .is_some_and(|tag| RichWritten::parse(tag).is_none())))
        {
            return Err(invalid("unsupported book contents"));
        }
        let tag = value
            .into()
            .to_nbt()
            .ok_or_else(|| invalid("invalid written book"))?;
        if signing {
            self.id = books::WRITTEN.into();
            self.components.remove(books::WRITABLE_CONTENT);
        }
        self.components.insert(books::WRITTEN_CONTENT, tag);
        Ok(())
    }

    pub fn set_fireworks(&mut self, value: &Fireworks) -> io::Result<()> {
        if self.id != fireworks::ROCKET
            || self
                .components
                .get(fireworks::FIREWORKS)
                .is_some_and(|old| Fireworks::parse(old).is_none())
        {
            return Err(invalid("unsupported firework rocket"));
        }
        if value.is_rocket_default() {
            self.components.remove(fireworks::FIREWORKS);
        } else {
            let tag = value
                .to_nbt()
                .ok_or_else(|| invalid("invalid rocket fireworks"))?;
            self.components.insert(fireworks::FIREWORKS, tag);
        }
        Ok(())
    }

    pub(crate) fn clear_dyed_color(&mut self) -> bool {
        self.components
            .remove(crate::crafting::dye::COMPONENT)
            .is_some()
    }

    pub(crate) fn set_pot_decorations(&mut self, sides: [&Item; 4]) -> io::Result<()> {
        self.set_pot_sides(sides.map(Some))
    }

    pub(crate) fn set_pot_sides(&mut self, sides: [Option<&Item>; 4]) -> io::Result<()> {
        if self.id != pot::ITEM
            || self.components.get(pot::COMPONENT).is_some()
            || !sides.iter().flatten().all(|s| pot::is_side(&s.id))
        {
            return Err(invalid("invalid or duplicate pot decorations"));
        }
        // The item prototype has four bricks. The block entity's EMPTY
        // decoration, including any absent sides, is a distinct patch.
        if !sides
            .iter()
            .all(|v| v.is_some_and(|s| s.id == "minecraft:brick" && !s.has_components()))
        {
            self.components
                .insert(pot::COMPONENT, Tag::Compound(pot::decorations(sides)));
        }
        Ok(())
    }

    pub(crate) fn set_stew_effect(&mut self, effect: StewEffect) -> io::Result<()> {
        if self.id != stew::ITEM || self.components.get(stew::COMPONENT).is_some() {
            return Err(invalid("invalid or duplicate stew effect"));
        }
        self.components.insert(stew::COMPONENT, effect.to_nbt());
        Ok(())
    }

    pub(crate) fn set_stew_effects(&mut self, effects: Vec<StewEffect>) {
        if !effects.is_empty() {
            let entries = effects.into_iter().map(StewEffect::entry_tag).collect();
            self.components.insert(stew::COMPONENT, Tag::List(entries));
        }
    }

    pub fn potion(&self) -> Option<String> {
        let Tag::Compound(fields) = self.components.get(crate::brewing::CONTENTS)? else {
            return None;
        };
        crate::brewing::potion_name(fields, None)
    }

    /// Potion tags match a base with optional cosmetic overrides but no
    /// custom effects, as in PotionContents.isPotionWithoutCustomEffects.
    pub fn is_water_potion(&self) -> bool {
        crate::consumption::drink::Bottle::from_item(self).is_some_and(|b| b.water())
    }

    /// PotionsPredicate.matches tests the base holder independently of the
    /// custom effects. This differs from an exact potion component match.
    pub fn base_potion(&self) -> Option<String> {
        crate::consumption::drink::Bottle::from_item(self)?.base
    }

    pub fn set_potion(
        &mut self,
        name: &str,
        registry: &crate::registry::RegistrySnapshot,
    ) -> io::Result<()> {
        use crate::brewing::{CONTENTS, POTIONS, potion_name};
        if let Some(old) = self.components.get(CONTENTS)
            && !matches!(old, Tag::Compound(fields) if potion_name(fields,Some(registry)).is_some())
        {
            return Err(invalid("unsupported potion contents"));
        }
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        if registry.id(POTIONS, &name).is_none() {
            return Err(invalid("unknown potion"));
        }
        let mut fields = Compound::new();
        fields.insert("potion", Tag::String(name.into()));
        self.components.insert(CONTENTS, Tag::Compound(fields));
        Ok(())
    }

    pub fn trim(&self) -> Option<crate::smithing::ArmorTrim> {
        let Tag::Compound(fields) = self.components.get(crate::smithing::TRIM)? else {
            return None;
        };
        crate::smithing::ArmorTrim::parse(fields, None)
    }

    pub fn set_trim(
        &mut self,
        material: &str,
        pattern: &str,
        registry: &crate::registry::RegistrySnapshot,
    ) -> io::Result<()> {
        use crate::smithing::{ArmorTrim, TRIM};
        if let Some(old) = self.components.get(TRIM)
            && !matches!(old, Tag::Compound(fields) if ArmorTrim::parse(fields, Some(registry)).is_some())
        {
            return Err(invalid("unsupported armor trim"));
        }
        let mut fields = Compound::new();
        for (key, value) in [("material", material), ("pattern", pattern)] {
            let name = if value.contains(':') {
                value.to_owned()
            } else {
                format!("minecraft:{value}")
            };
            fields.insert(key, Tag::String(name.into()));
        }
        if ArmorTrim::parse(&fields, Some(registry)).is_none() {
            return Err(invalid("unknown armor trim"));
        }
        self.components.insert(TRIM, Tag::Compound(fields));
        Ok(())
    }

    pub fn damage(&self) -> u32 {
        match self.components.get("minecraft:damage") {
            Some(Tag::Int(damage)) if *damage > 0 => *damage as u32,
            _ => 0,
        }
    }

    pub fn set_damage(&mut self, value: u32) -> io::Result<()> {
        if value == 0 && self.components.get(Self::MAX_DAMAGE).is_none() {
            self.components.remove("minecraft:damage");
        } else {
            self.set_number("minecraft:damage", value)?;
        }
        Ok(())
    }

    pub(crate) fn set_levels(&mut self, component: &str, levels: Compound) {
        if levels.is_empty() {
            self.components.remove(component);
        } else {
            self.set_exact_levels(component, levels);
        }
    }

    pub(crate) fn set_exact_levels(&mut self, component: &str, levels: Compound) {
        self.components.insert(component, Tag::Compound(levels));
    }

    pub(crate) fn set_number(&mut self, component: &str, value: u32) -> io::Result<()> {
        self.components.insert(
            component,
            Tag::Int(
                value
                    .try_into()
                    .map_err(|_| invalid("component value overflow"))?,
            ),
        );
        Ok(())
    }

    fn update(&self, fields: &mut Compound) {
        fields.insert("count", Tag::Int(self.count.into()));
        if self.has_components() {
            let mut components = self.saved_components();
            if self.map_preview {
                components.remove(MapPostProcessing::COMPONENT);
            }
            fields.insert("components", Tag::Compound(components));
        } else {
            fields.remove("components");
        }
    }

    pub(crate) fn parse_template(fields: &Compound) -> io::Result<Self> {
        let id = string(fields, "id")?.ok_or_else(|| invalid("missing item id"))?;
        let count = integer(fields, "count", 1)?
            .try_into()
            .map_err(|_| invalid("invalid item count"))?;
        let mut item = Self::new(&id, count)?;
        item.components = child(fields, "components")?.cloned().unwrap_or_default();
        item.normalize_lodestone_tracker();
        if matches!(
            item.components.get(Self::DEBUG_STICK_STATE),
            Some(Tag::Compound(_))
        ) && let Some(Tag::Compound(state)) = item.components.remove(Self::DEBUG_STICK_STATE)
        {
            item.debug_stick_state = Some(state);
        }
        for key in [Self::PROFILE, Self::NOTE_SOUND] {
            if let Some(value) = item
                .components
                .get(key)
                .and_then(|tag| Self::head_component(key, tag))
            {
                item.components.insert(key, value);
            }
        }
        item.normalize_banner_default();
        Ok(item)
    }

    pub(crate) fn parse(fields: &Compound) -> io::Result<Self> {
        use crate::consumption::{custom, drink};
        let mut item = Self::parse_template(fields)?;
        for key in custom::removal::KEYS {
            let Some(value) = item.components.get(key) else {
                continue;
            };
            if !matches!(value, Tag::Compound(body) if body.is_empty())
                || item.components.get(&key[1..]).is_some()
            {
                return Err(invalid("invalid use component removal"));
            }
            if !custom::removal::has_default(&item.id, key) {
                item.components.remove(key);
            }
        }
        for key in [
            custom::USE_EFFECTS,
            custom::COOLDOWN,
            custom::REMAINDER,
            custom::DEATH_PROTECTION,
            drink::SCALE,
        ] {
            item.normalize_use_component(key);
        }
        if item.id == Self::HORN
            && matches!(item.components.get(Self::INSTRUMENT), Some(Tag::String(name)) if *name == Self::HORNS[0])
        {
            item.components.remove(Self::INSTRUMENT);
        }
        item.normalize_hive();
        item.normalize_resistance();
        if item.id == Self::KNOWLEDGE_BOOK
            && matches!(item.components.get(Self::RECIPES), Some(Tag::List(entries)) if entries.is_empty())
        {
            item.components.remove(Self::RECIPES);
        }
        if item.id == books::WRITABLE
            && matches!(item.components.get(books::WRITABLE_CONTENT), Some(Tag::Compound(fields)) if fields.is_empty())
        {
            item.components.remove(books::WRITABLE_CONTENT);
        }
        if matches!(item.components.get(Self::CONTAINER),Some(Tag::List(entries)) if entries.is_empty())
            && item.container_capacity().is_some()
        {
            item.components.remove(Self::CONTAINER);
        }
        if item.is_bundle()
            && matches!(item.components.get(Self::BUNDLE_CONTENTS), Some(Tag::List(entries)) if entries.is_empty())
        {
            item.components.remove(Self::BUNDLE_CONTENTS);
        }
        // Every ItemStack prototype includes ItemLore.EMPTY.
        if matches!(item.components.get(Self::LORE), Some(Tag::List(lines)) if lines.is_empty())
            && !item.conflicting_lore_key()
        {
            item.components.remove(Self::LORE);
        }
        Ok(item)
    }

    fn replacement(id: Option<&str>, count: u8, old: &Option<Self>) -> io::Result<Option<Self>> {
        let Some(id) = id else { return Ok(None) };
        let mut item = Self::new(id, count)?;
        if let Some(old) = old
            && old.id == item.id
        {
            item.components.clone_from(&old.components);
            item.debug_stick_state.clone_from(&old.debug_stick_state);
            item.map_preview = old.map_preview;
            item.bundle_selection = old.bundle_selection;
        }
        Ok(Some(item))
    }

    pub(crate) fn compound(&self, slot: Option<usize>) -> Tag {
        let mut fields = Compound::new();
        if let Some(slot) = slot {
            fields.insert("Slot", Tag::Byte(slot as i8));
        }
        fields.insert("id", Tag::String(self.id.as_str().into()));
        self.update(&mut fields);
        Tag::Compound(fields)
    }
}

fn slot(fields: &Compound) -> io::Result<usize> {
    // ItemStackWithSlot.CODEC defaults absent Slot to 0 and reads an
    // unsigned byte. Entries outside the main inventory are preserved untouched.
    match fields.get("Slot") {
        None => Ok(0),
        Some(&Tag::Byte(n)) => Ok(n as u8 as usize),
        _ => Err(invalid("invalid inventory slot")),
    }
}

#[test]
fn custom_instrument_components_survive_saved_inventory() -> io::Result<()> {
    let mut reference = Item::new(Item::HORN, 1)?;
    reference.set_instrument("fixture:signal")?;
    let mut inline = Item::new(Item::HORN, 1)?;
    inline.set_instrument_component(Tag::Compound(crate::nbt::snbt::compound(
        r#"{sound_event:{sound_id:"fixture:signal",range:12.0f},use_duration:1.25f,range:33.0f,description:{text:"Signal",bold:1b},durability_damage:2}"#,
    ).unwrap()))?;
    let mut bundle = Item::new("minecraft:bundle", 1)?;
    bundle.set_bundle_contents(std::slice::from_ref(&inline), false)?;
    let mut chest = Item::new("minecraft:chest", 1)?;
    chest.set_container_items(&[Some(bundle), Some(reference.clone())])?;

    let uuid = [1; 16];
    let mut data = PlayerData::new_creative(
        "HornPlayer",
        uuid,
        super::PlayerPose {
            pos: [0., 64., 0.],
            ..Default::default()
        },
    )?;
    let items = [&reference, &inline, &chest];
    for (slot, item) in items.into_iter().enumerate() {
        data.set_stack(slot, Some(item.clone()))?;
    }
    let bytes = crate::nbt::write_file(&data.root).map_err(io::Error::other)?;
    let root = crate::nbt::read_file(&bytes, Default::default()).map_err(io::Error::other)?;
    let loaded = PlayerData::from_nbt(root, uuid)?;
    for (slot, item) in items.into_iter().enumerate() {
        assert_eq!(loaded.inventory(slot).unwrap().as_ref(), Some(item));
    }
    let contents = chest.container_items()?;
    let nested = contents[0].as_ref().unwrap().bundle_contents().unwrap();
    assert_eq!(nested, vec![inline]);
    assert_eq!(contents[1].as_ref(), Some(&reference));
    Ok(())
}

#[test]
fn debug_stick_state_round_trips_per_block_in_item_nbt() -> io::Result<()> {
    let mut item = Item::new("debug_stick", 1)?;
    item.set_debug_stick_property("minecraft:oak_log", "axis");
    item.set_debug_stick_property("minecraft:oak_stairs", "shape");
    item.set_debug_stick_property("minecraft:oak_stairs", "facing");
    for saved in [item.compound(Some(0)), item.template_tag()] {
        let Tag::Compound(fields) = saved else {
            unreachable!()
        };
        let Tag::Compound(patch) = fields.get("components").unwrap() else {
            unreachable!()
        };
        let Tag::Compound(state) = patch.get(Item::DEBUG_STICK_STATE).unwrap() else {
            unreachable!()
        };
        assert_eq!(state.len(), 2);
        let loaded = Item::parse(&fields)?;
        assert_eq!(loaded, item);
        assert_eq!(
            loaded.debug_stick_property("minecraft:oak_log").as_deref(),
            Some("axis")
        );
        assert_eq!(
            loaded
                .debug_stick_property("minecraft:oak_stairs")
                .as_deref(),
            Some("facing")
        );
        assert_eq!(loaded.debug_stick_property("minecraft:stone"), None);
    }
    Ok(())
}

pub(super) fn main_inventory(root: &Compound) -> io::Result<[Option<Item>; 36]> {
    slotted_inventory(root, "Inventory")
}

fn slotted_inventory<const N: usize>(root: &Compound, key: &str) -> io::Result<[Option<Item>; N]> {
    let mut result = std::array::from_fn(|_| None);
    let Some(inventory) = root.get(key) else {
        return Ok(result);
    };
    let Tag::List(list) = inventory else {
        return Err(invalid("invalid slotted inventory list"));
    };
    for tag in list {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid inventory item"));
        };
        if let Some(item) = result.get_mut(slot(fields)?) {
            if item.is_some() {
                return Err(invalid("duplicate player inventory slot"));
            }
            *item = Some(Item::parse(fields)?);
        }
    }
    Ok(result)
}

const EQUIPMENT: [&str; 7] = ["feet", "legs", "chest", "head", "offhand", "body", "saddle"];

pub(super) fn equipment(root: &Compound, index: usize) -> io::Result<Option<Item>> {
    let Some(equipment) = child(root, "equipment")? else {
        return Ok(None);
    };
    child(equipment, EQUIPMENT[index])?
        .map(Item::parse)
        .transpose()
}

impl PlayerData {
    /// Canvas allocates up to six rows. Visibility and the persisted
    /// prefix are selected by the server configuration and player grants.
    pub fn ender_items(&self) -> io::Result<[Option<Item>; 54]> {
        slotted_inventory(&self.root, "EnderItems")
    }

    /// Save the chosen number of rows, preserving components and unknown
    /// fields on unchanged stacks. Shorter slices explicitly retire hidden rows.
    pub fn set_ender_items(&mut self, slots: &[Option<Item>]) -> io::Result<()> {
        if !(9..=54).contains(&slots.len()) || !slots.len().is_multiple_of(9) {
            return Err(invalid("invalid EnderItems storage size"));
        }
        let previous = self.ender_items()?;
        let mut saved = Vec::new();
        for (index, stack) in slots.iter().enumerate() {
            let Some(item) = stack else { continue };
            Item::new(&item.id, item.count)?;
            if previous[index].as_ref().is_some_and(|old| old.id == item.id)
                && let Some(Tag::List(old)) = self.root.get("EnderItems")
                && let Some(Tag::Compound(fields)) = old.iter().find(
                    |entry| matches!(entry, Tag::Compound(fields) if slot(fields).ok() == Some(index))
                )
            {
                let mut fields = fields.clone();
                item.update(&mut fields);
                saved.push(Tag::Compound(fields));
            } else {
                saved.push(item.compound(Some(index)));
            }
        }
        if saved.is_empty() {
            self.root.remove("EnderItems");
        } else {
            self.root.insert("EnderItems", Tag::List(saved));
        }
        Ok(())
    }

    /// Inventory.save uses slots 0..=8 for the hotbar. Count changes preserve
    /// the entire old stack, including components. Changing ID replaces it.
    pub fn set_hotbar(&mut self, index: usize, id: Option<&str>, count: u8) -> io::Result<()> {
        if index >= 9 {
            return Err(invalid("slot outside player hotbar"));
        }
        self.set_inventory(index, id, count)
    }

    /// Player inventory indexing, as used by ClientboundSetPlayerInventoryPacket.
    /// This differs from the menu indexing used for creative slot edits.
    pub fn inventory(&self, index: usize) -> Option<&Option<Item>> {
        match index {
            0..=8 => Some(&self.info.hotbar[index]),
            9..=35 => Some(&self.info.storage[index - 9]),
            36..=39 => Some(&self.info.armor[index - 36]),
            40 => Some(&self.info.offhand),
            _ => None,
        }
    }

    pub fn set_inventory(&mut self, index: usize, id: Option<&str>, count: u8) -> io::Result<()> {
        let old = self
            .inventory(index)
            .ok_or_else(|| invalid("slot outside player inventory"))?;
        let new = Item::replacement(id, count, old)?;
        self.set_stack(index, new)
    }

    /// Assign an entire stack, including the patch. In contrast, set_inventory
    /// only updates the count when the existing item ID is unchanged.
    pub fn set_stack(&mut self, index: usize, new: Option<Item>) -> io::Result<()> {
        if let Some(item) = &new {
            Item::new(&item.id, item.count)?;
        }
        let old = match index {
            0..=8 => &mut self.info.hotbar[index],
            9..=35 => &mut self.info.storage[index - 9],
            36..=40 => return self.set_equipment(index - 36, new),
            _ => return Err(invalid("slot outside player inventory")),
        };
        if *old == new {
            return Ok(());
        }
        if self.root.get("Inventory").is_none() {
            self.root.insert("Inventory", Tag::List(Vec::new()));
        }
        let Some(Tag::List(items)) = self.root.get_mut("Inventory") else {
            unreachable!()
        };
        let found = items.iter().position(
            |item| matches!(item,Tag::Compound(fields) if slot(fields).ok()==Some(index)),
        );
        match (found, &new) {
            (Some(i), None) => {
                items.remove(i);
            }
            (Some(i), Some(item)) if old.as_ref().is_some_and(|prev| prev.id == item.id) => {
                let Tag::Compound(fields) = &mut items[i] else {
                    unreachable!()
                };
                item.update(fields);
            }
            (Some(i), Some(item)) => items[i] = item.compound(Some(index)),
            (None, Some(item)) => {
                let i = items.iter().position(|entry| matches!(entry,Tag::Compound(fields) if slot(fields).is_ok_and(|n| n > index))).unwrap_or(items.len());
                items.insert(i, item.compound(Some(index)));
            }
            (None, None) => unreachable!(),
        }
        *old = new;
        Ok(())
    }

    /// In this version the offhand lives in EntityEquipment, separate from
    /// the 36 main inventory slots. Other equipment is retained on every edit.
    pub fn set_offhand(&mut self, id: Option<&str>, count: u8) -> io::Result<()> {
        self.set_inventory(40, id, count)
    }

    /// Body and saddle have named equipment entries but no menu indices.
    pub fn set_hidden_equipment(&mut self, items: &[Option<Item>; 2]) -> io::Result<()> {
        for item in items.iter().flatten() {
            Item::new(&item.id, item.count)?;
        }
        for (index, item) in items.iter().enumerate() {
            self.set_equipment(5 + index, item.clone())?;
        }
        Ok(())
    }

    fn set_equipment(&mut self, index: usize, new: Option<Item>) -> io::Result<()> {
        let key = EQUIPMENT[index];
        let old = match index {
            0..=3 => &mut self.info.armor[index],
            4 => &mut self.info.offhand,
            _ => &mut self.info.hidden_equipment[index - 5],
        };
        if *old == new {
            return Ok(());
        }
        let equipment = child_mut(&mut self.root, "equipment");
        match &new {
            None => {
                equipment.remove(key);
                if equipment.is_empty() {
                    self.root.remove("equipment");
                }
            }
            Some(item) if old.as_ref().is_some_and(|prev| prev.id == item.id) => {
                item.update(child_mut(equipment, key));
            }
            Some(item) => {
                equipment.insert(key, item.compound(None));
            }
        }
        *old = new;
        Ok(())
    }
}

#[test]
fn map_preview_is_transient_but_unknown_saved_fields_are_preserved() {
    let mut map = Item::new("filled_map", 1).unwrap();
    map.set_map_id(-3).unwrap();
    let saved = map.compound(None);
    map.set_map_post_processing(Some(MapPostProcessing::Scale))
        .unwrap();
    assert!(crate::menu::supported(&map));
    assert_eq!(map.compound(None), saved);

    // A file claiming to store the same value has no Java codec. Preserve
    // the data, without admitting the item as a pending scale operation.
    let Tag::Compound(mut fields) = saved else {
        unreachable!()
    };
    fields.insert("components", Tag::Compound(map.components().clone()));
    let mut opaque = Item::parse(&fields).unwrap();
    assert!(!crate::menu::supported(&opaque));
    assert_eq!(opaque.map_post_processing(), None);
    assert!(opaque.set_map_post_processing(None).is_err());
    assert!(opaque.set_map_id(7).is_err());
    assert_eq!(opaque.compound(None), Tag::Compound(fields));
}

#[test]
fn hidden_equipment_round_trips_without_changing_menu_slots() -> io::Result<()> {
    let id = [7; 16];
    let mut data = PlayerData::new_creative("Gear", id, Default::default())?;
    assert_eq!(data.hidden_equipment, [None, None]);
    data.set_offhand(Some("torch"), 2)?;
    let items = [
        Some(Item::new("wolf_armor", 1)?),
        Some(Item::new("saddle", 1)?),
    ];
    data.set_hidden_equipment(&items)?;
    assert!(data.inventory(41).is_none());
    let mut restored = PlayerData::from_nbt(data.into_nbt(), id)?;
    assert_eq!(restored.hidden_equipment, items);
    restored.set_hidden_equipment(&[None, None])?;
    let restored = PlayerData::from_nbt(restored.into_nbt(), id)?;
    assert_eq!(restored.hidden_equipment, [None, None]);
    assert_eq!(restored.offhand.as_ref().unwrap().count, 2);
    Ok(())
}
