//! Bind the final damage source and the current credit holder independently.
//! Projectile entities need not still exist when the table is evaluated.
use super::*;
use crate::components::DataComponentGetter;
use crate::mobs::{DamageActor, Kind, LootCredit, LootPlayer, Mob};
use crate::nbt::Compound;
use crate::predicates::{
    damage::DamageSourceView,
    entity::{EntityFlags, EntityView, EquipmentSlot, LivingEntityView},
    values::MobEffectInstance,
};
use crate::random::XoroshiroRandomSource;
use crate::triggers::loot::EntityTarget;
use std::sync::LazyLock;

pub(crate) struct Actor<'a> {
    identity: DamageActor,
    mob: Option<&'a Mob>,
    team: Option<&'a str>,
    equipment: [Option<Item>; 7],
    components: DataComponentMap,
    open_water: Option<bool>,
}

impl<'a> Actor<'a> {
    pub(super) fn with_team(mut self, team: Option<&'a str>) -> Self {
        self.team = team;
        self
    }

    pub(crate) fn new(identity: DamageActor) -> Self {
        Self {
            identity,
            mob: None,
            team: None,
            equipment: Default::default(),
            components: Default::default(),
            open_water: None,
        }
    }

    pub(crate) fn from_mob(mob: &'_ Mob) -> Actor<'_> {
        let mut actor = Actor::new(DamageActor {
            id: mob.id,
            kind: mob.kind.id(),
            pos: mob.pose.pos,
        });
        actor.mob = Some(mob);
        actor.equipment = std::array::from_fn(|i| {
            if i == 6 {
                mob.wolf.armor.clone().or_else(|| mob.horse.armor.clone())
            } else {
                mob.equipped_item(i)
            }
        });
        let variant = match mob.kind {
            Kind::Villager => Some(("minecraft:villager/variant", mob.villager.biome)),
            Kind::Chicken => Some(("minecraft:chicken/variant", mob.chicken_variant.id())),
            Kind::Mooshroom => Some((
                "minecraft:mooshroom/variant",
                mob.mooshroom_variant.serialized_name(),
            )),
            Kind::Sheep => Some((
                "minecraft:sheep/color",
                crate::mobs::wool_item(mob.wool_color)
                    .trim_start_matches("minecraft:")
                    .trim_end_matches("_wool"),
            )),
            _ => None,
        };
        if let Some((key, variant)) = variant {
            let mut components = DataComponentMap::builder();
            components.set(key, Some(Tag::String(variant.into())));
            actor.components = components.build().expect("valid mob variant component");
        }
        actor
    }

    pub(crate) fn from_player(player: &LootPlayer) -> Self {
        let mut actor = Self::new(DamageActor {
            id: player.id,
            kind: "minecraft:player",
            pos: player.pos,
        });
        actor.equipment[..6].clone_from_slice(&player.equipment);
        actor
    }
}

impl EntityView for Actor<'_> {
    fn entity_type(&self) -> &str {
        self.identity.kind
    }
    fn position(&self) -> Position {
        self.identity.pos
    }
    fn components(&self) -> &dyn DataComponentGetter {
        &self.components
    }
    fn flags(&self) -> EntityFlags {
        self.mob.map_or_else(Default::default, |mob| EntityFlags {
            on_ground: mob.pose.grounded,
            on_fire: mob.fire_ticks > 0,
            in_water: mob.fish.in_water,
            ..Default::default()
        })
    }
    fn known_movement(&self) -> Position {
        self.mob.map_or([0.; 3], |m| m.pose.motion)
    }
    fn fall_distance(&self) -> f64 {
        self.mob.map_or(0., |m| m.fall_distance)
    }
    fn tick_count(&self) -> i32 {
        self.mob.map_or(0, |m| m.ticks)
    }
    fn stepping_on(&self) -> BlockPos {
        let [x, y, z] = self.position();
        [x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32]
    }
    fn movement_affected_by(&self) -> BlockPos {
        let [x, y, z] = self.position();
        [x.floor() as i32, (y - 0.5).floor() as i32, z.floor() as i32]
    }
    fn save_without_id(&self) -> Compound {
        let mut data = self.mob.map_or_else(Compound::new, Mob::save);
        data.remove("id");
        data
    }
    fn living(&self) -> Option<&dyn LivingEntityView> {
        (self.entity_type() == "minecraft:player" || Kind::from_id(self.entity_type()).is_some())
            .then_some(self)
    }
    fn team(&self) -> Option<&str> {
        self.team
    }
    fn has_tag(&self, tag: &str) -> bool {
        self.mob.is_some_and(|mob| mob.scoreboard_tags.names().iter().any(|value| value == tag))
    }
    fn selected_item_nbt(&self) -> Option<Tag> {
        Some(self.equipment[0].as_ref()?.compound(None))
    }
    fn fishing_hook_open_water(&self) -> Option<bool> {
        self.open_water
    }
    fn sheep_sheared(&self) -> Option<bool> {
        self.mob
            .filter(|m| m.kind == Kind::Sheep)
            .map(|m| m.sheared)
    }
    fn cube_size(&self) -> Option<i32> {
        match self.mob?.kind {
            Kind::Slime(size) | Kind::MagmaCube(size) => Some(i32::from(size)),
            _ => None,
        }
    }
}

impl LivingEntityView for Actor<'_> {
    fn effect(&self, id: &str) -> Option<MobEffectInstance> {
        let effect = self
            .mob?
            .effects
            .get(crate::effects::Kind::lookup(id)?)?
            .current();
        Some(MobEffectInstance {
            amplifier: i32::from(effect.amplifier),
            duration: effect.duration,
            ambient: effect.ambient,
            visible: effect.visible,
        })
    }
    fn equipment(&self, slot: EquipmentSlot) -> ItemView<'_> {
        let index = match slot {
            EquipmentSlot::Mainhand => 0,
            EquipmentSlot::Offhand => 1,
            EquipmentSlot::Feet => 2,
            EquipmentSlot::Legs => 3,
            EquipmentSlot::Chest => 4,
            EquipmentSlot::Head => 5,
            EquipmentSlot::Body => 6,
        };
        self.equipment[index].as_ref().map_or_else(
            || ItemView::empty(),
            |item| ItemView {
                id: &item.id,
                count: i32::from(item.count),
                components: item.components(),
            },
        )
    }
    fn is_fall_flying(&self) -> bool {
        false
    }
    fn is_baby(&self) -> bool {
        self.mob.is_some_and(Mob::baby)
    }
}

pub(crate) enum LiveReward<'a> {
    Gift(&'a Mob),
    Shearing(&'a Mob, &'a Item),
    Brush {
        mob: &'a Mob,
        tool: &'a Item,
        player: Option<&'a LootPlayer>,
    },
    Fishing {
        id: i32,
        pos: Position,
        tool: &'a Item,
        open_water: bool,
        luck: f32,
    },
}

impl LiveReward<'_> {
    pub(crate) fn pos(&self) -> Position {
        match self {
            Self::Gift(mob) | Self::Shearing(mob, _) | Self::Brush { mob, .. } => mob.pose.pos,
            Self::Fishing { pos, .. } => *pos,
        }
    }
}

impl LootTables {
    pub(crate) fn live_reward(
        &self,
        key: &str,
        registry: &RegistrySnapshot,
        reward: LiveReward<'_>,
        location: LiveLootLocation<'_>,
        with_random: impl FnOnce(
            Option<&str>,
            &mut dyn FnMut(&mut XoroshiroRandomSource) -> io::Result<Vec<Item>>,
        ) -> io::Result<Vec<Item>>,
    ) -> io::Result<Vec<Item>> {
        let active = self.live.as_ref().and_then(|active| active.get());
        let Some(tables) = active.as_deref().unwrap_or(self).datapacks.as_deref() else {
            return Ok(Vec::new());
        };
        let Some(table) = tables.data.tables.get(key) else {
            return Ok(Vec::new());
        };
        let world = Context {
            data: tables,
            registry,
            state: None,
            location: Some(location),
        };
        let pos = reward.pos();
        let (set, actor, tool, interacting, luck) = match reward {
            LiveReward::Gift(mob) => (Sets::GIFT, Actor::from_mob(mob), None, None, 0.),
            LiveReward::Shearing(mob, tool) => {
                (Sets::SHEARING, Actor::from_mob(mob), Some(tool), None, 0.)
            }
            LiveReward::Brush { mob, tool, player } => (
                Sets::ENTITY_INTERACT,
                Actor::from_mob(mob),
                Some(tool),
                player.map(Actor::from_player),
                0.,
            ),
            LiveReward::Fishing {
                id,
                pos,
                tool,
                open_water,
                luck,
            } => {
                let mut bobber = Actor::new(DamageActor {
                    id,
                    kind: "minecraft:fishing_bobber",
                    pos,
                });
                bobber.open_water = Some(open_water);
                (Sets::FISHING, bobber, Some(tool), None, luck)
            }
        };
        let prototype = tool.map(|item| world.item_components(&item.id));
        let components = tool
            .zip(prototype.as_ref())
            .map(|(item, base)| SavedComponents::new(item.components(), base));
        let mut params = LootParams::builder(&world, &tables.data).with_luck(luck);
        if set.id == Sets::ENTITY_INTERACT.id {
            params = params.with(LootParam::Entity(EntityTarget::TargetEntity, &actor));
            if let Some(player) = &interacting {
                params = params.with(LootParam::Entity(EntityTarget::InteractingEntity, player));
            }
        } else {
            params = params
                .with(LootParam::Origin(pos))
                .with(LootParam::Entity(EntityTarget::This, &actor));
        }
        if let Some((tool, components)) = tool.zip(components.as_ref()) {
            params = params.with(LootParam::Tool(ItemView {
                id: &tool.id,
                count: i32::from(tool.count),
                components,
            }));
        }
        let params = params.build(set)?;
        with_random(table.random_sequence(), &mut |rng| {
            generate_items(key, &params, registry, rng)
        })
    }
}

impl LootTables {
    pub(crate) fn mob_drops(
        loot: Option<&Self>,
        registry: &RegistrySnapshot,
        mob: &Mob,
        player: Option<&LootPlayer>,
        attacker: Option<DamageActor>,
        rng: &mut XoroshiroRandomSource,
    ) -> io::Result<(Vec<Item>, i32)> {
        static BUILTIN: LazyLock<Tables> = LazyLock::new(|| Tables {
            data: LootRegistry::vanilla().expect("valid bundled loot predicates"),
            suppressed: Default::default(),
            vanilla_rewards: Default::default(),
            furnaces: None,
        });
        let active = loot.and_then(|loot| loot.live.as_ref()?.get());
        let tables = active
            .as_deref()
            .or(loot)
            .and_then(|t| t.datapacks.as_deref())
            .unwrap_or(&BUILTIN);
        let world = Context {
            data: tables,
            registry,
            state: None,
            location: None,
        };
        let victim = Actor::from_mob(mob);
        let killer = player.map(Actor::from_player);
        let other = attacker.map(Actor::new);
        let hit = mob.direct_hit.map(Actor::new);
        let direct = hit.as_ref().or_else(|| {
            other
                .as_ref()
                .or(killer.as_ref())
                .filter(|a| Some(a.identity.id) == mob.attacker)
        });
        let credited = killer
            .as_ref()
            .or(other.as_ref())
            .or_else(|| direct.filter(|a| Some(a.identity.id) == mob.attacker));
        let source = DamageSourceView {
            damage_type: mob.damage_type,
            direct_entity: direct.map(|a| a as &dyn EntityView),
            source_entity: credited.map(|a| a as &dyn EntityView),
            is_direct: direct.map(|a| a.identity.id) == credited.map(|a| a.identity.id),
        };
        let mut builder = LootParams::builder(&world, &tables.data)
            .with(LootParam::Origin(mob.pose.pos))
            .with(LootParam::Entity(EntityTarget::This, &victim))
            .with(LootParam::DamageSource(source))
            .with_luck(player.map_or(0., |p| p.luck));
        for (target, actor) in [
            (EntityTarget::Attacker, credited),
            (EntityTarget::AttackingPlayer, killer.as_ref()),
            (EntityTarget::DirectAttacker, direct),
        ] {
            if let Some(actor) = actor {
                builder = builder.with(LootParam::Entity(target, actor));
            }
        }
        let params = builder.build(Sets::ENTITY)?;
        let credit = LootCredit {
            player_kill: params.entity(EntityTarget::AttackingPlayer).is_some(),
            looting: crate::loot_tables::predicates::killer_enchantment(
                &params,
                "minecraft:looting",
            )
            .clamp(0, 255) as u8,
            lightning: crate::armor::tags::DamageTags::new(registry, mob.damage_type)
                .has("minecraft:is_lightning"),
        };
        let table = format!(
            "minecraft:entities/{}",
            mob.kind.id().trim_start_matches("minecraft:")
        );
        let items =
            if mob.should_drop_loot() && tables.data.tables.contains_key(&table) {
                Some(generate_items(&table, &params, registry, rng)?)
            } else if tables.suppressed.contains(&table) {
                Some(Vec::new())
            } else {
                None
            };
        mob.death_drops_with_registry(rng, credit, items, Some(registry))
    }
}

#[test]
fn juvenile_water_mobs_do_not_roll_active_entity_pools() -> io::Result<()> {
    let registry = crate::registry::terrain_registry(&[]);
    let mut data = LootRegistry::vanilla()?;
    // Two equally weighted entries force a random draw even though neither
    // produces an item. Discarding the result after generation would fail.
    let kinds = [Kind::Squid, Kind::GlowSquid, Kind::Dolphin];
    for kind in kinds {
        let key = format!("minecraft:entities/{}", kind.id().trim_start_matches("minecraft:"));
        data.tables.insert(key, LootTable::from_json(
            &json!({"type":"minecraft:entity","pools":[{"rolls":1,"entries":[
                {"type":"minecraft:empty"}, {"type":"minecraft:empty"}
            ]}]}),
            &crate::components::NbtValues,
        )?);
    }
    let tables = LootTables {
        datapacks: Some(Arc::new(Tables {
            data,
            suppressed: Default::default(),
            vanilla_rewards: Default::default(),
            furnaces: None,
        })),
        ..Default::default()
    };
    let player = LootPlayer { id: 2, pos: [0.; 3], luck: 0., equipment: Default::default() };
    for kind in kinds {
        let mut mob = Mob::new(1, kind, Default::default(), false)?;
        mob.age = -1;
        let mut random = XoroshiroRandomSource::new(46);
        let (drops, xp) = LootTables::mob_drops(
            Some(&tables), &registry, &mob, Some(&player), None, &mut random,
        )?;
        assert!(drops.is_empty());
        assert_eq!(xp, 0);
        assert_eq!(random.next_long(), XoroshiroRandomSource::new(46).next_long());
    }
    Ok(())
}
