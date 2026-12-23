use super::*;
mod entity;
use crate::components::{
    ComponentValueCodec, DataComponentMap, SavedComponents,
    predicates::{HolderSet, PredicateContext},
};
use crate::data_core::Identifier;
use crate::datapack::DataPackOverlay;
use crate::loot_tables::{
    LootContextParamSets as Sets, LootRegistry, LootStack, LootTable, LootWorld,
    enchanting::LootEnchantment,
    functions::LootItemFunction,
    params::LootParam,
    predicates::{Condition, LootPredicates},
};
use crate::predicates::{
    entity::EntityContext,
    item::ItemView,
    world::{BlockEntityView, BlockPos, Position, PropertyDomain, StateKind, WorldView},
};
use crate::protocol::invalid;
pub(crate) use entity::{Actor as CriterionActor, LiveReward};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt, sync::Arc};

pub(super) struct Tables {
    data: LootRegistry,
    suppressed: BTreeSet<String>,
    vanilla_rewards: BTreeSet<String>,
    furnaces: Option<Arc<crate::furnace::Furnaces>>,
}

impl fmt::Debug for Tables {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatapackLoot")
            .field("tables", &self.data.tables.len())
            .field("predicates", &self.data.predicates.len())
            .field("modifiers", &self.data.modifiers.len())
            .finish()
    }
}

struct Codecs<'a> {
    overlay: &'a DataPackOverlay,
    registry: &'a RegistrySnapshot,
}

impl ComponentValueCodec for Codecs<'_> {
    fn validate_holder(&self, registry: &str, id: &str, tag: bool) -> io::Result<()> {
        if !tag && registry == "minecraft:predicate" && self.overlay.predicate_json(id).is_none() {
            let key = Identifier::parse(id)?;
            if [
                LootPredicates::TOOL_CAN_SILK_TOUCH,
                LootPredicates::TOOL_CAN_SHEAR,
                LootPredicates::FAST_FURNACE,
            ]
            .contains(&id)
                && !self.overlay.filters_vanilla("predicate", &key)
            {
                return Ok(());
            }
        }
        let exists = if tag {
            self.overlay.resolve_tag(registry, id)?.is_some()
        } else {
            self.overlay.resource_json(registry, id).is_some()
        };
        if exists {
            Ok(())
        } else {
            self.registry.validate_holder(registry, id, tag)
        }
    }
}

// Accept the plural fields used in older loot formats as well as the
// singular condition and modifier codecs used by the current server.
fn normalize(mut value: Value) -> Value {
    match &mut value {
        Value::Array(values) => {
            for value in values {
                *value = normalize(value.take());
            }
        }
        Value::Object(fields) => {
            if let Some(kind) = fields.remove("function") {
                if matches!(
                    fields.get("type").unwrap_or(&kind).as_str(),
                    Some("minecraft:reference" | "reference")
                ) && let Some(name) = fields.remove("name")
                {
                    return name;
                }
                fields.entry("type").or_insert(kind);
            }
            if fields.get("condition").is_some_and(Value::is_string)
                && !fields.contains_key("type")
                && !fields.contains_key("entries")
                && !fields.contains_key("rolls")
            {
                let kind = fields.remove("condition").expect("condition exists");
                fields.insert("type".into(), kind);
            }
            if let Some(conditions) = fields.remove("conditions") {
                let terms = normalize(conditions);
                fields
                    .entry("condition")
                    .or_insert(json!({"type":"minecraft:all_of","terms":terms}));
            }
            if fields
                .get("type")
                .and_then(Value::as_str)
                .is_none_or(|kind| kind.strip_prefix("minecraft:").unwrap_or(kind) != "sequence")
                && let Some(functions) = fields.remove("functions")
            {
                fields.entry("modifier").or_insert(normalize(functions));
            }
            let kind = fields
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match kind.strip_prefix("minecraft:").unwrap_or(kind) {
                "block_state_property" => {
                    fields.insert("type".into(), Value::String("minecraft:match_block".into()));
                    if let Some(block) = fields.remove("block") {
                        fields.insert("blocks".into(), block);
                    }
                    if let Some(properties) = fields.remove("properties") {
                        fields.insert("state".into(), properties);
                    }
                }
                "tag" => {
                    if let Some(name) = fields
                        .remove("name")
                        .and_then(|name| name.as_str().map(str::to_owned))
                    {
                        fields
                            .entry("items")
                            .or_insert(Value::String(format!("#{name}")));
                    }
                }
                _ => {}
            }
            for (key, value) in fields {
                if matches!(
                    key.as_str(),
                    "pools"
                        | "entries"
                        | "children"
                        | "modifier"
                        | "condition"
                        | "terms"
                        | "term"
                        | "functions"
                        | "value"
                ) {
                    *value = normalize(value.take());
                }
            }
        }
        _ => {}
    }
    value
}

// Load the parent tables even when a datapack only replaces a nested table.
const LIVE_LOOT_TABLES: &[&str] = &[
    "minecraft:brush/armadillo",
    "minecraft:equipment/trial_chamber",
    "minecraft:equipment/trial_chamber_melee",
    "minecraft:equipment/trial_chamber_ranged",
    "minecraft:gameplay/armadillo_shed",
    "minecraft:gameplay/chicken_lay",
    "minecraft:gameplay/fishing",
    "minecraft:gameplay/panda_sneeze",
    "minecraft:gameplay/sniffer_digging",
    "minecraft:gameplay/turtle_grow",
    "minecraft:shearing/mooshroom",
    "minecraft:shearing/sheep",
    "minecraft:shearing/snow_golem",
];

impl LootTables {
    pub fn with_datapacks(&self, overlay: &DataPackOverlay, registry: &RegistrySnapshot) -> Self {
        self.with_datapack_cooking(overlay, registry, None)
    }

    pub(crate) fn with_datapack_cooking(
        &self,
        overlay: &DataPackOverlay,
        registry: &RegistrySnapshot,
        furnaces: Option<Arc<crate::furnace::Furnaces>>,
    ) -> Self {
        let codecs = Codecs { overlay, registry };
        let mut data = LootRegistry::vanilla().expect("valid bundled loot predicates");
        use crate::loot_providers::{
            ContextFloatProvider, ContextIntProvider, DecodeContext, NumberProvider,
        };
        let providers = DecodeContext::new(&codecs);
        for (id, raw) in overlay.registry_entries(ContextIntProvider::REGISTRY, |id| {
            data.providers.ints.contains_key(&id.to_string())
        }) {
            match ContextIntProvider::decode(raw, &providers) {
                Ok(value) => {
                    data.providers.ints.insert(id.to_string(), value);
                }
                Err(error) => eprintln!("Ignoring integer provider {id}: {error}"),
            }
        }
        for (id, raw) in overlay.registry_entries(ContextFloatProvider::REGISTRY, |id| {
            data.providers.floats.contains_key(&id.to_string())
        }) {
            match ContextFloatProvider::decode(raw, &providers) {
                Ok(value) => {
                    data.providers.floats.insert(id.to_string(), value);
                }
                Err(error) => eprintln!("Ignoring float provider {id}: {error}"),
            }
        }
        let tables = overlay.custom_loot_tables();
        let enchantments = registry.enchantment_json().unwrap_or_default();
        data.potions = registry
            .entries("minecraft:potion")
            .unwrap_or_default()
            .to_vec();
        let predicates =
            overlay.custom_predicates(|id| data.predicates.contains_key(&id.to_string()));
        data.predicates.retain(|id, _| {
            !Identifier::parse(id).is_ok_and(|id| overlay.filters_vanilla("predicate", &id))
        });
        let modifiers = overlay.registry_entries("minecraft:item_modifier", |_| false);
        let mut tags = BTreeSet::new();
        for value in predicates
            .values()
            .chain(modifiers.values())
            .copied()
            .chain(enchantments.iter().map(|(_, value)| value))
        {
            collect_tags(value, &mut tags);
        }
        for raw in overlay.trade_entries("villager_trade").values() {
            collect_tags(raw, &mut tags);
        }
        for raw in overlay.trade_entries("trade_set").values() {
            collect_tags(raw, &mut tags);
        }
        for key in overlay.tag_keys() {
            if let Some((_, name)) = key.path().split_once('/') {
                tags.insert(format!("{}:{name}", key.namespace()));
            }
        }
        for (id, raw) in predicates {
            match Condition::from_json(&normalize(raw.clone()), &codecs) {
                Ok(value) => {
                    data.predicates.insert(id.to_string(), value);
                }
                Err(error) => {
                    data.predicates.remove(&id.to_string());
                    eprintln!("Ignoring predicate {id}: {error}");
                }
            }
        }
        for (id, raw) in modifiers {
            match LootItemFunction::from_json(&normalize(raw.clone()), &codecs) {
                Ok(value) => {
                    data.modifiers.insert(id.to_string(), value);
                }
                Err(error) => eprintln!("Ignoring item modifier {id}: {error}"),
            }
        }
        let mut pending = LIVE_LOOT_TABLES
            .iter()
            .filter_map(|&id| {
                overlay
                    .loot_table_json(id)
                    .map(|raw| (id.to_owned(), raw, true))
            })
            .collect::<Vec<_>>();
        pending.extend(
            tables
                .into_iter()
                .map(|(id, raw)| (id.to_string(), raw, false)),
        );
        let mut seen = BTreeSet::new();
        let mut suppressed = BTreeSet::new();
        let mut vanilla_rewards = BTreeSet::new();
        while let Some((id, raw, vanilla_reward)) = pending.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let raw = normalize(raw.clone());
            collect_tags(&raw, &mut tags);
            let mut references = BTreeSet::new();
            collect_table_references(&raw, &mut references, &mut BTreeSet::new());
            for dependency in references {
                if !seen.contains(&dependency)
                    && let Some(value) = overlay.loot_table_json(&dependency)
                {
                    pending.push((dependency, value, vanilla_reward));
                }
            }
            if vanilla_reward {
                vanilla_rewards.insert(id.clone());
            }
            match decode_table(&raw, &codecs) {
                Ok(table) => {
                    data.tables.insert(id, table);
                    continue;
                }
                Err(error) => eprintln!("Ignoring loot table {id}: {error}"),
            }
            suppressed.insert(id);
        }
        for table in super::treasure::ChestTable::all() {
            let key = table.key();
            if Identifier::parse(key).is_ok_and(|id| overlay.filters_vanilla("loot_table", &id)) {
                suppressed.insert(key.to_owned());
            }
        }
        let mut next = self.clone();
        next.live = None;
        for name in self.blocks.keys() {
            if let Some((namespace, path)) = name.split_once(':') {
                let id = format!("{namespace}:blocks/{path}");
                if Identifier::parse(&id).is_ok_and(|id| overlay.filters_vanilla("loot_table", &id))
                {
                    suppressed.insert(id);
                }
            }
        }

        if let Ok(synced) = registry.selected_tag_ids(|_, tag| tags.contains(tag)) {
            for ((kind, tag), members) in synced {
                data.tags.entry(kind.to_owned()).or_default().insert(
                    tag.to_owned(),
                    members
                        .into_iter()
                        .filter_map(|id| registry.name(kind, id).map(str::to_owned))
                        .collect(),
                );
            }
        }
        for table in [
            "item",
            "block",
            "entity_type",
            "enchantment",
            "loot_table",
            "predicate",
            "item_modifier",
            "potion",
        ] {
            for tag in &tags {
                let entries = data.tags.entry(format!("minecraft:{table}")).or_default();
                if !entries.contains_key(tag)
                    && let Ok(Some(elements)) = overlay.resolve_tag(table, tag)
                {
                    entries.insert(
                        tag.clone(),
                        elements.iter().map(ToString::to_string).collect(),
                    );
                }
            }
        }

        for (kind, output) in [
            ("context_int_provider", &mut data.providers.int_tags),
            ("context_float_provider", &mut data.providers.float_tags),
        ] {
            for tag in &tags {
                if let Ok(Some(elements)) = overlay.resolve_tag(kind, tag) {
                    output.insert(
                        tag.clone(),
                        elements.iter().map(ToString::to_string).collect(),
                    );
                }
            }
        }

        for (id, value) in enchantments {
            if let Ok(decoded) = LootEnchantment::from_json(&value, &codecs) {
                data.enchantment_order.push(id.to_owned());
                data.enchantments.insert(id.to_owned(), decoded);
            }
        }
        next.datapacks = Some(Arc::new(Tables {
            data,
            suppressed,
            vanilla_rewards,
            furnaces,
        }));
        next
    }

    pub(crate) fn attach_datapacks(&mut self, active: crate::play::ActivePackTable<Self>) {
        self.live = Some(active);
    }

    pub(crate) fn contains_datapack_table(&self, name: &str) -> bool {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.contains_datapack_table(name);
        }
        self.datapacks
            .as_ref()
            .is_some_and(|tables| tables.has_table(name))
    }

    pub(crate) fn selector_mob<'a>(
        mob: &'a crate::mobs::Mob,
        team: Option<&'a str>,
    ) -> impl crate::predicates::entity::EntityView + 'a {
        entity::Actor::from_mob(mob).with_team(team)
    }

    pub(crate) fn test_predicate(
        &self,
        id: &str,
        world: &dyn LootWorld,
        origin: Position,
        actor: Option<&dyn crate::predicates::entity::EntityView>,
        random: &mut impl RandomSource,
        parameters: crate::loot_tables::params::ParamSet,
    ) -> io::Result<Option<bool>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.test_predicate(id, world, origin, actor, random, parameters);
        }
        static VANILLA: std::sync::LazyLock<LootRegistry> = std::sync::LazyLock::new(|| {
            LootRegistry::vanilla().expect("valid bundled loot predicates")
        });
        let data = self
            .datapacks
            .as_ref()
            .map_or(&*VANILLA, |tables| &tables.data);
        if !data.predicates.contains_key(id) {
            return Ok(None);
        }
        let mut params = LootParams::builder(world, data).with(LootParam::Origin(origin));
        if let Some(actor) = actor {
            params = params.with(LootParam::Entity(
                crate::triggers::loot::EntityTarget::This,
                actor,
            ));
        }
        let params = params.build(parameters)?;
        let mut evaluation =
            crate::loot_providers::Evaluation::new(random, &params, &data.providers);
        Ok(Some(Condition::reference(id, &mut evaluation)))
    }

    pub(crate) fn with_criterion_runtime<T>(
        &self,
        world: &dyn LootWorld,
        player: &dyn crate::predicates::entity::EntityView,
        random: &mut impl RandomSource,
        run: impl FnOnce(&dyn crate::triggers::loot::LootRuntime) -> T,
    ) -> io::Result<T> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.with_criterion_runtime(world, player, random, run);
        }
        static VANILLA: std::sync::LazyLock<LootRegistry> = std::sync::LazyLock::new(|| {
            LootRegistry::vanilla().expect("valid bundled loot predicates")
        });
        let data = self
            .datapacks
            .as_ref()
            .map_or(&*VANILLA, |tables| &tables.data);
        let params = LootParams::builder(world, data)
            .with(LootParam::Origin(player.position()))
            .with(LootParam::Entity(
                crate::triggers::loot::EntityTarget::This,
                player,
            ))
            .build(Sets::COMMAND)?;
        let mut evaluation =
            crate::loot_providers::Evaluation::new(random, &params, &data.providers);
        Ok(run(&crate::loot_tables::predicates::Runtime::new(
            &mut evaluation,
        )))
    }

    pub(crate) fn with_merchant_params<T>(
        &self,
        registry: &RegistrySnapshot,
        mob: &crate::mobs::Mob,
        location: LiveLootLocation<'_>,
        run: impl FnOnce(&LootParams<'_>) -> io::Result<T>,
    ) -> io::Result<T> {
        let data = self
            .datapacks
            .as_ref()
            .ok_or_else(|| invalid("missing trade loot registry"))?;
        let world = Context {
            data,
            registry,
            state: None,
            location: Some(location),
        };
        let actor = entity::Actor::from_mob(mob);
        let params = LootParams::builder(&world, &data.data)
            .with(LootParam::Origin(mob.pose.pos))
            .with(LootParam::Entity(
                crate::triggers::loot::EntityTarget::This,
                &actor,
            ))
            .with(LootParam::AdditionalCostComponentAllowed)
            .build(Sets::VILLAGER_TRADE)?;
        run(&params)
    }

    pub(crate) fn item_components(registry: &RegistrySnapshot, item: &str) -> DataComponentMap {
        let mut components = DataComponentMap::builder();
        if let Some(meta) = registry
            .id("minecraft:item", item)
            .and_then(|id| registry.item_metadata(id))
        {
            components.set(
                "minecraft:max_stack_size",
                Some(Tag::Int(i32::from(meta.max_stack_size))),
            );
            if meta.max_damage > 0 {
                components.set(
                    "minecraft:max_damage",
                    Some(Tag::Int(meta.max_damage as i32)),
                );
                components.set("minecraft:damage", Some(Tag::Int(0)));
            }
        }
        if let Some(value) = crate::item_behaviors_inventory::Items::by_name(item)
            .and_then(|item| item.component("enchantable"))
            .and_then(|json| serde_json::from_str::<Value>(json).ok())
            .and_then(|value| value["value"].as_i64())
            .and_then(|value| i32::try_from(value).ok())
        {
            components.set("minecraft:enchantable", Some(Tag::Int(value)));
        }
        components.build().unwrap_or_default()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Loot context parameters are independent"
    )]
    pub(crate) fn roll_command_datapack(
        &self,
        table: &str,
        world: &dyn LootWorld,
        registry: &RegistrySnapshot,
        random: &mut impl RandomSource,
        origin: Position,
        actor: Option<&dyn crate::predicates::entity::EntityView>,
        tool: Option<ItemView<'_>>,
    ) -> Option<io::Result<Vec<Item>>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active
                .roll_command_datapack(table, world, registry, random, origin, actor, tool);
        }
        let tables = self.datapacks.as_ref()?.as_ref();
        if !tables.has_table(table) {
            return None;
        }
        if !tables.data.tables.contains_key(table) {
            return Some(Ok(Vec::new()));
        }
        Some(
            command_params(world, &tables.data, origin, actor, tool)
                .and_then(|params| generate_items(table, &params, registry, random)),
        )
    }

    pub(crate) fn parse_inline_definition(value: Value) -> io::Result<Value> {
        let value = normalize(value);
        // Command parsing has the value. The executing world supplies the
        // data pack holders, which are checked before the table is rolled.
        decode_table(&value, &crate::components::NbtValues)?;
        Ok(value)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Command loot context and registries"
    )]
    pub(crate) fn roll_inline_command(
        &self,
        raw: &Value,
        overlay: &DataPackOverlay,
        world: &dyn LootWorld,
        registry: &RegistrySnapshot,
        origin: Position,
        actor: Option<&dyn crate::predicates::entity::EntityView>,
        tool: Option<ItemView<'_>>,
        draw: &impl crate::trading::TradeRandom,
    ) -> io::Result<Vec<Item>> {
        let active = self.live.as_ref().and_then(|table| table.get());
        let tables = active.as_deref().unwrap_or(self);
        let mut data = match &tables.datapacks {
            Some(tables) => tables.data.clone(),
            None => {
                self.with_datapacks(overlay, registry)
                    .datapacks
                    .and_then(|tables| Arc::try_unwrap(tables).ok())
                    .ok_or_else(|| invalid("Missing loot registry"))?
                    .data
            }
        };
        let codecs = Codecs { overlay, registry };
        let table = decode_table(raw, &codecs)?;

        // The native handlers cover some vanilla tables without loading
        // their codecs. Resolve dependencies of a command table on demand.
        let mut pending = vec![raw.clone()];
        let mut seen = BTreeSet::new();
        while let Some(value) = pending.pop() {
            let mut tags = BTreeSet::new();
            collect_tags(&value, &mut tags);
            for tag in tags {
                for kind in [
                    "item",
                    "block",
                    "entity_type",
                    "enchantment",
                    "loot_table",
                    "predicate",
                    "item_modifier",
                    "potion",
                ] {
                    let registry_id = format!("minecraft:{kind}");
                    let entries = data.tags.entry(registry_id.clone()).or_default();
                    if entries.contains_key(&tag) {
                        continue;
                    }
                    let elements = if let Some(ids) = registry.tag_ids(&registry_id, &tag)? {
                        Some(
                            ids.into_iter()
                                .filter_map(|id| registry.name(&registry_id, id))
                                .map(str::to_owned)
                                .collect(),
                        )
                    } else {
                        overlay
                            .resolve_tag(kind, &tag)?
                            .map(|items| items.into_iter().map(|id| id.to_string()).collect())
                    };
                    if let Some(elements) = elements {
                        entries.insert(tag.clone(), elements);
                    }
                }
            }
            let mut references = BTreeSet::new();
            let mut table_tags = BTreeSet::new();
            collect_table_references(&value, &mut references, &mut table_tags);
            references.extend(table_tags.into_iter().flat_map(|tag| {
                data.tag("minecraft:loot_table", &tag)
                    .unwrap_or_default()
                    .iter()
                    .cloned()
            }));
            for id in references {
                if !seen.insert(id.clone()) {
                    continue;
                }
                if let Some(table) = data.tables.get(&id) {
                    pending.push(table.to_json().clone());
                } else if let Some(raw) = overlay.loot_table_json(&id) {
                    let raw = normalize(raw.clone());
                    data.tables.insert(id, decode_table(&raw, &codecs)?);
                    pending.push(raw);
                }
            }
        }

        let params = command_params(world, &data, origin, actor, tool)?;
        draw.draw(table.random_sequence(), |random| {
            let mut attempt = random.clone();
            let items = loot_items(
                table.generate_bounded(&params, &mut attempt, 512)?,
                registry,
            )?;
            *random = attempt;
            Ok(items)
        })
    }

    pub(crate) fn spawner_equipment(
        &self,
        table: &str,
        registry: &RegistrySnapshot,
        mob: &crate::mobs::Mob,
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<Item>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.spawner_equipment(table, registry, mob, random);
        }
        let Some(tables) = self.datapacks.as_deref() else {
            return Ok(Vec::new());
        };
        if !tables.data.tables.contains_key(table) {
            return Ok(Vec::new());
        }
        let world = Context {
            data: tables,
            registry,
            state: None,
            location: None,
        };
        let actor = entity::Actor::from_mob(mob);
        let params = LootParams::builder(&world, &tables.data)
            .with(LootParam::Origin(mob.pose.pos))
            .with(LootParam::Entity(
                crate::triggers::loot::EntityTarget::This,
                &actor,
            ))
            .build(Sets::EQUIPMENT)?;
        generate_items(table, &params, registry, random)
    }

    pub(crate) fn roll_vehicle_datapack(
        &self,
        table: &str,
        registry: &RegistrySnapshot,
        random: &mut impl RandomSource,
        origin: Position,
        location: LiveLootLocation<'_>,
        player: Option<&crate::mobs::LootPlayer>,
    ) -> Option<io::Result<Vec<Item>>> {
        let active = self.live.as_ref().and_then(|live| live.get());
        let tables = active.as_deref().unwrap_or(self).datapacks.as_ref()?;
        if !tables.has_table(table) {
            return None;
        }
        Some((|| {
            if !tables.data.tables.contains_key(table) {
                return Ok(Vec::new());
            }
            let world = Context { data: tables, registry, state: None, location: Some(location) };
            let actor = player.map(entity::Actor::from_player);
            let mut builder = LootParams::builder(&world, &tables.data)
                .with(LootParam::Origin(origin))
                .with_luck(player.map_or(0., |player| player.luck));
            if let Some(actor) = &actor {
                builder = builder.with(LootParam::Entity(crate::triggers::loot::EntityTarget::This, actor));
            }
            let params = builder.build(Sets::CHEST)?;
            generate_items(table, &params, registry, random)
        })())
    }

    pub fn roll_datapack(
        &self,
        table: &str,
        registry: &RegistrySnapshot,
        random: &mut impl RandomSource,
    ) -> Option<io::Result<Vec<Item>>> {
        if let Some(active) = self.live.as_ref().and_then(|table| table.get()) {
            return active.roll_datapack(table, registry, random);
        }
        let tables = self.datapacks.as_ref()?;
        tables
            .has_table(table)
            .then(|| tables.roll(table, registry, random, None, None, None, None))
    }
}

fn command_params<'a>(
    world: &'a dyn LootWorld,
    data: &'a LootRegistry,
    origin: Position,
    actor: Option<&'a dyn crate::predicates::entity::EntityView>,
    tool: Option<ItemView<'a>>,
) -> io::Result<LootParams<'a>> {
    let mut params = LootParams::builder(world, data).with(LootParam::Origin(origin));
    if let Some(actor) = actor {
        params = params.with(LootParam::Entity(
            crate::triggers::loot::EntityTarget::This,
            actor,
        ));
    }
    if let Some(tool) = tool {
        params.with(LootParam::Tool(tool)).build(Sets::FISHING)
    } else {
        params.build(Sets::CHEST)
    }
}

fn decode_table(raw: &Value, codecs: &impl ComponentValueCodec) -> io::Result<LootTable> {
    if !supported_rolls(raw) {
        return Err(invalid("Loot table roll count exceeds limit"));
    }
    LootTable::from_json(raw, codecs)
}

fn supported_rolls(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().all(|(key, v)| {
            (!matches!(key.as_str(), "rolls" | "n") || bounded_provider(v)) && supported_rolls(v)
        }),
        Value::Array(values) => values.iter().all(supported_rolls),
        _ => true,
    }
}

fn bounded_provider(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_f64().is_some_and(|n| n <= 1024.0),
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| matches!(key.as_str(), "value" | "min" | "max" | "n"))
            .all(|(_, value)| bounded_provider(value)),
        _ => true,
    }
}

fn collect_tags(value: &Value, tags: &mut BTreeSet<String>) {
    match value {
        Value::String(value) => {
            if let Some(tag) = value.strip_prefix('#')
                && let Ok(id) = Identifier::parse(tag)
            {
                tags.insert(id.to_string());
            }
        }
        Value::Array(values) => values.iter().for_each(|v| collect_tags(v, tags)),
        Value::Object(fields) => fields.values().for_each(|v| collect_tags(v, tags)),
        _ => {}
    }
}

fn collect_table_references(
    value: &Value,
    targets: &mut BTreeSet<String>,
    tags: &mut BTreeSet<String>,
) {
    match value {
        Value::Array(values) => values
            .iter()
            .for_each(|v| collect_table_references(v, targets, tags)),
        Value::Object(fields) => {
            if value["type"] == "minecraft:loot_table" || value["type"] == "loot_table" {
                let nested = &value["value"];
                for id in nested
                    .as_array()
                    .map_or_else(|| std::slice::from_ref(nested), Vec::as_slice)
                {
                    if let Some(name) = id.as_str() {
                        if let Some(tag) = name.strip_prefix('#') {
                            if let Ok(tag) = Identifier::parse(tag) {
                                tags.insert(tag.to_string());
                            }
                        } else if let Ok(id) = Identifier::parse(name) {
                            targets.insert(id.to_string());
                        }
                    }
                }
            }
            fields
                .values()
                .for_each(|v| collect_table_references(v, targets, tags));
        }
        _ => {}
    }
}

pub(crate) struct LiveLootLocation<'a> {
    pub dimension: &'static str,
    pub chunk: Option<&'a crate::chunk::ChunkData>,
    pub biome: &'a str,
}

struct Context<'a> {
    data: &'a Tables,
    registry: &'a RegistrySnapshot,
    state: Option<&'a State>,
    location: Option<LiveLootLocation<'a>>,
}

impl Tables {
    pub(super) fn has_table(&self, table: &str) -> bool {
        !self.vanilla_rewards.contains(table)
            && (self.data.tables.contains_key(table) || self.suppressed.contains(table))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Loot context fields are independent"
    )]
    pub(super) fn roll(
        &self,
        table: &str,
        registry: &RegistrySnapshot,
        random: &mut impl RandomSource,
        state: Option<&State>,
        tool: Option<&Item>,
        survival: Option<f32>,
        origin: Option<Position>,
    ) -> io::Result<Vec<Item>> {
        if !self.data.tables.contains_key(table) {
            return Ok(Vec::new());
        }
        let world = Context {
            data: self,
            registry,
            state,
            location: None,
        };
        let prototype = tool.map_or_else(DataComponentMap::default, |item| {
            world.item_components(&item.id)
        });
        let mut params = LootParams::builder(&world, &self.data);
        if let Some(origin) = origin {
            params = params.with(LootParam::Origin(origin));
        }
        if let Some(state) = state {
            params = params.with(LootParam::BlockState(state));
        }
        let components = tool.map(|item| SavedComponents::new(item.components(), &prototype));
        if let Some((tool, components)) = tool.zip(components.as_ref()) {
            params = params.with(LootParam::Tool(ItemView {
                id: &tool.id,
                count: i32::from(tool.count),
                components,
            }));
        }
        if let Some(survival) = survival {
            params = params.with(LootParam::ExplosionRadius(1.0 / survival));
        }
        // The adapter can supply different subsets of the table's parameters.
        const CONTEXT: crate::loot_tables::params::ParamSet =
            crate::loot_tables::params::ParamSet {
                id: "minecraft:generic",
                required: &[],
                optional: &[
                    crate::loot_tables::LootContextParams::Origin,
                    crate::loot_tables::LootContextParams::BlockState,
                    crate::loot_tables::LootContextParams::Tool,
                    crate::loot_tables::LootContextParams::ExplosionRadius,
                ],
            };
        let params = params.build(
            if state.is_none() && tool.is_none() && survival.is_none() && origin.is_none() {
                Sets::EMPTY
            } else {
                CONTEXT
            },
        )?;
        generate_items(table, &params, registry, random)
    }
}

impl LootWorld for Context<'_> {
    fn entity_context(&self, origin: Option<Position>) -> EntityContext<'_> {
        EntityContext {
            world: self,
            components: self,
            origin,
        }
    }

    fn item_enabled(&self, id: &str) -> bool {
        id != "minecraft:air"
            && self
                .registry
                .id("minecraft:item", id)
                .and_then(|id| self.registry.item_metadata(id))
                .is_some_and(|item| item.enabled)
    }

    fn item_components(&self, item: &str) -> DataComponentMap {
        LootTables::item_components(self.registry, item)
    }

    fn smelt(&self, item: &LootStack) -> Option<LootStack> {
        let base = Item::new(&item.id, 1).ok()?;
        let recipe = self
            .data
            .furnaces
            .as_ref()?
            .recipe(crate::furnace::FurnaceKind::Furnace, &base)?;
        Some(LootStack::new(
            recipe.output.id,
            i32::from(recipe.output.count),
        ))
    }
}

impl PredicateContext for Context<'_> {
    fn in_tag(&self, registry: &str, tag: &str, value: &str) -> bool {
        if registry == "minecraft:damage_type" {
            return crate::armor::tags::DamageTags::new(self.registry, value).has(tag);
        }
        self.data.data.tag(registry, tag).map_or_else(
            || {
                self.registry.id(registry, value).is_some_and(|id| {
                    self.registry
                        .tag_ids(registry, tag)
                        .ok()
                        .flatten()
                        .is_some_and(|ids| ids.contains(&id))
                })
            },
            |ids| ids.iter().any(|id| id == value),
        )
    }
}

impl WorldView for Context<'_> {
    fn advancement_dimension(&self) -> &str {
        self.location
            .as_ref()
            .map_or("", |location| location.dimension)
    }
    fn is_loaded(&self, [x, _, z]: BlockPos) -> bool {
        self.location
            .as_ref()
            .and_then(|location| location.chunk)
            .is_some_and(|chunk| chunk.pos().x == x >> 4 && chunk.pos().z == z >> 4)
    }
    fn block_state(&self, pos @ [x, y, z]: BlockPos) -> &State {
        let state = self
            .location
            .as_ref()
            .and_then(|location| location.chunk)
            .filter(|_| self.is_loaded(pos))
            .and_then(|chunk| {
                self.registry
                    .block_state(self.registry.block_id(chunk.block(x, y, z)?)?)
            });
        self.state
            .or(state)
            .unwrap_or_else(|| self.registry.block_state(0).expect("registry contains air"))
    }
    fn fluid_state(&self, _: BlockPos) -> &State {
        self.registry
            .fluid_state(0)
            .unwrap_or_else(|| self.block_state([0; 3]))
    }
    fn block_entity(&self, _: BlockPos) -> Option<&dyn BlockEntityView> {
        None
    }
    fn biome(&self, _: BlockPos) -> &str {
        self.location.as_ref().map_or("", |location| location.biome)
    }
    fn has_structure_piece(&self, _: BlockPos, _: &HolderSet) -> bool {
        false
    }
    fn is_smokey(&self, _: BlockPos) -> bool {
        false
    }
    fn raw_brightness(&self, _: BlockPos) -> i32 {
        0
    }
    fn can_see_sky(&self, _: BlockPos) -> bool {
        false
    }
    fn property_domain(&self, _: StateKind, _: &State, _: &str) -> Option<PropertyDomain<'_>> {
        None
    }
}
