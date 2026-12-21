//! BreedGoal runs on the selector cadence. A goal may follow an animal
//! across a chunk boundary, but never holds a reference past this owner tick.
use super::*;
use crate::random::RandomSource;

type Point = [f64; 3];
type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

impl Simulation {
    fn breed_child(
        &self,
        parent: &Mob,
        partner: &Mob,
        chunk: &ChunkData,
        rng: &mut impl RandomSource,
    ) -> io::Result<Mob> {
        if !matches!(parent.kind, Kind::Cow | Kind::Pig) {
            return self.offspring(parent, partner, chunk, rng);
        }

        // Like Chicken.getBreedOffspring, cows and pigs use one parent draw
        // and retain the classic sound from construction.
        let mut child = self.spawn(parent.kind, parent.pose.pos, false)?;
        child.age = child.kind.baby_start_age();
        child.land_variant = if rng.next_boolean() { parent } else { partner }.land_variant;
        Ok(child)
    }

    fn breeder(
        &self,
        parent: &Mob,
        partner: &Mob,
    ) -> Option<([u8; 16], crate::entity::EntityHandle)> {
        [parent.love_cause, partner.love_cause]
            .into_iter()
            .flatten()
            .find_map(|uuid| {
                let player = self.players.get(uuid)?;
                (!player.is_retired() && player.attached_chunk().is_some())
                    .then_some((uuid, player))
            })
    }

    pub(super) fn breed_event(
        &self,
        terrain: &Terrain,
        parent: &Mob,
        partner: &Mob,
        child: &Mob,
        value: i32,
    ) -> Option<i32> {
        self.offspring_event(terrain, parent, partner, Some(child), value)
    }

    fn offspring_event(
        &self,
        terrain: &Terrain,
        parent: &Mob,
        partner: &Mob,
        child: Option<&Mob>,
        value: i32,
    ) -> Option<i32> {
        if (child.is_some() && self.breed_events.is_none())
            || (child.is_none() && self.fertilize_events.is_none())
        {
            return Some(value);
        }
        let owner = self.owner.upgrade()?;
        let mut chunks = HashMap::new();
        for pos in [parent.pose.chunk(), partner.pose.chunk()] {
            if !owner.owns(pos) {
                return None;
            }
            chunks.insert(pos, terrain.get(&pos)?.clone());
        }
        let snapshot = |mob: &Mob| events::HitMob {
            uuid: mob.uuid,
            kind: mob.kind.id(),
            health: mob.health,
            pose: mob.pose,
        };
        let Some(child) = child else {
            let handler = self.fertilize_events.as_ref()?;
            return handler(events::FertilizeEvent {
                parent: snapshot(parent),
                partner: snapshot(partner),
                parent_id: parent.id,
                partner_id: partner.id,
                breeder: self.breeder(parent, partner).map(|(uuid, _)| uuid),
                food: parent.brain.breed_item.as_deref().cloned(),
                experience: value,
                chunks,
                owner,
            });
        };
        let handler = self.breed_events.as_ref()?;
        handler(events::BreedEvent {
            parent: snapshot(parent),
            partner: snapshot(partner),
            child: snapshot(child),
            parent_id: parent.id,
            partner_id: partner.id,
            child_id: child.id,
            breeder: self.breeder(parent, partner).map(|(uuid, _)| uuid),
            food: parent.brain.breed_item.as_deref().cloned(),
            experience: value,
            chunks,
            owner,
        })
    }
}

#[derive(Default)]
pub(super) struct Mates<'a> {
    candidates: nearby::Cells<(&'a Mob, usize)>,
    by_id: HashMap<i32, &'a Mob>,
    ready: Vec<(i32, i32)>,
}

fn distance(a: &Mob, b: &Mob) -> f64 {
    (0..3)
        .map(|i| (a.pose.pos[i] - b.pose.pos[i]).powi(2))
        .sum()
}

fn eligible(mob: &Mob) -> bool {
    mob.in_love > 0
        && mob.health > 0.
        && mob.age == 0
        && mob
            .panda
            .as_ref()
            .is_none_or(|p| !p.blocked() && p.nearby_bamboo)
        && !mob.turtle.as_ref().is_some_and(|t| t.has_egg)
        && mob.brain.panic == 0
        && (mob.kind != Kind::Cat || mob.wolf.owner.is_some())
        && mob.kind != Kind::ZombieNautilus
        && !mob.kind.undead_horse()
        && mob.kind != Kind::CamelHusk
        && (mob.kind != Kind::Wolf || (mob.wolf.owner.is_some() && !mob.wolf.seated))
        && (!mob.kind.horse_family()
            || (mob.kind != Kind::Mule
                && mob.horse.tamed
                && mob.health >= mob.max_health()
                && mob.passenger().is_none()))
}

impl<'a> Mates<'a> {
    pub(super) fn collect(groups: &'a [(ChunkPos, Arc<Vec<Mob>>)], live: &TickWorld) -> Self {
        let mut mates = Self::default();
        for (pos, group) in groups {
            if !live
                .tick_readiness(*pos)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for (index, mob) in group.iter().enumerate().filter(|(_, m)| eligible(m)) {
                mates.by_id.insert(mob.id, mob);
                mates.candidates.insert(mob.pose.pos, (mob, index));
            }
        }
        mates
    }

    fn nearest(&self, mob: &Mob) -> Option<&'a Mob> {
        self.candidates
            .around(mob.pose.pos, 8.)
            .filter_map(|&(other, index)| {
                if other.id == mob.id
                    || (other.kind != mob.kind
                        && !(mob.kind.llama() && other.kind.llama())
                        && !matches!(
                            (other.kind, mob.kind),
                            (Kind::Horse, Kind::Donkey) | (Kind::Donkey, Kind::Horse)
                        ))
                {
                    return None;
                }
                let d = distance(mob, other);
                let key = other.pose.chunk();
                (d <= 64.).then_some((d, (key.z, key.x, index), other))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, _, other)| other)
    }

    pub(super) fn approach(&mut self, mob: &mut Mob) -> Option<(Point, Point)> {
        if !eligible(mob) {
            clear(mob);
            return None;
        }
        // Mob.tickServerAiStep ticks BreedGoal on full selector ticks.
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return None;
        }
        let current = mob.brain.mate.and_then(|id| self.by_id.get(&id).copied());
        let partner = if let Some(other) = current
            && mob.brain.love_ticks < 60
        {
            other
        } else {
            clear(mob);
            self.nearest(mob)?
        };
        mob.brain.mate = Some(partner.id);
        mob.brain.love_ticks += 1;
        // adjustedTickDelay(60) halves the first deadline. The continuation
        // test uses 60 directly, leaving another 30 attempts to get close.
        if mob.brain.love_ticks >= 30 && distance(mob, partner) < 9. {
            self.ready.push((mob.id, partner.id));
        }
        Some((partner.pose.pos, partner.eyes()))
    }

    /// Resolve in owner order against both post-movement records. A second
    /// goal targeting either parent sees the cooldown, including when the
    /// parents swapped chunks during travel.
    pub(super) fn finish(
        self,
        sim: &Simulation,
        groups: &mut HashMap<ChunkPos, Vec<Mob>>,
        terrain: &Terrain,
        live: &TickWorld,
    ) -> io::Result<Vec<ground::BreedingReward>> {
        let mut rewards = Vec::new();
        if self.ready.is_empty() {
            return Ok(rewards);
        }
        let locations: HashMap<_, _> = groups
            .iter()
            .flat_map(|(&cell, mobs)| {
                mobs.iter()
                    .enumerate()
                    .filter(|(_, m)| eligible(m))
                    .map(move |(i, m)| (m.id, (cell, i)))
            })
            .collect();
        for (first, second) in self.ready {
            let (Some(&(a, i)), Some(&(b, j))) = (locations.get(&first), locations.get(&second))
            else {
                continue;
            };
            let parent = &groups[&a][i];
            let partner = &groups[&b][j];
            if !eligible(parent) || !eligible(partner) {
                continue;
            }
            let Some(chunk) = terrain.get(&a) else {
                continue;
            };
            let mut rng = parent.brain.rng();
            let child = if matches!(parent.kind, Kind::Frog | Kind::Turtle) {
                None
            } else {
                Some(sim.breed_child(parent, partner, chunk, &mut rng)?)
            };
            let default_xp = rng.next_bounded(7) + 1;
            let Some(value) =
                sim.offspring_event(terrain, parent, partner, child.as_ref(), default_xp)
            else {
                // A cancelled breed advances the parent's stream and resets
                // both love timers, without the successful 6000-tick cooldown.
                groups.get_mut(&a).unwrap()[i].brain.random = rng.state().seed;
                for (cell, index) in [(a, i), (b, j)] {
                    let animal = &mut groups.get_mut(&cell).unwrap()[index];
                    animal.reset_love();
                    clear(animal);
                }
                continue;
            };
            // finalizeSpawnChildFromBreeding resolves the love cause again.
            // Canvas limits stat credit to a player on this owner. An orb
            // can retain an online trigger even outside the current region.
            let breeder = sim.breeder(parent, partner);
            if let Some((uuid, player)) = &breeder
                && player.attached_chunk().is_some_and(|pos| live.owns(pos))
                && let Ok(id) = i32::try_from(player.id())
            {
                sim.players
                    .credit_breeding(id, *uuid, child.as_ref().unwrap_or(parent).kind.id());
            }
            if value > 0 && sim.clock.rules().mob_drops {
                rewards.push(ground::BreedingReward {
                    pos: parent.pose.pos,
                    value,
                    child: child.as_ref().unwrap_or(parent).uuid,
                    breeder: breeder.map(|(uuid, _)| uuid),
                });
            }
            let parent = &mut groups.get_mut(&a).unwrap()[i];
            parent.brain.random = rng.state().seed;
            if let Some(turtle) = &mut parent.turtle {
                turtle.has_egg = true;
            } else {
                parent.brain.heart_sequence = parent.brain.heart_sequence.wrapping_add(1);
            }
            if let Some(frog) = &mut parent.frog {
                frog.pregnant = true;
            }
            cooldown(parent);
            cooldown(&mut groups.get_mut(&b).unwrap()[j]);
            // A later CreatureSpawnEvent veto affects only the child.
            if let Some(child) = child
                && sim.approve_creature(&child, events::CreatureSpawnReason::Breeding, || {
                    chunk.clone()
                })
            {
                groups.get_mut(&a).unwrap().push(child);
            }
        }
        Ok(rewards)
    }
}

fn clear(mob: &mut Mob) {
    if mob.brain.mate.take().is_some() {
        mob.brain.love_ticks = 0;
        mob.brain.look_target = None;
        mob.brain.path.clear();
        mob.brain.target = None;
    }
}

fn cooldown(mob: &mut Mob) {
    mob.age = 6000;
    mob.reset_love();
    clear(mob);
}

#[cfg(test)]
mod strider;

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn bred_farm_animals_inherit_temperature_and_start_with_classic_sound() -> io::Result<()> {
    use super::wool::with_farm_simulation;
    use crate::mobs::ChickenVariant;
    use crate::random::LegacyRandomSource;

    with_farm_simulation(|sim| {
        let chunk = ChunkData::new_flat(ChunkPos::new(0, 0), 0, 8, &[], "minecraft:plains")
            .map_err(io::Error::other)?;
        for (kind, sound) in [
            (Kind::Cow, "minecraft:moody"),
            (Kind::Pig, "minecraft:mini"),
            (Kind::Chicken, "minecraft:picky"),
        ] {
            let mut warm = sim.spawn(kind, [8., 64., 8.], false)?;
            let mut cold = sim.spawn(kind, [9., 64., 8.], false)?;
            warm.land_variant = ChickenVariant::Warm;
            warm.chicken_variant = ChickenVariant::Warm;
            cold.land_variant = ChickenVariant::Cold;
            cold.chicken_variant = ChickenVariant::Cold;
            warm.sound_variant = sound;
            cold.sound_variant = sound;

            for (seed, expected) in [(0, ChickenVariant::Warm), (4096, ChickenVariant::Cold)] {
                let mut random = LegacyRandomSource::new(seed);
                let mut reference = LegacyRandomSource::new(seed);
                reference.next_boolean();
                let child = sim.breed_child(&warm, &cold, &chunk, &mut random)?;
                assert_eq!(random.state().seed, reference.state().seed);
                assert_eq!(child.kind, kind);
                assert!(child.baby());
                let variant = if kind == Kind::Chicken {
                    child.chicken_variant
                } else {
                    child.land_variant
                };
                assert_eq!(variant, expected);
                assert_eq!(child.sound_variant, "minecraft:classic");
            }
        }
        Ok(())
    })
}
