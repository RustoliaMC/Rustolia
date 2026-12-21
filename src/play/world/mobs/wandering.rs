//! WanderingTraderSpawner and the trader's timed actions. The spawner
//! countdown belongs to the Folia region. The departure timer travels
//! with the entity and pauses while a merchant container has a customer.
use super::*;
use crate::level::BuiltinDimension;
use crate::random::RandomSource;

type Point = [f64; 3];
type Pos = [i32; 3];
fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}
fn center([x, y, z]: Pos) -> Point {
    [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]
}

fn threat_radius(kind: Kind) -> Option<f64> {
    Some(match kind {
        Kind::Zombie
        | Kind::Drowned
        | Kind::Husk
        | Kind::ZombieVillager
        | Kind::Vindicator
        | Kind::Vex => 8.,
        Kind::Zoglin => 10.,
        Kind::Evoker | Kind::Illusioner => 12.,
        Kind::Pillager => 15.,
        _ => return None,
    })
}

fn nearest_threat(mob: &Mob, groups: &[(ChunkPos, Arc<Vec<Mob>>)]) -> Option<(Point, f64)> {
    let from = mob.pose.pos;
    let mut closest = f64::INFINITY;
    let mut threat = None;
    for key in grid(mob.pose.chunk()) {
        let Ok(i) = groups.binary_search_by_key(&key, |(pos, _)| *pos) else {
            continue;
        };
        for other in groups[i].1.iter() {
            let Some(radius) = threat_radius(other.kind) else {
                continue;
            };
            if other.health <= 0. || other.invulnerable || (from[1] - other.pose.pos[1]).abs() > 3.
            {
                continue;
            }
            let d = (0..3)
                .map(|i| (from[i] - other.pose.pos[i]).powi(2))
                .sum::<f64>();
            if d > 0. && d <= radius * radius && d < closest {
                closest = d;
                threat = Some(other.pose.pos)
            }
        }
    }

    threat.map(|pos| (pos, closest))
}

impl Mob {
    pub(super) fn trader_expired(&mut self) -> bool {
        if self.kind != Kind::WanderingTrader
            || self.trader.delay <= 0
            || self.villager.trades.customer().is_some()
        {
            return false;
        }
        self.trader.delay -= 1;
        self.trader.delay == 0
    }
}

impl Simulation {
    fn trader_spot(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        [ox, _, oz]: Pos,
        radius: i32,
        rng: &mut impl RandomSource,
    ) -> io::Result<Option<(Pos, Arc<ChunkData>)>> {
        let border = self.border.at(self.clock.game_time());
        let half = border.size * 0.5;
        for _ in 0..10 {
            let x = ox + rng.next_bounded(radius * 2) - radius;
            let z = oz + rng.next_bounded(radius * 2) - radius;
            let cell = ChunkPos::new(x >> 4, z >> 4);
            let Some(loaded) = chunks.get(&cell) else {
                continue;
            };
            if !live.owns(cell)
                || !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || !(border.center_x - half..border.center_x + half).contains(&f64::from(x))
                || !(border.center_z - half..border.center_z + half).contains(&f64::from(z))
            {
                continue;
            }
            let data = loaded.chunk.read().unwrap().clone();
            let y = population::surface_without_leaves(&data, &self.registry, x, z)?;
            let pos = [x, y, z];
            if (-64..320).contains(&y)
                && game::allowed(center(pos))
                && population::valid_ground(&data, &self.registry, "wandering_trader", pos)?
            {
                return Ok(Some((pos, data)));
            }
        }
        Ok(None)
    }

    fn trader_space(&self, chunks: &Chunks, live: &TickWorld, [x, y, z]: Pos) -> bool {
        for bx in x..=x + 1 {
            for bz in z..=z + 1 {
                let cell = key([bx, y, bz]);
                let Some(loaded) = chunks.get(&cell) else {
                    return false;
                };
                if !live.owns(cell)
                    || !loaded.editable
                    || loaded.copied
                    || loaded.writing.strong_count() != 0
                {
                    return false;
                }
                let data = loaded.chunk.read().unwrap();
                for by in y..=y + 2 {
                    if by < 320
                        && data
                            .block(bx, by, bz)
                            .and_then(|s| self.registry.chunk_metadata(s))
                            .is_none_or(|meta| !meta.collision.is_empty())
                    {
                        return false;
                    }
                }
            }
        }
        let [bx, by, bz] = self.biomes.zoomed_cell([x, y, z]);
        chunks.get(&key([bx, by, bz])).is_some_and(|loaded| {
            loaded
                .chunk
                .read()
                .unwrap()
                .biome(bx, by, bz)
                .is_some_and(|id| *id != "minecraft:the_void")
        })
    }

    pub(in crate::play::world) fn tick_trader_spawner(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        if !farming::precipitation::with_level_random(|rng| Ok(self.trader_attempt(chunks, rng)))? {
            return Ok(());
        }
        let players = self.players.spawner_players(live);
        if players.is_empty() {
            self.trader_success(chunks);
            return Ok(());
        }
        let mut rng = reward_random()?;
        let origin = players[rng.next_bounded(players.len() as i32) as usize];
        if rng.next_bounded(10) != 0 {
            return Ok(());
        }
        let reference = village::meeting(chunks, origin).unwrap_or(origin);
        let Some((pos, data)) = self.trader_spot(chunks, live, reference, 48, &mut rng)? else {
            return Ok(());
        };
        if !self.trader_space(chunks, live, pos) {
            return Ok(());
        }
        let mut trader = self.spawn(Kind::WanderingTrader, center(pos), false)?;
        trader.trader.delay = 48_000;
        trader.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
        trader.pose.rotation[0] = rng.next_float() * 360. - 180.;
        if !self.approve_creature(&trader, events::CreatureSpawnReason::Natural, || data) {
            return Ok(());
        }
        trader.trader.target = Some(reference);
        trader.trader.home = Some(reference);
        let mut caravan = Vec::with_capacity(2);
        for _ in 0..2 {
            if let Some((site, data)) = self.trader_spot(chunks, live, pos, 4, &mut rng)? {
                let mut llama = self.spawn_trader_llama(&trader, center(site))?;
                llama.spawn_origin = Some(crate::mobs::SpawnOrigin::Natural);
                if self.approve_creature(&llama, events::CreatureSpawnReason::Natural, || data) {
                    self.play_ambient(&mut llama);
                    caravan.push(llama);
                }
            }
        }
        let mut state = self.state.lock().unwrap();
        state.insert(trader);
        for llama in caravan {
            state.insert(llama);
        }
        drop(state);
        self.trader_success(chunks);
        Ok(())
    }

    fn trader_drink(&self, mob: &mut Mob) -> io::Result<()> {
        if mob.trader.drinking == 0 {
            let invisible = mob
                .effects
                .get(crate::effects::Kind::Invisibility)
                .is_some();
            if self.dimension == BuiltinDimension::Overworld
                && self.clock.is_dark_outside() != invisible
            {
                mob.trader.milk = invisible;
                mob.trader.drinking = 32;
            }
        }
        if mob.trader.drinking == 0 {
            return Ok(());
        }
        mob.trader.drinking -= 1;
        if mob.trader.drinking == 0 {
            let sound = if mob.trader.milk {
                mob.effects.clear();
                "minecraft:entity.wandering_trader.reappeared"
            } else {
                mob.effects.drink(&[crate::brewing::Effect {
                    effect: "minecraft:invisibility".into(),
                    duration: 3600,
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                    instant: false,
                }])?;
                "minecraft:entity.wandering_trader.disappeared"
            };
            self.play_sound(sound, 6, mob.pose.pos, 1., 1.);
        }
        Ok(())
    }

    pub(super) fn trader_goal(
        &self,
        mob: &mut Mob,
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
    ) -> io::Result<Option<(Point, Point)>> {
        self.trader_drink(mob)?;
        if mob.trader.drinking > 0 || mob.villager.trades.customer().is_some() {
            return Ok(None);
        }
        let from = mob.pose.pos;
        let dist = |other: Point| (0..3).map(|i| (from[i] - other[i]).powi(2)).sum::<f64>();
        if let Some((enemy, closest)) = nearest_threat(mob, groups) {
            let point = std::array::from_fn(|i| {
                if i == 1 {
                    from[i]
                } else {
                    from[i] + (from[i] - enemy[i]) * 10. / closest.sqrt()
                }
            });
            mob.villager.ai.speed = 0.5;
            return Ok(Some((point, point)));
        }
        mob.villager.ai.speed = 0.35;
        if mob
            .trader
            .target
            .is_some_and(|p| dist(p.map(|n| f64::from(n) + 0.5)) < 4.)
        {
            mob.trader.target = None;
        }
        let Some(pos) = mob
            .trader
            .target
            .or_else(|| mob.trader.home.filter(|p| dist(center(*p)) > 256.))
        else {
            return Ok(None);
        };
        let target = pos.map(f64::from);
        let scale = (10. / dist(target).sqrt()).min(1.);
        let point = std::array::from_fn(|i| from[i] + (target[i] - from[i]) * scale);
        Ok(Some((point, target)))
    }
}

#[test]
fn wandering_trader_uses_each_avoidance_radius() {
    for kind in [
        Kind::Zombie,
        Kind::ZombieVillager,
        Kind::Husk,
        Kind::Drowned,
        Kind::Vindicator,
        Kind::Vex,
    ] {
        assert_eq!(threat_radius(kind), Some(8.));
    }
    assert_eq!(threat_radius(Kind::Pillager), Some(15.));
    assert_eq!(threat_radius(Kind::Zoglin), Some(10.));
    for kind in [Kind::Evoker, Kind::Illusioner] {
        assert_eq!(threat_radius(kind), Some(12.));
    }
    assert_eq!(threat_radius(Kind::Villager), None);
}

#[test]
fn wandering_trader_spots_raiders_and_zoglins_across_chunk_boundary() -> io::Result<()> {
    let mut trader = Mob::new(1, Kind::WanderingTrader, EntityPose::default(), false)?;
    trader.pose.pos = [15.5, 64., 0.5];
    for kind in [Kind::Pillager, Kind::Evoker, Kind::Vex, Kind::Zoglin] {
        let mut other = Mob::new(2, kind, EntityPose::default(), false)?;
        other.pose.pos = [21.5, 64., 0.5];
        let pos = other.pose.pos;
        let groups = [(other.pose.chunk(), Arc::new(vec![other]))];
        assert_eq!(nearest_threat(&trader, &groups), Some((pos, 36.)));
        trader.pose.pos[0] -= 10.;
        assert!(nearest_threat(&trader, &groups).is_none());
        trader.pose.pos[0] += 10.;
    }
    Ok(())
}
