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

struct Actor<'a> {
    identity: DamageActor,
    mob: Option<&'a Mob>,
    equipment: [Option<Item>; 7],
    components: DataComponentMap,
}

impl Actor<'_> {
    fn new(identity: DamageActor) -> Self {
        Self {
            identity,
            mob: None,
            equipment: Default::default(),
            components: Default::default(),
        }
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
    fn selected_item_nbt(&self) -> Option<Tag> {
        Some(self.equipment[0].as_ref()?.compound(None))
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
        };
        let mut victim = Actor::new(DamageActor {
            id: mob.id,
            kind: mob.kind.id(),
            pos: mob.pose.pos,
        });
        victim.mob = Some(mob);
        victim.equipment = std::array::from_fn(|i| {
            if i == 6 {
                mob.wolf.armor.clone().or_else(|| mob.horse.armor.clone())
            } else {
                mob.equipped_item(i)
            }
        });
        let killer = player.map(|p| {
            let mut actor = Actor::new(DamageActor {
                id: p.id,
                kind: "minecraft:player",
                pos: p.pos,
            });
            actor.equipment[..6].clone_from_slice(&p.equipment);
            actor
        });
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
            if tables.data.tables.contains_key(&table) && !(mob.kind.farm_animal() && mob.baby()) {
                Some(generate_items(&table, &params, registry, rng)?)
            } else if tables.suppressed.contains(&table) {
                Some(Vec::new())
            } else {
                None
            };
        mob.death_drops(rng, credit, items)
    }
}
