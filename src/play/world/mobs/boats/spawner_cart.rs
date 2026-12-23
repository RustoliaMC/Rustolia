//! BaseSpawner state travels with the cart. Placement uses the loaded
//! region's terrain and the same spawn predicates as block spawners.
use super::*;
use crate::mobs::Target;
use crate::nbt::{Compound, Tag};
use crate::play::world::mobs::store::JavaTree;
use crate::play::world::point_light::Light;
use crate::random::{LegacyRandomSource, RandomSource};

const COUNTERS: [(&str, i32); 7] = [
    ("Delay", 20),
    ("MinSpawnDelay", 200),
    ("MaxSpawnDelay", 800),
    ("SpawnCount", 4),
    ("MaxNearbyEntities", 6),
    ("RequiredPlayerRange", 16),
    ("SpawnRange", 4),
];
const PAPER_COUNTERS: [&str; 3] = ["Paper.Delay", "Paper.MinSpawnDelay", "Paper.MaxSpawnDelay"];

pub(in crate::play::world::mobs) fn spawner_fields() -> impl Iterator<Item = &'static str> {
    COUNTERS
        .map(|(key, _)| key)
        .into_iter()
        .chain(PAPER_COUNTERS)
        .chain(["SpawnData", "SpawnPotentials"])
}

#[derive(Clone, Debug)]
pub(super) struct SpawnerCart {
    data: Compound,
    delay: i32,
    min_delay: i32,
    max_delay: i32,
    count: i32,
    max_nearby: i32,
    player_range: i32,
    range: i32,
}

impl Default for SpawnerCart {
    fn default() -> Self {
        Self {
            data: Compound::new(),
            delay: 20,
            min_delay: 200,
            max_delay: 800,
            count: 4,
            max_nearby: 6,
            player_range: 16,
            range: 4,
        }
    }
}

impl SpawnerCart {
    fn from_fields(fields: &mut Compound) -> io::Result<Self> {
        let mut data = Compound::new();
        for key in spawner_fields() {
            if let Some(value) = fields.remove(key) {
                data.insert(key, value);
            }
        }
        let [
            delay,
            min_delay,
            max_delay,
            count,
            max_nearby,
            player_range,
            range,
        ] = COUNTERS.map(|(key, default)| displays::integer(&data, key, default));
        let delay = displays::integer(&data, PAPER_COUNTERS[0], delay?)?;
        let min_delay = displays::integer(&data, PAPER_COUNTERS[1], min_delay?)?;
        let max_delay = displays::integer(&data, PAPER_COUNTERS[2], max_delay?)?;
        let count = count?;
        let max_nearby = max_nearby?;
        let player_range = player_range?;
        let range = range?;
        if min_delay < 0 || max_delay < 0 || count > i32::from(i16::MAX) {
            return Err(invalid("invalid spawner minecart bounds"));
        }
        if let Some(spawn) = data.get("SpawnData") {
            Self::entity(spawn)?;
        }
        if let Some(potentials) = data.get("SpawnPotentials") {
            let Tag::List(potentials) = potentials else {
                return Err(invalid("invalid spawner potentials"));
            };
            let mut total = 0i32;
            for potential in potentials {
                let (weight, _) = Self::potential(potential)?;
                total = total
                    .checked_add(weight)
                    .ok_or_else(|| invalid("spawner weight overflow"))?;
            }
        }
        Ok(Self {
            data,
            delay,
            min_delay,
            max_delay,
            count,
            max_nearby,
            player_range,
            range,
        })
    }

    fn entity(spawn: &Tag) -> io::Result<&Compound> {
        if let Tag::Compound(spawn) = spawn
            && let Some(Tag::Compound(entity)) = spawn.get("entity")
        {
            return Ok(entity);
        }
        Err(invalid("missing spawner entity data"))
    }

    fn potential(potential: &Tag) -> io::Result<(i32, &Tag)> {
        if let Tag::Compound(entry) = potential
            && let Some(data) = entry.get("data")
        {
            Self::entity(data)?;
            let weight = displays::integer(entry, "weight", 1)?;
            if weight >= 0 {
                return Ok((weight, data));
            }
        }
        Err(invalid("invalid spawner potential"))
    }

    fn save(&self, fields: &mut Compound) {
        for (key, value) in self.data.iter() {
            fields.insert(key.clone(), value.clone());
        }
        for (key, default) in COUNTERS {
            if fields.get(key).is_none() {
                fields.insert(key, Tag::Short(default as i16));
            }
        }
        if fields.get("SpawnPotentials").is_none() {
            let mut potentials = Vec::new();
            if let Some(spawn) = self.data.get("SpawnData") {
                let mut entry = Compound::new();
                entry.insert("weight", Tag::Int(1));
                entry.insert("data", spawn.clone());
                potentials.push(Tag::Compound(entry));
            }
            fields.insert("SpawnPotentials", Tag::List(potentials));
        }
    }

    fn set_delay(&mut self, delay: i32) {
        self.delay = delay;
        self.data
            .insert("Delay", Tag::Short(delay.min(i32::from(i16::MAX)) as i16));
        if delay > i32::from(i16::MAX) {
            self.data.insert("Paper.Delay", Tag::Int(delay));
        } else {
            self.data.remove("Paper.Delay");
        }
    }

    fn choose(&mut self, random: &mut impl RandomSource) {
        let Some(Tag::List(potentials)) = self.data.get("SpawnPotentials") else {
            return;
        };
        let entries = || {
            potentials
                .iter()
                .filter_map(|entry| Self::potential(entry).ok())
        };
        let total: i32 = entries().map(|(weight, _)| weight).sum();
        if total != 0 {
            let mut draw = random.next_bounded(total);
            if let Some((_, spawn)) = entries().find(|(weight, _)| {
                draw -= weight;
                draw < 0
            }) {
                self.data.insert("SpawnData", spawn.clone());
            }
        }
    }

    fn reset(&mut self, random: &mut impl RandomSource) {
        let delay = if self.min_delay >= self.max_delay {
            self.min_delay
        } else {
            self.min_delay + random.next_bounded(self.max_delay - self.min_delay)
        };
        self.set_delay(delay);
        self.choose(random);
    }

    fn active(&self, pos: [i32; 3], players: &[Target]) -> bool {
        let radius = f64::from(self.player_range);
        self.count > 0
            && self.max_nearby > 0
            && players.iter().any(|player| {
                radius < 0.
                    || player
                        .pos
                        .into_iter()
                        .zip(pos)
                        .map(|(player, block)| (player - (f64::from(block) + 0.5)).powi(2))
                        .sum::<f64>()
                        < radius * radius
            })
    }

    fn candidate(
        &self,
        entity: &Compound,
        [x, y, z]: [i32; 3],
        random: &mut impl RandomSource,
    ) -> [f64; 3] {
        if let Some(Tag::List(values)) = entity.get("Pos")
            && let [a, b, c] = values.as_slice()
            && let [Ok(x), Ok(y), Ok(z)] = [a, b, c].map(summon::number)
        {
            return [x, y, z];
        }
        let range = f64::from(self.range);
        [
            f64::from(x) + (random.next_double() - random.next_double()) * range + 0.5,
            f64::from(y) + f64::from(random.next_bounded(3)) - 1.,
            f64::from(z) + (random.next_double() - random.next_double()) * range + 0.5,
        ]
    }
}

impl Boat {
    pub(in crate::play) const SPAWNER_CART: &'static str = "minecraft:spawner_minecart";

    pub(in crate::play::world::mobs) fn load_spawner_cart(
        &mut self,
        fields: &mut Compound,
    ) -> io::Result<()> {
        if let Some(spawner) = &mut self.spawner_cart {
            **spawner = SpawnerCart::from_fields(fields)?;
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn save_spawner_cart(&self, fields: &mut Compound) {
        if let Some(spawner) = &self.spawner_cart {
            spawner.save(fields);
        }
    }
}

pub(super) struct Tick<'a> {
    sim: &'a Simulation,
    live: &'a TickWorld,
    terrain: &'a Terrain,
    players: Option<Vec<Target>>,
    random: Option<LegacyRandomSource>,
    light: Option<Box<Light>>,
    pending: Vec<Spawn>,
}

struct Spawn {
    tree: JavaTree,
    uuids: HashSet<[u8; 16]>,
    spawner: [i32; 3],
    name: String,
    body: CollisionBox,
}

impl<'a> Tick<'a> {
    pub(super) fn new(sim: &'a Simulation, live: &'a TickWorld, terrain: &'a Terrain) -> Self {
        Self {
            sim,
            live,
            terrain,
            players: None,
            random: None,
            light: None,
            pending: Vec::new(),
        }
    }

    pub(super) fn step(&mut self, spawner: &mut SpawnerCart, pos: [f64; 3]) -> io::Result<bool> {
        let block = pos.map(|value| value.floor() as i32);
        let players = self
            .players
            .get_or_insert_with(|| self.sim.players.mob_targets());
        if !self.sim.spawners_enabled() || !spawner.active(block, players) {
            return Ok(false);
        }
        if spawner.delay > 0 {
            spawner.set_delay(spawner.delay - 1);
            return Ok(false);
        }
        if self.random.is_none() {
            self.random = Some(LegacyRandomSource::new(
                getrandom::u64().map_err(io::Error::other)? as i64,
            ));
        }
        let random = self.random.as_mut().unwrap();
        let reset = spawner.delay < -1;
        if reset {
            spawner.reset(random);
            if spawner.delay > 0 {
                spawner.set_delay(spawner.delay - 1);
                return Ok(true);
            }
        }
        if spawner.data.get("SpawnData").is_none() {
            spawner.choose(random);
        }
        let data = spawner.data.get("SpawnData");
        let entity = data.map(SpawnerCart::entity).transpose()?;
        let attempt = if let Some((name, entity)) = entity.and_then(|entity| {
            let Tag::String(id) = entity.get("id")? else {
                return None;
            };
            Some((
                crate::commands::stopwatch_id(&id.to_string_lossy())?,
                entity,
            ))
        }) {
            self.attempt(spawner, block, &name, entity, data.unwrap())?
        } else {
            true
        };
        if attempt {
            spawner.reset(self.random.as_mut().unwrap());
        }
        Ok(reset || attempt)
    }

    fn attempt(
        &mut self,
        spawner: &SpawnerCart,
        block: [i32; 3],
        name: &str,
        entity: &Compound,
        data: &Tag,
    ) -> io::Result<bool> {
        let random = self.random.as_mut().unwrap();
        let light = self.light.get_or_insert_with(Default::default);
        let players = self.players.as_deref().unwrap();
        let range = f64::from(spawner.range);
        let bounds = CollisionBox {
            min: block.map(|n| f64::from(n) - range),
            max: block.map(|n| f64::from(n) + 1. + range),
        };
        let Tag::Compound(data) = data else {
            unreachable!("validated SpawnData")
        };
        let kind = Kind::from_id(name);
        if !JavaTree::supports(name) {
            return Ok(true);
        }
        let check_nearby = !self
            .sim
            .reload
            .get(self.sim.spawner.disable_max_nearby_entities_check, |s| {
                s.spawner.disable_max_nearby_entities_check
            });
        let custom = data.get("custom_spawn_rules");
        let equipment = data.get("equipment");
        let mut spawned = false;
        for _ in 0..spawner.count {
            let pos = spawner.candidate(entity, block, random);
            let key = EntityPose {
                pos,
                ..Default::default()
            }
            .chunk();
            if !pos.iter().all(|v| v.is_finite())
                || pos[0].abs().max(pos[2].abs()) >= 30_000_000.
                || !self.live.owns(key)
                || !self.terrain.contains_key(&key)
                || !self
                    .live
                    .tick_readiness(key)
                    .is_some_and(|r| r.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            let dry = if let Some(Tag::Compound(rules)) = custom {
                let dry = if let Some(kind) = kind {
                    let Some(dry) = spawner::checks::shape(self.sim, self.terrain, kind, pos)?
                    else {
                        continue;
                    };
                    dry
                } else {
                    true
                };
                let (sky, block_light) = light.sample(
                    self.terrain,
                    &self.sim.registry,
                    pos.map(|n| n.floor() as i32),
                )?;
                let (day, weather) = self.sim.clock.climate();
                let sky = sky.saturating_sub(crate::mobs::sky_darkening(
                    day,
                    weather.rain,
                    weather.thunder,
                ));
                if !light_allowed(rules.get("sky_light_limit"), sky)?
                    || !light_allowed(rules.get("block_light_limit"), block_light)?
                {
                    continue;
                }
                dry
            } else if let Some(kind) = kind {
                let Some(dry) =
                    spawner::checks::check(self.sim, self.terrain, kind, pos, random, light)?
                else {
                    continue;
                };
                dry
            } else {
                true
            };

            let mut nearby = self
                .pending
                .iter()
                .filter(|spawn| spawn.name == name && bounds.intersects_entity(&spawn.body))
                .count();
            let mut obstructed = false;
            if let Some(kind) = kind {
                let body = kind.body(pos);
                let search = CollisionBox {
                    min: std::array::from_fn(|i| bounds.min[i].min(body.min[i])),
                    max: std::array::from_fn(|i| bounds.max[i].max(body.max[i])),
                };
                let state = self.sim.state.lock().unwrap();
                spawner::visit_nearby(&state, search, |_, group| {
                    for mob in group.iter().filter(|mob| mob.health > 0.) {
                        let other = mob.body(mob.pose.pos);
                        nearby +=
                            usize::from(mob.kind.id() == name && bounds.intersects_entity(&other));
                        obstructed |= body.intersects_entity(&other);
                    }
                });
                obstructed |= self.pending.iter().any(|spawn| {
                    Kind::from_id(&spawn.name).is_some() && body.intersects_entity(&spawn.body)
                }) || players
                    .iter()
                    .any(|player| player.body.intersects_entity(&body));
            } else if check_nearby {
                let mut entities = Vec::new();
                self.sim
                    .plugin_views_in_box(bounds.min, bounds.max, &mut entities);
                nearby += entities.iter().filter(|actor| actor.kind == name).count();
            }
            if check_nearby && nearby >= spawner.max_nearby as usize {
                return Ok(true);
            }
            let yaw = random.next_float() * 360.;
            if !dry || obstructed {
                continue;
            }
            let Ok((mut tree, uuids)) =
                self.sim
                    .load_spawner_cart_tree(name, pos, yaw, entity.clone(), equipment, random)
            else {
                return Ok(true);
            };
            let body = tree.spawner_body();
            if kind.is_none() {
                let height = self.sim.dimension.build_range();
                if body.min[1] < f64::from(height.start)
                    || body.max[1] > f64::from(height.end)
                    || !loaded(self.terrain, body)
                    || !blocks(&self.sim.registry, self.terrain)
                        .obstacles(body)?
                        .is_empty()
                {
                    continue;
                }
            }
            if tree.prepare_spawner(self.sim, || self.terrain[&key].clone())? {
                self.pending.push(Spawn {
                    tree,
                    uuids,
                    spawner: block,
                    name: name.to_owned(),
                    body,
                });
            }
            spawned = true;
        }
        Ok(spawned)
    }
    pub(super) fn publish(self, ground: &ground::Ground) {
        for spawn in self.pending {
            let _publication = self.sim.rewards.write().unwrap();
            if spawn
                .uuids
                .into_iter()
                .any(|id| self.sim.reserved(id) || ground.has_identity(id))
                || spawn.tree.frame_slot().is_some_and(|slot| {
                    self.sim
                        .frames
                        .lock()
                        .unwrap()
                        .get(&slot)
                        .is_some_and(Option::is_some)
                })
            {
                continue;
            }
            spawn.tree.publish_assigned(self.sim);
            drop(_publication);
            self.sim.spawner_success(spawn.spawner);
        }
    }
}

fn light_allowed(tag: Option<&Tag>, light: u8) -> io::Result<bool> {
    let range = match tag {
        None => [0., 15.],
        Some(Tag::List(values)) => {
            let [min, max] = values.as_slice() else {
                return Err(invalid("invalid spawner light range"));
            };
            [summon::number(min)?, summon::number(max)?]
        }
        Some(Tag::Compound(fields)) => [
            f64::from(displays::integer(fields, "min_inclusive", 0)?),
            f64::from(displays::integer(fields, "max_inclusive", 15)?),
        ],
        Some(value) => [summon::number(value)?; 2],
    };
    Ok((range[0]..=range[1]).contains(&f64::from(light)))
}

#[test]
fn spawner_minecart_preserves_weighted_spawn_data_and_changes_only_delay() -> io::Result<()> {
    let mut fields = crate::nbt::snbt::compound(
        r#"{Delay:2s,MinSpawnDelay:5s,MaxSpawnDelay:5s,SpawnCount:1s,MaxNearbyEntities:2s,RequiredPlayerRange:12s,SpawnRange:4s,SpawnData:{entity:{id:"minecraft:pig"}},SpawnPotentials:[{weight:3,data:{entity:{id:"minecraft:cow",Age:-30}}}]}"#,
    ).map_err(io::Error::other)?;
    let expected = fields.clone();
    let mut state = SpawnerCart::from_fields(&mut fields)?;
    assert!(fields.is_empty());
    state.save(&mut fields);
    assert_eq!(fields, expected);
    state.set_delay(1);
    state.save(&mut fields);
    assert_eq!(fields.get("Delay"), Some(&Tag::Short(1)));
    assert_eq!(fields.get("SpawnData"), expected.get("SpawnData"));
    let mut random = LegacyRandomSource::new(42);
    state.reset(&mut random);
    state.save(&mut fields);
    assert_eq!(fields.get("Delay"), Some(&Tag::Short(5)));
    assert_eq!(
        fields.get("SpawnPotentials"),
        expected.get("SpawnPotentials")
    );
    let spawn = SpawnerCart::entity(fields.get("SpawnData").unwrap())?;
    assert_eq!(spawn.get("Age"), Some(&Tag::Int(-30)));
    Ok(())
}
