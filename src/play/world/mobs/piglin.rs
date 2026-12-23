//! ZombifiedPiglin's neutral target selector and periodic group alert.
//! Persistent anger stores a UUID and absolute game time. Runtime ids
//! and delayed sounds belong only to this loaded instance.
use super::*;
use crate::mobs::Target;
use crate::random::RandomSource;

pub(super) fn consume_crossbow_rocket(mob: &mut Mob) {
    let offhand = if let Some(slot) = mob
        .plugin_equipment
        .as_mut()
        .and_then(|slots| slots[1].as_mut())
    {
        slot
    } else if let Some(hands) = mob.protectors.as_mut().filter(|hands| hands[1].is_some()) {
        &mut hands[1]
    } else if let Some(state) = &mut mob.nether {
        &mut state.offhand
    } else {
        return;
    };
    if let Some(rocket) = offhand
        .as_mut()
        .filter(|item| item.id == crate::crafting::fireworks::ROCKET)
    {
        rocket.count = rocket.count.saturating_sub(1);
        if rocket.count == 0 {
            *offhand = None;
        }
    }
}

pub(super) fn target(mob: &mut Mob, id: i32) {
    let brain = &mut mob.brain;
    if brain.prey.is_none() {
        let mut rng = brain.rng();
        brain.piglin.sound_delay = rng.next_int_inclusive(0, 20) as u8;
        brain.piglin.alert_delay = rng.next_int_inclusive(80, 120) as u8;
        brain.random = rng.state().seed;
    }
    brain.prey = Some(id);
    brain.unseen_ticks = 0;
}

fn clear(mob: &mut Mob) {
    mob.stop_spear();
    let brain = &mut mob.brain;
    brain.prey = None;
    brain.retaliating = false;
    brain.unseen_ticks = 0;
    brain.piglin.alert = false;
    brain.piglin.sound_delay = 0;
    brain.target = None;
    brain.pursuing = false;
}

pub(super) fn forget(mob: &mut Mob) {
    clear(mob);
    mob.attacker = None;
    mob.brain.piglin.alert_delay = 0;
    mob.brain.piglin.hurt_sequence = Some(mob.damage_sequence);
    mob.brain.path.clear();
    mob.brain.piglin.anger_end = -1;
    mob.brain.piglin.angry_at = None;
}

impl Simulation {
    fn anger_duration(
        &self,
        mob: &mut Mob,
        chunk: impl FnOnce(ChunkPos) -> Option<Arc<ChunkData>>,
        target: i32,
    ) -> Option<i32> {
        let mut rng = mob.brain.rng();
        let anger = rng.next_int_inclusive(400, 780);
        mob.brain.random = rng.state().seed;
        let Some(hook) = &self.pig_zombie_anger_events else {
            return Some(anger);
        };
        let owner = self.owner.upgrade()?;
        let key = mob.pose.chunk();
        if !owner.owns(key) {
            return None;
        }
        let chunk = chunk(key)?;
        hook(crate::play::PigZombieAngerEvent {
            id: mob.id,
            uuid: mob.uuid,
            pose: mob.pose,
            health: mob.health,
            target,
            anger,
            chunk,
            owner,
        })
    }

    pub(super) fn universal_anger(&self, mob: &mut Mob, decisions: &targeting::Decisions<'_>) {
        forget(mob);
        // No particular player owns this timer. The event uses zero for no target.
        if let Some(duration) =
            self.anger_duration(mob, |key| decisions.terrain.get(&key).cloned(), 0)
        {
            mob.brain.piglin.anger_end = self.clock.game_time().saturating_add(i64::from(duration));
        }
    }

    pub(super) fn piglin_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        decisions: &super::targeting::Decisions<'_>,
    ) -> Option<Target> {
        let previous = mob.brain.prey;
        let now = self.clock.game_time();
        let origin = mob.pose.pos;
        let eyes = mob.eyes();
        let distance = |p: &Target| {
            origin
                .iter()
                .zip(p.pos)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
        };
        let visible = |p: &Target| {
            crate::targeting::clear_path(
                &self.registry,
                eyes,
                [p.pos[0], p.eye, p.pos[2]],
                |[x, y, z]| block(x, y, z),
            ) == Some(true)
        };
        let find = |mob: &Mob, id| decisions.combat_target(mob, id);
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        mob.brain.piglin.alert = false;
        if mob.brain.piglin.anger_end <= now && mob.brain.prey.is_none() {
            mob.brain.piglin.angry_at = None;
            mob.brain.piglin.anger_end = -1;
        }
        // The reset goal tests the identity and timestamp of the hit, even
        // when the player is outside the retaliation selector's range.
        let fresh_hit = mob.brain.piglin.hurt_sequence != Some(mob.damage_sequence);
        if fresh_hit
            && let Some(id) = mob.attacker
            && self.clock.rules().universal_anger
            && self.players.shot_player(id, decisions.live).is_some()
        {
            self.universal_anger(mob, decisions);
            mob.brain.piglin.alert = true;
            return None;
        }
        if select
            && mob.hurt_ticks > 0
            && fresh_hit
            && let Some(p) = mob.attacker.and_then(|id| find(mob, id))
        {
            mob.brain.piglin.hurt_sequence = Some(mob.damage_sequence);
            target(mob, p.id);
            mob.brain.retaliating = true;
            mob.brain.piglin.alert = true;
        }
        if let Some(id) = mob.brain.prey {
            if let Some(foe) = find(mob, id) {
                if select {
                    mob.brain.unseen_ticks = if visible(&foe) {
                        0
                    } else {
                        mob.brain.unseen_ticks.saturating_add(1)
                    };
                    let limit = if mob.brain.retaliating { 150 } else { 30 };
                    if mob.brain.unseen_ticks > limit {
                        clear(mob);
                    }
                }
            } else if decisions.entity(id).is_some_and(|m| m.health <= 0.) {
                forget(mob);
            } else {
                clear(mob);
            }
        }
        if select && mob.brain.prey.is_none() && mob.brain.piglin.anger_end > now {
            let mut rng = mob.brain.rng();
            let acquire = rng.next_bounded(5) == 0;
            mob.brain.random = rng.state().seed;
            if acquire {
                let remembered = mob.brain.piglin.angry_at;
                let universal = remembered.is_none() && self.clock.rules().universal_anger;
                let player = players
                    .iter()
                    .filter(|p| universal || decisions.target_uuid(p.id) == remembered)
                    .filter_map(|p| find(mob, p.id))
                    .filter(visible)
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)));
                let remembered_mob = || decisions.remembered_mob(mob, remembered?).filter(visible);
                if let Some(p) = player.or_else(remembered_mob) {
                    target(mob, p.id);
                }
            }
        }
        if previous != mob.brain.prey {
            let proposed = mob.brain.prey.and_then(|id| find(mob, id));
            let chosen = decisions.opponent(mob, previous, proposed);
            if chosen.is_none() || chosen.map(|t| t.id) != proposed.map(|t| t.id) {
                clear(mob);
                if let Some(foe) = chosen.and_then(|t| find(mob, t.id)) {
                    target(mob, foe.id);
                }
            }
        }
        if mob.brain.piglin.anger_end > now && mob.brain.piglin.sound_delay > 0 {
            mob.brain.piglin.sound_delay -= 1;
            if mob.brain.piglin.sound_delay == 0 {
                self.voice(mob, "angry");
            }
        }
        let p = find(mob, mob.brain.prey?)?;
        let Some(uuid) = decisions.target_uuid(p.id) else {
            clear(mob);
            return None;
        };
        // NeutralMob.updatePersistentAnger(level, true) restarts the timer
        // even for the same target. A plugin can veto each refresh.
        let Some(duration) = self.anger_duration(
            mob,
            |key| Some(chunks.get(&key)?.chunk.read().unwrap().clone()),
            p.id,
        ) else {
            forget(mob);
            return None;
        };
        mob.brain.piglin.angry_at = Some(uuid);
        mob.brain.piglin.anger_end = now.saturating_add(i64::from(duration));
        if mob.brain.piglin.alert_delay == 0 {
            mob.brain.piglin.alert |= visible(&p);
            let mut rng = mob.brain.rng();
            mob.brain.piglin.alert_delay = rng.next_int_inclusive(80, 120) as u8;
            mob.brain.random = rng.state().seed;
        } else {
            mob.brain.piglin.alert_delay -= 1;
        }
        Some(p)
    }
}

#[test]
fn mob_damage_shares_anger_and_preserves_the_attackers_uuid() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        for kind in [Kind::Skeleton, Kind::IronGolem] {
            let attacker = sim.spawn(kind, [41., 64., 40.], false)?;
            let groups = [(key, Arc::new(vec![attacker.clone()]))];
            let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
            let mut pig = sim.spawn(Kind::ZombifiedPiglin, [40., 64., 40.], false)?;
            pig.brain.piglin.spear = false;
            let prior = pig.clone();
            pig.hurt_ticks = 9;
            pig.attacker = Some(attacker.id);
            let selected = sim.piglin_ai(&mut pig, chunks, &block, &[], &decisions);
            assert_eq!(selected.map(|t| t.id), Some(attacker.id));
            assert!(pig.brain.piglin.alert);
            pig.pose.grounded = true;
            let stone = sim.registry.default_block_state("minecraft:stone");
            let flat = |_, y, _| if y < 64 { stone } else { air };
            let mut strikes = Vec::new();
            for tick in 0..25 {
                pig.ticks = tick;
                if let Some(hit) = pig.steer(&sim.registry, &flat, selected.as_slice(), None).2 {
                    strikes.push(hit);
                    break;
                }
            }
            assert_eq!(strikes.len(), 1);
            let mut combat = HashMap::from([(key, vec![pig.clone(), attacker.clone()])]);
            alerts::resolve_melee(
                sim,
                chunks,
                &mut combat,
                &mut strikes,
                &mut Vec::new(),
                &mut Vec::new(),
            )?;
            assert!(strikes.is_empty());
            assert!(combat[&key][1].health < attacker.health);
            assert_eq!(combat[&key][1].attacker, Some(pig.id));
            assert!((400..=780).contains(&(pig.brain.piglin.anger_end - sim.clock.game_time())));
            assert!((79..=119).contains(&pig.brain.piglin.alert_delay));
            let mut batch = alerts::Batch::default();
            batch.observe(&prior, &pig);
            let mut next = HashMap::from([(
                key,
                vec![sim.spawn(Kind::ZombifiedPiglin, [39., 64., 40.], false)?],
            )]);
            batch.publish(sim, &mut next, &decisions, &block);
            let ally = &mut next.get_mut(&key).unwrap()[0];
            assert_eq!(ally.brain.prey, Some(attacker.id));
            sim.piglin_ai(ally, chunks, &block, &[], &decisions);
            assert!(!ally.brain.piglin.alert);
            assert_eq!(ally.brain.piglin.angry_at, Some(attacker.uuid));
            let mut restored = Mob::load(ally.id, &ally.save())?;
            for _ in 0..100 {
                if sim
                    .piglin_ai(&mut restored, chunks, &block, &[], &decisions)
                    .is_some()
                {
                    break;
                }
            }
            assert_eq!(restored.brain.prey, Some(attacker.id));
        }
        Ok(())
    })
}

use crate::drops::GroundItem;
use crate::player_data::Item;

const INGOT: &str = "minecraft:gold_ingot";
const NUGGET: &str = "minecraft:gold_nugget";

#[derive(Clone, Copy)]
struct Gear {
    slot: usize,
    value: [f64; 2],
}

pub(super) struct Interests {
    loved: Vec<u32>,
    preferred: Vec<u32>,
    skeleton_weapons: Vec<u32>,
    drowned_weapons: Vec<u32>,
    wither_disliked: Vec<u32>,
    food: Vec<u32>,
    gear: HashMap<u32, Gear>,
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
enum Pickup {
    Admire,
    Eat,
    Store,
    Equip(usize),
}

impl Interests {
    pub(super) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let items = "minecraft:item";
        let mut tags = registry.selected_tag_ids(|table, tag| {
            table == items
                && matches!(
                    tag,
                    "minecraft:piglin_loved"
                        | "minecraft:piglin_preferred_weapons"
                        | "minecraft:piglin_food"
                        | "minecraft:skeleton_preferred_weapons"
                        | "minecraft:drowned_preferred_weapons"
                        | "minecraft:wither_skeleton_disliked_weapons"
                )
        })?;
        let mut gear = HashMap::new();
        // Cache the vanilla attack damage, defense and toughness modifiers.
        for item in crate::item_behaviors_inventory::Items::all() {
            let Some(id) = registry.id(items, &item.canonical_name()) else {
                continue;
            };
            let Some(raw) = item.component("attribute_modifiers").filter(|s| *s != "[]") else {
                continue;
            };
            let mods: Vec<serde_json::Value> = serde_json::from_str(raw)?;
            for modifier in mods {
                let slot = match modifier["slot"].as_str() {
                    Some("mainhand") => 0,
                    Some("feet") => 2,
                    Some("legs") => 3,
                    Some("chest") => 4,
                    Some("head") => 5,
                    _ => continue,
                };
                let index = match modifier["type"].as_str() {
                    Some("minecraft:attack_damage") if slot == 0 => 0,
                    Some("minecraft:armor") if slot != 0 => 0,
                    Some("minecraft:armor_toughness") if slot != 0 => 1,
                    _ => continue,
                };
                gear.entry(id)
                    .or_insert(Gear {
                        slot,
                        value: [0.; 2],
                    })
                    .value[index] = modifier["amount"].as_f64().unwrap_or_default();
            }
        }
        for name in ["minecraft:crossbow", "minecraft:bow"] {
            let Some(id) = registry.id(items, name) else {
                continue;
            };
            gear.insert(
                id,
                Gear {
                    slot: 0,
                    value: [0.; 2],
                },
            );
        }
        Ok(Self {
            skeleton_weapons: tags
                .remove(&(items, "minecraft:skeleton_preferred_weapons"))
                .unwrap_or_default(),
            drowned_weapons: tags
                .remove(&(items, "minecraft:drowned_preferred_weapons"))
                .unwrap_or_default(),
            wither_disliked: tags
                .remove(&(items, "minecraft:wither_skeleton_disliked_weapons"))
                .unwrap_or_default(),
            loved: tags
                .remove(&(items, "minecraft:piglin_loved"))
                .unwrap_or_default(),
            preferred: tags
                .remove(&(items, "minecraft:piglin_preferred_weapons"))
                .unwrap_or_default(),
            food: tags
                .remove(&(items, "minecraft:piglin_food"))
                .unwrap_or_default(),
            gear,
        })
    }

    fn upgrade(
        &self,
        registry: &RegistrySnapshot,
        mob: &Mob,
        item: &Item,
        id: u32,
    ) -> Option<usize> {
        let gear = self.gear.get(&id)?;
        let Some(old) = mob.equipped_item(gear.slot) else {
            return Some(gear.slot);
        };
        let other = registry.id("minecraft:item", &old.id)?;
        let enchantments = |stack: &Item| match stack.components().get("minecraft:enchantments") {
            Some(crate::nbt::Tag::Compound(levels)) => levels.len(),
            _ => 0,
        };
        if let Some(crate::nbt::Tag::Compound(levels)) =
            old.components().get("minecraft:enchantments")
            && levels.get("minecraft:binding_curse").is_some()
        {
            return None;
        }
        let quality = |stack: &Item, key: u32| {
            let piglin = mob.kind == Kind::Piglin;
            let preferred = match mob.kind {
                Kind::Piglin => !mob.baby() && self.preferred.contains(&key),
                Kind::Drowned => self.drowned_weapons.contains(&key),
                kind if kind.skeleton_family() && kind != Kind::WitherSkeleton => {
                    self.skeleton_weapons.contains(&key)
                }
                _ => false,
            };
            (
                piglin && (preferred || self.loved.contains(&key)),
                preferred,
                self.gear.get(&key).map_or([0.; 2], |g| g.value),
                enchantments(stack),
                std::cmp::Reverse(stack.damage()),
                stack.components().get("minecraft:custom_name").is_some(),
            )
        };
        (quality(item, id) > quality(&old, other)).then_some(gear.slot)
    }
}

fn space(inventory: &[Item], stack: &Item, count: u8, max: u8) -> bool {
    inventory.len() < 8
        || inventory.iter().any(|old| {
            old.id == stack.id
                && old.components() == stack.components()
                && max.saturating_sub(old.count) >= count
        })
}

fn store(inventory: &mut Vec<Item>, stack: Item, max: u8) {
    if let Some(old) = inventory.iter_mut().find(|old| {
        old.id == stack.id
            && old.components() == stack.components()
            && max.saturating_sub(old.count) >= stack.count
    }) {
        old.count += stack.count;
    } else {
        inventory.push(stack);
    }
}

impl Simulation {
    // Use the same item snapshot, event and atomic take as the piglin sensor.
    // Generic Mob.aiStep only considers items already inside pickup reach.
    fn pickup_action(&self, mob: &Mob, stack: &Item) -> Option<Pickup> {
        if mob.kind == Kind::Piglin {
            return self.piglin_pickup(mob, stack);
        }
        if !mob.can_pick_up
            || mob.health <= 0.
            || stack.count == 0
            || matches!(
                mob.kind,
                Kind::Dolphin
                    | Kind::Fox
                    | Kind::Panda
                    | Kind::Allay
                    | Kind::Villager
                    | Kind::SulfurCube
                    | Kind::Mannequin
            )
        {
            return None;
        }
        let id = self.registry.id("minecraft:item", &stack.id)?;
        if mob.kind.skeleton_family() && stack.id.ends_with("_spear")
            || mob.kind == Kind::WitherSkeleton
                && self.piglin_interests.wither_disliked.contains(&id)
            || mob.kind.zombie()
                && (stack.id == "minecraft:glow_ink_sac"
                    || mob.baby()
                        && (mob.brain.mob_mount.is_some() || mob.brain.cart.is_some())
                        && matches!(
                            stack.id.as_str(),
                            "minecraft:egg" | "minecraft:brown_egg" | "minecraft:blue_egg"
                        ))
        {
            return None;
        }
        if let Some(slot) = self
            .piglin_interests
            .upgrade(&self.registry, mob, stack, id)
        {
            return Some(Pickup::Equip(slot));
        }
        let slot = match stack.metadata(&self.registry)?.equipment_slot {
            Some(slot @ 1..=5) if mob.equipped_item(slot as usize).is_none() => slot as usize,
            Some(6..) => return None,
            _ => 0,
        };
        mob.equipped_item(slot)
            .is_none()
            .then_some(Pickup::Equip(slot))
    }

    fn piglin_pickup(&self, mob: &Mob, stack: &Item) -> Option<Pickup> {
        let n = mob.nether.as_ref()?;
        if mob.kind != Kind::Piglin
            || mob.health <= 0.
            || mob.no_ai
            || n.offhand.is_some()
            || n.admiring > 0
            || n.flee.is_some()
            || n.disabled > 0 && mob.brain.prey.is_some()
            || mob.equipped_item(1).is_some()
            || stack.count == 0
        {
            return None;
        }
        let id = self.registry.id("minecraft:item", &stack.id)?;
        let interests = &self.piglin_interests;
        if stack.id == INGOT && !n.baby {
            return Some(Pickup::Admire);
        }
        let count = if stack.id == NUGGET { stack.count } else { 1 };
        let room = || {
            crate::drops::stack_limit(stack, &self.registry)
                .is_ok_and(|max| space(&n.inventory, stack, count, max))
        };
        if interests.loved.contains(&id) {
            return room().then_some(Pickup::Admire);
        }
        if stack.id == NUGGET {
            return room().then_some(Pickup::Store);
        }
        if interests.food.contains(&id) {
            return (mob.brain.piglin.ate_recently == 0 && room()).then_some(Pickup::Eat);
        }
        interests
            .upgrade(&self.registry, mob, stack, id)
            .map(Pickup::Equip)
    }

    /// Leave only a completed adult payment for the barter timer. Return
    /// overflow to the owner tick so it can stage a ground drop.
    pub(super) fn piglin_admiration(&self, mob: &mut Mob, interrupted: bool) -> Option<Item> {
        mob.brain.piglin.ate_recently = mob.brain.piglin.ate_recently.saturating_sub(1);
        let n = mob.nether.as_mut()?;
        if interrupted {
            n.admiring = 0;
        } else if n.admiring > 1 {
            return None;
        }
        let stack = n.offhand.as_ref()?;
        if stack.id == INGOT && !n.baby {
            if interrupted {
                n.offhand = None;
            }
            return None;
        }
        n.admiring = 0;
        let stack = n.offhand.take()?;
        let slot = self
            .registry
            .id("minecraft:item", &stack.id)
            .and_then(|id| {
                self.piglin_interests
                    .upgrade(&self.registry, mob, &stack, id)
            });
        if let Some(slot) = slot {
            equip(mob, stack, slot);
        } else {
            let max = crate::drops::stack_limit(&stack, &self.registry).unwrap_or(1);
            let inventory = &mut mob.nether.as_mut().unwrap().inventory;
            if !space(inventory, &stack, stack.count, max) {
                return Some(stack);
            }
            store(inventory, stack, max);
        }
        None
    }
}

fn equip(mob: &mut Mob, stack: Item, slot: usize) {
    if mob.kind.zombie() || mob.kind.skeleton_family() {
        mob.acquired_gear(slot, stack);
        return;
    }
    if mob.kind == Kind::Piglin {
        mob.gear.preserve(slot);
    }
    // Use native slots for the equipment represented by the Nether codec.
    // Keep exact stacks visible to observers via the equipment override.
    if mob.kind == Kind::Piglin && slot == 0 {
        let n = mob.nether.as_mut().unwrap();
        n.weapon = matches!(
            stack.id.as_str(),
            "minecraft:crossbow"
                | "minecraft:golden_sword"
                | "minecraft:golden_spear"
                | "minecraft:golden_axe"
        )
        .then(|| stack.clone());
        n.charging = false;
        n.charge = 0;
    } else if mob.kind == Kind::Piglin && slot >= 2 && stack.id.starts_with("minecraft:golden_") {
        mob.gear.wear_gold(slot - 2);
    }
    mob.plugin_equipment.get_or_insert_with(Default::default)[slot] = Some(Some(stack));
    mob.persistent = true;
}

fn accept(mob: &mut Mob, action: Pickup, stack: Item, max: u8) {
    match action {
        Pickup::Eat => mob.brain.piglin.ate_recently = 200,
        Pickup::Store => store(&mut mob.nether.as_mut().unwrap().inventory, stack, max),
        Pickup::Equip(slot) => equip(mob, stack, slot),
        Pickup::Admire => {
            mob.persistent |= stack.id != INGOT;
            let n = mob.nether.as_mut().unwrap();
            n.admiring = 119;
            n.offhand = Some(stack);
            n.charge = 0;
            n.charging = false;
        }
    }
    mob.brain.path.clear();
    mob.brain.target = None;
    mob.brain.pursuing = false;
}

fn reach(mob: &Mob, item: &GroundItem) -> bool {
    let mut bounds = mob.body(mob.pose.pos);
    for axis in [0, 2] {
        bounds.min[axis] -= 1.;
        bounds.max[axis] += 1.;
    }
    bounds.intersects_entity(&item.bounds())
}

#[derive(Default)]
pub(super) struct Pickups(Vec<(i32, [u8; 16], GroundItem)>);

impl Pickups {
    pub(super) fn wanted(
        &mut self,
        sim: &Simulation,
        mob: &Mob,
        items: &HashMap<ChunkPos, Arc<Vec<GroundItem>>>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<([f64; 3], [f64; 3])> {
        if items.is_empty() || !sim.clock.rules().mob_griefing || mob.brain.prey.is_some() {
            return None;
        }
        let distance = |item: &GroundItem| {
            (0..3)
                .map(|i| (item.pos()[i] - mob.pose.pos[i]).powi(2))
                .sum::<f64>()
        };
        let center = mob.pose.chunk();
        let item = (-1..=1)
            .flat_map(|z| (-1..=1).map(move |x| ChunkPos::new(center.x + x, center.z + z)))
            .filter_map(|key| items.get(&key))
            .flat_map(|g| g.iter())
            .filter(|item| {
                item.pickup_delay() == 0
                    && distance(item) < 81.
                    && item
                        .item()
                        .is_some_and(|stack| sim.piglin_pickup(mob, stack).is_some())
                    && crate::targeting::clear_path(
                        &sim.registry,
                        mob.eyes(),
                        item.pos(),
                        |[x, y, z]| block(x, y, z),
                    ) == Some(true)
            })
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        if reach(mob, item) {
            self.0.push((mob.id, mob.uuid, item.clone()));
        }
        Some((item.pos(), item.pos()))
    }

    fn nearby_equipment(&mut self, sim: &Simulation, chunks: &Chunks, ground: &ground::Ground) {
        if !sim.clock.rules().mob_griefing {
            return;
        }
        let Some(owner) = sim.owner.upgrade() else {
            return;
        };
        let items = ground.village_items(chunks);
        if items.is_empty() {
            return;
        }
        let groups = chunks.entity_groups(&owner, &sim.state.lock().unwrap().by_chunk);
        for (key, group) in groups {
            for mob in group
                .iter()
                .filter(|m| m.can_pick_up && m.kind != Kind::Piglin)
            {
                let mut candidates: Vec<_> = grid(key)
                    .filter(|&cell| chunks.ticks_entities(&owner, cell))
                    .filter_map(|cell| items.get(&cell))
                    .flat_map(|drops| drops.iter())
                    .filter(|drop| {
                        drop.pickup_delay() == 0
                            && reach(mob, drop)
                            && drop
                                .item()
                                .is_some_and(|stack| sim.pickup_action(mob, stack).is_some())
                    })
                    .cloned()
                    .collect();
                candidates.sort_unstable_by_key(ground::pickup::order);
                self.0
                    .extend(candidates.into_iter().map(|drop| (mob.id, mob.uuid, drop)));
            }
        }
    }

    pub(super) fn collect(
        mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        self.nearby_equipment(sim, chunks, ground);
        for (id, uuid, item) in self.0 {
            let Some(stack) = item.item() else { continue };
            let mob = {
                let state = sim.state.lock().unwrap();
                grid(item.chunk())
                    .filter(|key| chunks.contains_key(key))
                    .filter_map(|key| state.by_chunk.get(&key))
                    .flat_map(|g| g.iter())
                    .find(|m| m.id == id && m.uuid == uuid)
                    .cloned()
            };
            let Some(mob) = mob else { continue };
            let Some(action) = sim.pickup_action(&mob, stack) else {
                continue;
            };
            let count = if mob.kind == Kind::Piglin && stack.id == NUGGET
                || mob.kind != Kind::Piglin && action == Pickup::Equip(0)
            {
                stack.count
            } else {
                1
            };
            let mut left = stack.clone();
            left.count -= count;
            let mut taken = stack.clone();
            taken.count = count;
            if !sim.clock.rules().mob_griefing
                || item.pickup_delay() != 0
                || !reach(&mob, &item)
                || !ground.still_present(&item)
                || !crate::menu::supported_with_registry(&taken, &sim.registry)
                || !sim.carrier_event(chunks, &mob, &item, false, i32::from(left.count))
            {
                continue;
            }
            let max = crate::drops::stack_limit(&taken, &sim.registry)?;
            let mut rng = mob.brain.rng();
            let replacement = if let Pickup::Equip(slot) = action
                && (mob.kind.zombie() || mob.kind.skeleton_family())
                && let Some(old) = mob.equipped_item(slot)
                && mob.replacement_drop(slot, rng.next_float())
            {
                ground.prepare(chunks, ground::Source::Mob(mob.pose.pos), vec![old])?
            } else {
                Vec::new()
            };
            let _save = sim.rewards.read().unwrap();
            let mut state = sim.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&mob.pose.chunk())
                && let Some(actual) = Arc::make_mut(group)
                    .iter_mut()
                    .find(|m| m.id == id && m.uuid == uuid)
                && sim.clock.rules().mob_griefing
                && actual.brain.random == mob.brain.random
                && actual.plugin_equipment == mob.plugin_equipment
                && actual.gear == mob.gear
                && sim.pickup_action(actual, &taken) == Some(action)
                && reach(actual, &item)
                && ground.villager_take(&item, id, (left.count > 0).then_some(left))?
            {
                actual.brain.random = rng.state().seed;
                accept(actual, action, taken, max);
                drop(state);
                if !replacement.is_empty() {
                    ground.publish(replacement);
                }
            }
        }
        Ok(())
    }
}

#[test]
fn piglin_ground_loved_items_pay_only_with_ingots_and_upgrade_gear() -> io::Result<()> {
    super::wool::with_farm_simulation(|sim| {
        let mut mob = sim.spawn(Kind::Piglin, [8., 64., 8.], false)?;
        let item = |name| Item::new(name, 1).unwrap();
        let pickup = |mob: &Mob, name| sim.piglin_pickup(mob, &item(name));
        let mut delayed = GroundItem::new(
            1,
            [1; 16],
            item("gold_ingot"),
            mob.pose.pos,
            [0.; 3],
            &sim.registry,
        )?;
        delayed.set_pickup_delay(10);
        let bell = GroundItem::new(
            2,
            [2; 16],
            item("bell"),
            [8.5, 64., 8.],
            [0.; 3],
            &sim.registry,
        )?;
        let items = HashMap::from([(mob.pose.chunk(), Arc::new(vec![delayed, bell.clone()]))]);
        let mut pickups = Pickups::default();
        let air = sim.registry.default_block_state("minecraft:air");
        assert_eq!(
            pickups.wanted(sim, &mob, &items, &|_, _, _| air),
            Some((bell.pos(), bell.pos()))
        );
        assert_eq!(pickups.0.len(), 1);
        assert_eq!(pickups.0[0].2.id(), bell.id());
        for name in [
            "raw_gold",
            "deepslate_gold_ore",
            "bell",
            "clock",
            "golden_dandelion",
            "golden_nautilus_armor",
            "glistering_melon_slice",
        ] {
            assert_eq!(pickup(&mob, name), Some(Pickup::Admire), "{name}");
        }
        assert_eq!(pickup(&mob, "leather"), None);
        assert_eq!(pickup(&mob, "gold_nugget"), Some(Pickup::Store));
        assert_eq!(pickup(&mob, "porkchop"), Some(Pickup::Eat));
        accept(&mut mob, Pickup::Eat, item("porkchop"), 64);
        assert_eq!(pickup(&mob, "cooked_porkchop"), None);
        for _ in 0..200 {
            assert!(sim.piglin_admiration(&mut mob, false).is_none());
        }
        assert_eq!(pickup(&mob, "cooked_porkchop"), Some(Pickup::Eat));
        for name in ["clock", "golden_sword", "golden_helmet", INGOT] {
            let action = pickup(&mob, name).unwrap();
            assert_eq!(action, Pickup::Admire);
            accept(&mut mob, action, item(name), 64);
            assert_eq!(mob.nether.as_ref().unwrap().admiring, 119);
            assert!(pickup(&mob, "bell").is_none());
            mob.nether.as_mut().unwrap().admiring = 1;
            assert!(sim.piglin_admiration(&mut mob, false).is_none());
            assert_eq!(mob.offhand().is_some(), name == INGOT);
        }
        assert_eq!(mob.nether.as_ref().unwrap().inventory, [item("clock")]);
        assert_eq!(mob.equipped_item(0), Some(item("golden_sword")));
        assert_eq!(mob.equipped_item(5), Some(item("golden_helmet")));
        mob.nether.as_mut().unwrap().baby = true;
        assert!(sim.piglin_admiration(&mut mob, false).is_none());
        assert!(mob.offhand().is_none());
        mob.nether.as_mut().unwrap().baby = false;
        assert_eq!(pickup(&mob, "crossbow"), Some(Pickup::Equip(0)));
        assert!(pickup(&mob, "wooden_sword").is_none());
        let mut other = sim.spawn(Kind::Piglin, [8., 64., 8.], false)?;
        assert_eq!(pickup(&other, "iron_sword"), Some(Pickup::Equip(0)));
        accept(&mut other, Pickup::Equip(0), item("iron_sword"), 1);
        assert_eq!(pickup(&other, "diamond_sword"), Some(Pickup::Equip(0)));
        assert_eq!(pickup(&other, "diamond_chestplate"), Some(Pickup::Equip(4)));
        Ok(())
    })
}

#[test]
fn general_pickup_requires_permission_and_equips_the_stack() -> io::Result<()> {
    super::wool::with_farm_simulation(|sim| {
        let mut mob = sim.spawn(Kind::Zombie, [8., 64., 8.], false)?;
        let sword = Item::new("diamond_sword", 1)?;
        let armor = Item::new("iron_chestplate", 1)?;
        assert_eq!(sim.pickup_action(&mob, &sword), None);
        mob.can_pick_up = true;
        for (slot, stack) in [(0, sword), (4, armor)] {
            let action = sim.pickup_action(&mob, &stack).unwrap();
            assert_eq!(action, Pickup::Equip(slot));
            accept(&mut mob, action, stack.clone(), 1);
            assert_eq!(mob.equipped_item(slot).as_ref(), Some(&stack));
        }
        assert!(mob.persistent);
        assert_eq!(sim.pickup_action(&mob, &Item::new("stick", 1)?), None);
        let restored = Mob::load(2, &mob.save())?;
        assert!(restored.can_pick_up);
        assert_eq!(restored.equipped_item(0), mob.equipped_item(0));
        assert_eq!(restored.equipped_item(4), mob.equipped_item(4));
        Ok(())
    })
}

#[test]
fn forgiven_piglin_cannot_replay_retaliation() -> io::Result<()> {
    let mut mob = Mob::new(1, Kind::ZombifiedPiglin, Default::default(), false)?;
    mob.brain.piglin.anger_end = 400;
    mob.brain.piglin.angry_at = Some([9; 16]);
    mob.attacker = Some(2);
    mob.brain.retaliating = true;
    target(&mut mob, 2);
    forget(&mut mob);
    assert_eq!(mob.brain.prey, None);
    assert_eq!(mob.attacker, None);
    assert!(!mob.brain.retaliating);
    assert_eq!(mob.brain.piglin.angry_at, None);
    assert_eq!(mob.brain.piglin.anger_end, -1);
    assert_eq!(mob.brain.piglin.alert_delay, 0);
    Ok(())
}

#[test]
fn piglin_pickup_preserves_only_acquired_slots_through_save_and_uncredited_death() -> io::Result<()>
{
    let mut mob = Mob::new(1, Kind::Piglin, Default::default(), false)?;
    let mut sword = Item::new("diamond_sword", 1)?;
    sword.set_damage(67)?;
    let chest = Item::new("iron_chestplate", 1)?;
    accept(&mut mob, Pickup::Equip(0), sword.clone(), 1);
    accept(&mut mob, Pickup::Equip(4), chest.clone(), 1);
    mob.plugin_equipment.as_mut().unwrap()[5] = Some(Some(Item::new("golden_helmet", 1)?));
    let mut random = crate::random::XoroshiroRandomSource::new(17);
    for pig in [mob.clone(), Mob::load(2, &mob.save())?] {
        let (drops, xp) = pig.death_drops(&mut random, Default::default(), Some(vec![]))?;
        assert_eq!(drops, [sword.clone(), chest.clone()]);
        assert_eq!(xp, 0);
    }
    Ok(())
}

#[test]
fn universal_refresh_forgets_a_remembered_uuid_on_busy_allies() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &[]);
        let mut source = sim.spawn(Kind::ZombifiedPiglin, [40., 64., 40.], false)?;
        let mut ally = sim.spawn(Kind::ZombifiedPiglin, [42., 64., 40.], false)?;
        for mob in [&mut source, &mut ally] {
            target(mob, 42);
            mob.brain.piglin.angry_at = Some([9; 16]);
        }
        let prior = source.clone();
        sim.universal_anger(&mut source, &decisions);
        source.brain.piglin.alert = true;
        let mut batch = alerts::Batch::default();
        batch.observe(&prior, &source);
        let mut next = HashMap::from([(key, vec![source, ally])]);
        batch.publish(sim, &mut next, &decisions, &|_, _, _| None);
        for mob in &next[&key] {
            assert_eq!(mob.brain.prey, None);
            assert_eq!(mob.brain.piglin.angry_at, None);
            assert!(mob.brain.piglin.anger_end > sim.clock.game_time());
        }
        Ok(())
    })
}

#[test]
fn converted_piglin_keeps_the_preserved_pickup_after_reload() -> io::Result<()> {
    alerts::with_owner(|sim, _, chunks, key| {
        let mut mob = sim.spawn(Kind::Piglin, [40., 64., 40.], false)?;
        let mut sword = Item::new("diamond_sword", 1)?;
        sword.set_damage(37)?;
        accept(&mut mob, Pickup::Equip(0), sword.clone(), 1);
        let mut next = HashMap::new();
        assert!(sim.convert_mob(&mob, chunks, &mut next)?);
        let converted = Mob::load(3, &next[&key][0].save())?;
        assert_eq!(converted.kind, Kind::ZombifiedPiglin);
        let mut rng = crate::random::XoroshiroRandomSource::new(13);
        assert_eq!(
            converted
                .death_drops(&mut rng, Default::default(), Some(vec![]))?
                .0,
            [sword]
        );
        Ok(())
    })
}

#[test]
fn dropped_gear_upgrades_persist_and_return_displaced_items() -> io::Result<()> {
    alerts::ground_test(false, |sim, _, chunks, key, ground| {
        let pos = [40., 64., 40.];
        let mut zombie = sim.spawn(Kind::Zombie, pos, false)?;
        zombie.can_pick_up = true;
        let id = zombie.id;
        sim.state.lock().unwrap().insert(zombie);
        let snapshot = || {
            sim.state.lock().unwrap().by_chunk[&key]
                .iter()
                .find(|m| m.id == id)
                .unwrap()
                .clone()
        };
        for (name, delay, expected) in [
            ("iron_sword", 10, false),
            ("iron_sword", 0, true),
            ("diamond_sword", 0, true),
            ("wooden_sword", 0, false),
            ("diamond_helmet", 0, true),
        ] {
            let stack = Item::new(name, 1)?;
            let mut drops =
                ground.prepare(chunks, ground::Source::Mob(pos), vec![stack.clone()])?;
            drops[0].set_pickup_delay(delay);
            let drop_id = drops[0].id();
            ground.publish(drops);
            let drop = ground.village_items(chunks)[&key]
                .iter()
                .find(|d| d.id() == drop_id)
                .unwrap()
                .clone();
            Pickups::default().collect(sim, chunks, ground)?;
            assert_eq!(!ground.still_present(&drop), expected, "{name}");
            if expected {
                assert_eq!(
                    snapshot().equipped_item(if name.ends_with("helmet") { 5 } else { 0 }),
                    Some(stack)
                );
            }
        }
        let restored = Mob::load(3, &snapshot().save())?;
        assert!(restored.persistent && restored.can_pick_up);
        assert_eq!(restored.armor_stats().armor, 3);
        assert_eq!(
            ground.village_items(chunks)[&key]
                .iter()
                .filter(|d| d.item().unwrap().id == "minecraft:iron_sword")
                .count(),
            2
        );
        let (drops, _) = restored.death_drops(
            &mut crate::random::XoroshiroRandomSource::new(1),
            Default::default(),
            Some(vec![]),
        )?;
        assert_eq!(
            drops,
            [
                Item::new("diamond_sword", 1)?,
                Item::new("diamond_helmet", 1)?
            ]
        );
        let mut skeleton = sim.spawn(Kind::Skeleton, pos, false)?;
        skeleton.can_pick_up = true;
        assert_eq!(
            sim.pickup_action(&skeleton, &Item::new("diamond_sword", 1)?),
            None
        );
        assert_eq!(
            sim.pickup_action(&skeleton, &Item::new("diamond_boots", 1)?),
            Some(Pickup::Equip(2))
        );
        Ok(())
    })
}

#[test]
fn interrupted_admiration_preserves_loved_items_without_paying_for_ingots() -> io::Result<()> {
    alerts::ground_test(true, |sim, live, chunks, key, ground| {
        let players = sim.players.mob_targets();
        let attacker = players.iter().find(|p| p.vulnerable).unwrap().id;
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &players, &[]);
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        let mut goals = illagers::Goals::new(sim, live, &[], &players, &block);
        let mut gold = nether::Pickups::new(chunks, ground, false);
        for (name, full) in [
            ("gold_block", false),
            ("gold_block", true),
            ("golden_helmet", false),
            (INGOT, false),
        ] {
            let mut pig = sim.spawn(Kind::Piglin, [40., 64., 40.], false)?;
            let stack = Item::new(name, 1)?;
            assert_eq!(sim.piglin_pickup(&pig, &stack), Some(Pickup::Admire));
            let mut items =
                ground.prepare(chunks, ground::Source::Mob(pig.pose.pos), vec![stack.clone()])?;
            items[0].set_pickup_delay(0);
            ground.publish(items);
            let items = ground.village_items(chunks);
            let mut pickups = Pickups::default();
            assert!(pickups.wanted(sim, &pig, &items, &block).is_some());
            let item = pickups.0[0].2.clone();
            sim.state.lock().unwrap().insert(pig);
            pickups.collect(sim, chunks, ground)?;
            assert!(!ground.still_present(&item));
            pig = sim.state.lock().unwrap().by_chunk[&key]
                .last()
                .unwrap()
                .clone();
            assert_eq!(pig.offhand().as_ref(), Some(&stack));
            assert_eq!(pig.persistent, name != INGOT);
            if full {
                pig.nether.as_mut().unwrap().inventory = vec![Item::new("stone", 64)?; 8];
            }
            pig.hurt_ticks = 9;
            pig.attacker = Some(attacker);
            let mut drops = Vec::new();
            goals.nether_tick(
                &mut pig, chunks, &decisions, None, &mut gold, ground, &mut drops,
            )?;
            let n = pig.nether.as_ref().unwrap();
            assert!(n.offhand.is_none());
            assert_eq!((n.admiring, n.disabled), (0, 400));
            assert_eq!(drops.len(), usize::from(full));
            if full {
                assert_eq!(drops[0].item(), Some(&stack));
                assert_eq!(n.inventory.len(), 8);
            } else if name == "golden_helmet" {
                assert_eq!(pig.equipped_item(5), Some(stack));
            } else if name == INGOT {
                assert!(n.inventory.is_empty());
            } else {
                let restored = Mob::load(pig.id, &pig.save())?;
                assert!(restored.persistent);
                assert_eq!(restored.nether.unwrap().inventory, [stack]);
            }
        }
        Ok(())
    })
}

#[test]
fn new_player_hit_resets_universal_anger_once_even_outside_target_range() -> io::Result<()> {
    alerts::ground_test_with_anger(true, true, |sim, live, chunks, key, _| {
        let players = sim.players.mob_targets();
        assert_eq!(players.len(), 2);
        let attacker = players[0].id;
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &players, &[]);
        let mut pig = sim.spawn(Kind::ZombifiedPiglin, [40., 114., 40.], false)?;
        let mut busy = sim.spawn(Kind::ZombifiedPiglin, [41., 114., 40.], false)?;
        let far = sim.spawn(Kind::ZombifiedPiglin, [40., 132., 40.], false)?;
        let other = sim.spawn(Kind::Piglin, [41., 114., 40.], false)?;
        for mob in [&mut pig, &mut busy] {
            target(mob, attacker);
            mob.brain.piglin.angry_at = Some([7; 16]);
        }
        pig.attacker = Some(attacker);
        pig.damage_sequence = 1;
        pig.hurt_ticks = 9;
        let prior = pig.clone();
        let block = |_, _, _| sim.registry.default_block_state("minecraft:air");
        assert!(decisions.combat_target(&pig, attacker).is_none());
        assert!(sim.piglin_ai(&mut pig, chunks, &block, &players, &decisions).is_none());
        let mut batch = alerts::Batch::default();
        batch.observe(&prior, &pig);
        let mut next = HashMap::from([(key, vec![busy, far, other])]);
        batch.publish(sim, &mut next, &decisions, &block);
        for mob in [&pig, &next[&key][0]] {
            assert_eq!(mob.brain.prey, None);
            assert_eq!(mob.brain.piglin.angry_at, None);
            assert!(mob.brain.piglin.anger_end > sim.clock.game_time());
            assert_eq!(mob.attacker, None);
        }
        for mob in &next[&key][1..] {
            assert!(mob.brain.piglin.anger_end <= sim.clock.game_time());
        }
        pig.attacker = Some(attacker);
        let end = pig.brain.piglin.anger_end;
        sim.piglin_ai(&mut pig, chunks, &block, &players, &decisions);
        assert!(!pig.brain.piglin.alert);
        assert_eq!(pig.brain.piglin.anger_end, end);
        pig.pose.pos[1] = 64.;
        // Only the other player is in sight when the next search runs.
        for _ in 0..200 {
            if sim.piglin_ai(&mut pig, chunks, &block, &players[1..], &decisions).is_some() {
                break;
            }
        }
        assert_eq!(pig.brain.prey, Some(players[1].id));
        pig.damage_sequence += 1;
        sim.piglin_ai(&mut pig, chunks, &block, &players, &decisions);
        assert!(pig.brain.piglin.alert && pig.brain.prey.is_none());
        Ok(())
    })
}

#[test]
fn ordinary_player_retaliation_keeps_its_target_and_alert_delay() -> io::Result<()> {
    alerts::owner_test(true, |sim, live, chunks, key| {
        let players = sim.players.mob_targets();
        let attacker = players.iter().find(|p| p.vulnerable).unwrap().id;
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &players, &[]);
        let mut pig = sim.spawn(Kind::ZombifiedPiglin, [40., 64., 40.], false)?;
        pig.attacker = Some(attacker);
        pig.damage_sequence = 1;
        pig.hurt_ticks = 9;
        let block = |_, _, _| sim.registry.default_block_state("minecraft:air");
        let selected = sim.piglin_ai(&mut pig, chunks, &block, &players, &decisions);
        assert_eq!(selected.map(|p| p.id), Some(attacker));
        assert_eq!(pig.brain.piglin.angry_at, decisions.target_uuid(attacker));
        let delay = pig.brain.piglin.alert_delay;
        assert!(pig.brain.piglin.alert && (79..=119).contains(&delay));
        sim.piglin_ai(&mut pig, chunks, &block, &players, &decisions);
        assert!(!pig.brain.piglin.alert);
        assert_eq!(pig.brain.piglin.alert_delay, delay - 1);
        Ok(())
    })
}
