//! VillageSiege runs outside NaturalSpawner's ordinary cap. The regional
//! origin is retained between attempts; each actual spawn samples anew.
use super::*;
use crate::play::world::level_ticks::Siege;

type Pos = [i32; 3];
type Candidate = (EntityPose, Arc<ChunkData>);

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl Simulation {
    pub(in crate::play::world) fn tick_siege(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        if !self.populate || self.dimension != BuiltinDimension::Overworld {
            return Ok(());
        }
        let (rules, dark, roll) = self.clock.siege_clock();
        if !rules.spawn_mobs {
            return Ok(());
        }
        let mut siege = chunks.siege;
        if siege.active && !live.owns_teleport_area(cell(siege.origin)) {
            siege = Siege::default();
        }
        if !rules.spawn_monsters || dark < 4 {
            siege.active = false;
            siege.setup = false;
        } else if roll {
            siege.active =
                farming::precipitation::with_level_random(|rng| Ok(rng.next_bounded(10) == 0))?;
        }
        let mut spawn = None;
        if siege.active {
            if siege.setup && siege.delay > 0 {
                siege.delay -= 1;
            } else {
                spawn = farming::precipitation::with_level_random(|rng| {
                    siege.advance(self, chunks, live, dark, rng)
                })?;
            }
        }
        chunks.siege = siege;
        if let Some((mob, chunk)) = spawn
            && self.approve_creature(&mob, events::CreatureSpawnReason::VillageInvasion, || chunk)
        {
            self.state.lock().unwrap().insert(mob);
        }
        Ok(())
    }
}

impl Siege {
    fn advance(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        dark: u8,
        rng: &mut impl RandomSource,
    ) -> io::Result<Option<(Mob, Arc<ChunkData>)>> {
        let mut search = if !self.setup {
            let mut selected = None;
            // The first non-spectator in an eligible village consumes the
            // setup pass even when all ten directions miss usable ground.
            for player in sim.players.mob_targets() {
                let center = player.pos.map(|n| n.floor() as i32);
                if !live.owns(cell(center)) {
                    continue;
                }
                let sites = village::occupied_sites(sim, chunks, center);
                if !village::is_village(&sites, center) {
                    continue;
                }
                let mut search = Search::new(sim, chunks, center, sites, 4, dark);
                if habitat::biome(sim, &search.terrain, center)
                    .is_none_or(|b| *b == "minecraft:mushroom_fields")
                {
                    continue;
                }
                let [x, y, z] = center;
                for _ in 0..10 {
                    let (sin, cos) =
                        crate::physics::sin_cos_radians(rng.next_float() * std::f32::consts::TAU);
                    self.origin = [
                        x + (cos * 32.).floor() as i32,
                        y,
                        z + (sin * 32.).floor() as i32,
                    ];
                    if search.find(self.origin, rng)?.is_some() {
                        self.delay = 0;
                        self.remaining = 20;
                        break;
                    }
                }
                selected = Some(search);
                break;
            }
            let Some(search) = selected else {
                return Ok(None);
            };
            self.setup = true;
            search
        } else {
            let sites = village::occupied_sites(sim, chunks, self.origin);
            Search::new(sim, chunks, self.origin, sites, 2, dark)
        };
        if self.delay > 0 {
            self.delay -= 1;
            return Ok(None);
        }
        self.delay = 2;
        if self.remaining == 0 {
            self.active = false;
            return Ok(None);
        }
        self.remaining -= 1;
        let Some((mut pose, chunk)) = search.find(self.origin, rng)? else {
            return Ok(None);
        };
        pose.rotation[0] = rng.next_float() * 360.;
        let mut mob = sim.spawn_at(Kind::Zombie, pose, false)?;
        sim.equip(&mut mob, rng, None);
        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::VillageInvasion);
        Ok(Some((mob, chunk)))
    }
}

struct Search<'a> {
    sim: &'a Simulation,
    terrain: Terrain,
    sites: Vec<Pos>,
    light: point_light::Light,
    dark: u8,
}

impl<'a> Search<'a> {
    // Only regional snapshots. Two chunks cover the eight-block search
    // and fourteen-block light halo. Setup also samples a 32-block ring.
    fn new(
        sim: &'a Simulation,
        chunks: &Chunks,
        center: Pos,
        sites: Vec<Pos>,
        radius: i32,
        dark: u8,
    ) -> Self {
        let center = cell(center);
        let mut terrain = Terrain::new();
        for x in center.x - radius..=center.x + radius {
            for z in center.z - radius..=center.z + radius {
                let key = ChunkPos::new(x, z);
                if let Some(c) = chunks
                    .get(&key)
                    .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
                {
                    terrain.insert(key, c.chunk.read().unwrap().clone());
                }
            }
        }
        Self {
            sim,
            terrain,
            sites,
            light: point_light::Light::default(),
            dark,
        }
    }

    fn find(
        &mut self,
        [cx, _, cz]: Pos,
        rng: &mut impl RandomSource,
    ) -> io::Result<Option<Candidate>> {
        for _ in 0..10 {
            let x = cx + rng.next_bounded(16) - 8;
            let z = cz + rng.next_bounded(16) - 8;
            let Some(chunk) = self.terrain.get(&cell([x, 0, z])) else {
                continue;
            };
            let y = surface(chunk, self.sim, x, z)?;
            let point = [x, y, z];
            if !village::is_village(&self.sites, point) {
                continue;
            }
            // EVENT checks sky, block light, then the local light test,
            // followed by BlockState.isValidSpawn on the surface below.
            let registry = &self.sim.registry;
            if self
                .sim
                .monster_light(&self.terrain, &mut self.light, point, rng, || self.dark)?
                .is_none()
                || !population::valid_ground(chunk, registry, "zombie", point)?
            {
                continue;
            }
            let pos = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
            if game::allowed(pos) {
                return Ok(Some((
                    EntityPose {
                        pos,
                        ..Default::default()
                    },
                    chunk.clone(),
                )));
            }
        }
        Ok(None)
    }
}
