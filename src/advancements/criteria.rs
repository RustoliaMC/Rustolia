use super::{Advancements, Event, Target, Transition, TypedCriterion};
use crate::{
    components::{ComponentValueCodec, NbtValues, predicates::HolderSet},
    datapack::DataPackOverlay,
    predicates::Ints,
    registry::RegistrySnapshot,
};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::HashMap, io};

pub(super) type VanillaCriteria = HashMap<String, Value>;

fn vanilla_criteria() -> VanillaCriteria {
    use crate::data_worldgen_loot::{Pack, Registry, definitions};

    definitions(Pack::Vanilla, Registry::Advancement)
        .map(|entry| {
            let mut entry = entry.expect("valid bundled vanilla advancement");
            (entry.key.id.to_string(), entry.value["criteria"].take())
        })
        .collect()
}

pub(super) struct PackCodecs<'a> {
    pub(super) overlay: &'a DataPackOverlay,
    pub(super) registry: &'a RegistrySnapshot,
}

impl ComponentValueCodec for PackCodecs<'_> {
    fn validate_holder(&self, registry: &str, id: &str, tag: bool) -> io::Result<()> {
        let in_pack = if tag {
            self.overlay.resolve_tag(registry, id)?.is_some()
        } else {
            self.overlay.resource_json(registry, id).is_some()
        };
        if in_pack {
            return Ok(());
        }
        // Some data-driven registries are absent from the protocol snapshot.
        if self.registry.entries(registry).is_none() {
            return Ok(());
        }
        self.registry.validate_holder(registry, id, tag)
    }
}

impl Advancements {
    pub(super) fn restore_snapshot_criterion(
        &mut self,
        target: Target,
        id: &str,
        name: &str,
        vanilla: &mut Option<VanillaCriteria>,
    ) -> io::Result<()> {
        let decoded = if (id, name) == ("minecraft:recipes/root", "impossible") {
            TypedCriterion::from_json(&json!({"trigger": "minecraft:impossible"}), &NbtValues)
        } else {
            let raw = vanilla
                .get_or_insert_with(vanilla_criteria)
                .get(id)
                .and_then(|criteria| criteria.get(name))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("missing vanilla criterion {id}/{name}"),
                    )
                })?;
            TypedCriterion::from_json(raw, &NbtValues)
        }
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("vanilla criterion {id}/{name}: {error}"),
            )
        })?;

        // These existing producers already check the pinned vanilla predicates
        // or supply the key needed to check them. Keep the full typed criterion
        // available for gameplay producers that supply a TriggerEvent.
        let event = match (id, name, &decoded) {
            (
                "minecraft:adventure/totem_of_undying",
                "used_totem",
                TypedCriterion::UsedTotem(_),
            ) => Some((Event::Totem, "minecraft:totem_of_undying")),
            (
                "minecraft:adventure/summon_iron_golem",
                "summoned_golem",
                TypedCriterion::SummonedEntity(_),
            ) => Some((Event::Summon, "minecraft:iron_golem")),
            ("minecraft:nether/summon_wither", "summoned", TypedCriterion::SummonedEntity(_)) => {
                Some((Event::Summon, "minecraft:wither"))
            }
            (
                "minecraft:end/respawn_dragon",
                "summoned_dragon",
                TypedCriterion::SummonedEntity(_),
            ) => Some((Event::Summon, "minecraft:ender_dragon")),
            (
                "minecraft:adventure/spyglass_at_parrot",
                "spyglass_at_parrot",
                TypedCriterion::UsingItem(_),
            ) => Some((Event::Spyglass, "minecraft:parrot")),
            (
                "minecraft:adventure/spyglass_at_ghast",
                "spyglass_at_ghast",
                TypedCriterion::UsingItem(_),
            ) => Some((Event::Spyglass, "minecraft:ghast")),
            (
                "minecraft:adventure/spyglass_at_dragon",
                "spyglass_at_dragon",
                TypedCriterion::UsingItem(_),
            ) => Some((Event::Spyglass, "minecraft:ender_dragon")),
            (
                "minecraft:husbandry/allay_deliver_item_to_player",
                "allay_deliver_item_to_player",
                TypedCriterion::ThrownItemPickedUpByPlayer(_),
            ) => Some((Event::AllayDelivery, "")),
            (
                "minecraft:husbandry/allay_deliver_cake_to_note_block",
                "allay_deliver_cake_to_note_block",
                TypedCriterion::AllayDropItemOnBlock(_),
            ) => Some((Event::AllayCake, "")),
            (
                "minecraft:husbandry/bred_all_animals",
                "minecraft:frog" | "minecraft:turtle" | "minecraft:sniffer",
                TypedCriterion::BredAnimals(_),
            ) => Some((Event::Breed, name)),
            _ => None,
        };
        if let Some((event, key)) = event {
            self.index_event(target, event, key.to_owned());
        }
        self.register_criterion(target, decoded);
        Ok(())
    }

    pub(super) fn add_datapack_triggers(
        names: &[String],
        raw: &Value,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Vec<TypedCriterion>> {
        names
            .iter()
            .map(|name| {
                let raw = normalize_pack_criterion(&raw["criteria"][name]);
                TypedCriterion::from_json(&raw, codecs).map_err(|error| {
                    io::Error::new(error.kind(), format!("criterion {name}: {error}"))
                })
            })
            .collect()
    }

    // The older gameplay entry points supply only IDs or counts. Index
    // criteria here only when that information is sufficient to match them.
    pub(super) fn index_datapack_criterion(
        &mut self,
        target: Target,
        criterion: &TypedCriterion,
        overlay: &DataPackOverlay,
        registry: &RegistrySnapshot,
    ) {
        use crate::triggers::CriterionTrigger;
        use TypedCriterion::*;

        let names = |registry_name: &str, set: &HolderSet| match set {
            HolderSet::Direct(ids) => ids.clone(),
            HolderSet::Tag(tag) => overlay
                .resolve_tag(registry_name, tag)
                .ok()
                .flatten()
                .map(|entries| entries.iter().map(ToString::to_string).collect())
                .or_else(|| {
                    let ids = registry.tag_ids(registry_name, tag).ok().flatten()?;
                    let entries = registry.entries(registry_name)?;
                    ids.into_iter()
                        .map(|id| entries.get(id as usize).cloned())
                        .collect()
                })
                .unwrap_or_default(),
        };
        match criterion {
            Tick(test) if test.player().is_none() => self.tick.push(target),
            SleptInBed(test) if test.player().is_none() => {
                self.index_event(target, Event::Sleep, String::new());
            }
            RecipeUnlocked(test) if test.player().is_none() => {
                for id in names("minecraft:recipe", &test.recipes) {
                    self.recipes.entry(id).or_default().push(target);
                }
            }
            RecipeCrafted(test) | CrafterRecipeCrafted(test)
                if test.player().is_none() && test.ingredients.is_empty() =>
            {
                let event = if matches!(criterion, RecipeCrafted(_)) {
                    Event::Craft
                } else {
                    Event::Crafter
                };
                for id in names("minecraft:recipe", &test.recipes) {
                    self.index_event(target, event, id);
                }
            }
            PlayerGeneratesContainerLoot(test) if test.player().is_none() => {
                for id in names("minecraft:loot_table", &test.loot_tables) {
                    self.index_event(target, Event::Loot, id);
                }
            }
            ChangedDimension(test) if test.player().is_none() => {
                self.dimensions.push((
                    target,
                    Transition {
                        from: test.from.clone(),
                        to: test.to.clone(),
                    },
                ));
            }
            InventoryChanged(test)
                if test.player().is_none()
                    && test.slots.full == Ints::default()
                    && test.slots.empty == Ints::default()
                    && test.slots.occupied.max.is_none() =>
            {
                let items = test
                    .items
                    .iter()
                    .map(|item| Some(names("minecraft:item", item_ids(item)?)))
                    .collect::<Option<Vec<_>>>();
                if let Some(items) = items {
                    let occupied = test.slots.occupied.min.unwrap_or_default().max(0) as usize;
                    if let [ids] = items.as_slice() {
                        for id in ids {
                            self.items
                                .entry(id.clone())
                                .or_default()
                                .push((target, occupied));
                        }
                    } else {
                        self.inventory.push((target, occupied, items));
                    }
                }
            }
            UsedTotem(test) if test.player().is_none() => {
                self.index_item_event(target, Event::Totem, test.item.as_ref(), &names);
            }
            ConsumeItem(test) if test.player().is_none() => {
                self.index_item_event(target, Event::Consume, test.item.as_ref(), &names);
            }
            FilledBucket(test) if test.player().is_none() => {
                self.index_item_event(target, Event::FilledBucket, test.item.as_ref(), &names);
            }
            // The criterion is still registered for its full typed payload.
            _ => {}
        }
    }

    fn index_item_event(
        &mut self,
        target: Target,
        event: Event,
        item: Option<&crate::predicates::ItemPredicate>,
        names: &impl Fn(&str, &HolderSet) -> Vec<String>,
    ) {
        if let Some(item) = item {
            if let Some(ids) = item_ids(item) {
                for id in names("minecraft:item", ids) {
                    self.index_event(target, event, id);
                }
            }
        } else {
            self.index_event(target, event, String::new());
        }
    }

    fn index_event(&mut self, target: Target, event: Event, key: String) {
        self.events
            .entry(event)
            .or_default()
            .entry(key)
            .or_default()
            .push(target);
    }
}

// Preserve datapacks written against the old field names.
fn normalize_pack_criterion(raw: &Value) -> Cow<'_, Value> {
    let Some(trigger) = raw["trigger"].as_str() else {
        return Cow::Borrowed(raw);
    };
    let (alias, canonical) = match trigger.strip_prefix("minecraft:").unwrap_or(trigger) {
        "sleep_in_bed" => {
            let mut raw = raw.clone();
            raw["trigger"] = json!("minecraft:slept_in_bed");
            return Cow::Owned(raw);
        }
        "recipe_unlocked" => ("recipe", "recipes"),
        "recipe_crafted" | "crafter_recipe_crafted" => ("recipe_id", "recipes"),
        "player_generates_container_loot" => ("loot_table", "loot_tables"),
        _ => return Cow::Borrowed(raw),
    };
    let conditions = &raw["conditions"];
    if let Some(value) = conditions
        .get(alias)
        .filter(|_| conditions.get(canonical).is_none())
    {
        let mut raw = raw.clone();
        raw["conditions"][canonical] = value.clone();
        return Cow::Owned(raw);
    }
    Cow::Borrowed(raw)
}

fn item_ids(item: &crate::predicates::ItemPredicate) -> Option<&HolderSet> {
    if item.count == Ints::default()
        && item.components.exact.is_empty()
        && item.components.partial.is_empty()
    {
        return item.items.as_ref();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::TriggerId;
    use std::collections::HashSet;

    #[test]
    fn datapack_criteria_cover_canvas_trigger_registry() {
        // CriteriaTriggers.java in the pinned Canvas server.
        let ids = [
            "impossible",
            "player_killed_entity",
            "entity_killed_player",
            "enter_block",
            "inventory_changed",
            "recipe_unlocked",
            "player_hurt_entity",
            "entity_hurt_player",
            "enchanted_item",
            "filled_bucket",
            "brewed_potion",
            "construct_beacon",
            "used_ender_eye",
            "summoned_entity",
            "bred_animals",
            "location",
            "slept_in_bed",
            "cured_zombie_villager",
            "villager_trade",
            "item_durability_changed",
            "levitation",
            "changed_dimension",
            "tick",
            "tame_animal",
            "placed_block",
            "consume_item",
            "effects_changed",
            "used_totem",
            "nether_travel",
            "fishing_rod_hooked",
            "channeled_lightning",
            "shot_crossbow",
            "spear_mobs",
            "killed_by_arrow",
            "hero_of_the_village",
            "voluntary_exile",
            "slide_down_block",
            "bee_nest_destroyed",
            "target_hit",
            "item_used_on_block",
            "default_block_use",
            "any_block_use",
            "player_generates_container_loot",
            "thrown_item_picked_up_by_entity",
            "thrown_item_picked_up_by_player",
            "player_interacted_with_entity",
            "player_sheared_equipment",
            "started_riding",
            "lightning_strike",
            "using_item",
            "fall_from_height",
            "ride_entity_in_lava",
            "kill_mob_near_sculk_catalyst",
            "allay_drop_item_on_block",
            "avoid_vibration",
            "recipe_crafted",
            "crafter_recipe_crafted",
            "fall_after_explosion",
        ];
        assert_eq!(ids.len(), 58);
        assert_eq!(TriggerId::ALL.len(), ids.len());
        for id in ids {
            let trigger = format!("minecraft:{id}");
            let conditions = match id {
                "recipe_unlocked" | "recipe_crafted" | "crafter_recipe_crafted" => {
                    json!({"recipes": "minecraft:crafting_table"})
                }
                "player_generates_container_loot" => {
                    json!({"loot_tables": "minecraft:chests/simple_dungeon"})
                }
                _ => json!({}),
            };
            let raw = json!({"criteria": {"test": {"trigger": trigger, "conditions": conditions}}});
            let decoded = Advancements::add_datapack_triggers(&["test".into()], &raw, &NbtValues)
                .unwrap_or_else(|error| panic!("{trigger}: {error}"));
            assert_eq!(decoded[0].id().as_str(), trigger);
        }

        let mut decoded_count = 0;
        for (id, criteria) in vanilla_criteria() {
            let names: Vec<_> = criteria.as_object().unwrap().keys().cloned().collect();
            let raw = json!({"criteria": criteria});
            let decoded = Advancements::add_datapack_triggers(&names, &raw, &NbtValues)
                .unwrap_or_else(|error| panic!("{id}: {error}"));
            decoded_count += decoded.len();
            for (name, criterion) in names.iter().zip(decoded) {
                assert_eq!(criterion.id().as_str(), raw["criteria"][name]["trigger"]);
            }
        }
        assert_eq!(decoded_count, 407);

        for raw in [
            json!({"trigger": "example:unknown"}),
            json!({"trigger": "minecraft:recipe_crafted"}),
            json!({"trigger": "minecraft:used_totem", "conditions": {"item": "broken"}}),
        ] {
            let definition = json!({"criteria": {"test": raw}});
            assert!(
                Advancements::add_datapack_triggers(&["test".into()], &definition, &NbtValues)
                    .is_err(),
                "{raw}"
            );
        }
    }

    #[test]
    fn snapshot_registers_every_missing_criterion() -> io::Result<()> {
        let mut tree = Advancements::default();
        let mut vanilla = None;
        let mut expected = HashSet::new();
        let mut affected = HashSet::new();
        // Format 8, protocol 777. Contains every absent/null trigger in the
        // captured snapshot, including the intentionally impossible recipes root.
        for (index, line) in include_str!("snapshot_missing_criteria.tsv")
            .lines()
            .enumerate()
        {
            let (id, remainder) = line.split_once('\t').unwrap();
            let (name, trigger) = remainder.split_once('\t').unwrap();
            let target = (index, 0);
            tree.restore_snapshot_criterion(target, id, name, &mut vanilla)?;
            assert!(expected.insert((target, trigger.parse::<TriggerId>()?)));
            affected.insert(id);
        }
        assert_eq!(expected.len(), 62);
        assert_eq!(affected.len(), 53);
        assert_eq!(
            tree.typed
                .iter()
                .flat_map(|(&id, criteria)| {
                    criteria.iter().map(move |&(target, ref criterion)| {
                        assert_eq!(criterion.id(), id);
                        (target, id)
                    })
                })
                .collect::<HashSet<_>>(),
            expected,
        );
        assert!(
            tree.restore_snapshot_criterion((62, 0), "minecraft:unknown", "missing", &mut vanilla)
                .is_err()
        );

        // An optional replay verifies the actual snapshot loader and the
        // captured list when the generated runtime assets are available.
        if let Some(dir) = std::env::var_os("RUSTOLIA_ADVANCEMENT_SNAPSHOT_DIR") {
            let dir = std::path::PathBuf::from(dir);
            let registry = RegistrySnapshot::load(dir.join("vanilla.bin"))?;
            let path = dir.join("advancements.json");
            let tree = Advancements::load(&path, &registry)?;
            let file: super::super::File = serde_json::from_slice(&std::fs::read(path)?)?;
            let restored = tree
                .typed
                .values()
                .flatten()
                .map(|&(target, _)| target)
                .collect::<HashSet<_>>();
            let missing = file
                .definitions
                .iter()
                .enumerate()
                .flat_map(|(node, row)| {
                    row.criteria
                        .iter()
                        .enumerate()
                        .filter_map(move |(criterion, row)| {
                            row.trigger.is_none().then_some((node, criterion))
                        })
                })
                .collect::<HashSet<_>>();
            assert_eq!(missing.len(), 62);
            assert_eq!(restored, missing);

            // Load the bundled definitions as a datapack over the snapshot.
            // This exercises registry-backed holder decoding and ID remapping.
            use crate::data_worldgen_loot::{Pack, Registry, definitions};
            let world = tempfile::tempdir()?;
            let pack = world.path().join("datapacks/advancements");
            std::fs::create_dir_all(&pack)?;
            std::fs::write(
                pack.join("pack.mcmeta"),
                r#"{"pack":{"description":"Advancement regression","min_format":[121,0],"max_format":[121,1]}}"#,
            )?;
            for entry in definitions(Pack::Vanilla, Registry::Advancement) {
                let entry = entry.unwrap();
                let id = entry.key.id.to_string();
                let path = id.strip_prefix("minecraft:").unwrap();
                let path = pack.join(format!("data/minecraft/advancement/{path}.json"));
                std::fs::create_dir_all(path.parent().unwrap())?;
                std::fs::write(path, serde_json::to_vec(&entry.value)?)?;
            }
            let packs = DataPackOverlay::discover(world.path(), &[], &[])?;
            assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
            let overlaid = tree.with_datapacks(&packs.overlay, &registry);
            assert_eq!(overlaid.nodes.len(), tree.nodes.len());
            assert_eq!(overlaid.typed.values().map(Vec::len).sum::<usize>(), 408);
        }
        Ok(())
    }
}
