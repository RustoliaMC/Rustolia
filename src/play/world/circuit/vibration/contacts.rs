//! Movement emission is sampled from committed owner snapshots. Never call
//! a listener while holding the player roster or mob state lock.
use super::*;

#[derive(Default)]
pub(in crate::play::world) struct Movement {
    tracks: HashMap<i32, Track>,
}

struct Track {
    last: Point,
    moved: f32,
    next_step: f32,
    falling: bool,
    seen: bool,
}

impl Simulation {
    pub(super) fn contacts(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        listeners: &[ChunkPos],
        actors: &[Arc<Vec<crate::mobs::Mob>>],
    ) {
        let report = sim.game_events.is_some() || self.debug.games_enabled();
        if listeners.is_empty() && !report {
            chunks.sensor_motion = None;
            return;
        }
        let mut movement = chunks.sensor_motion.take().unwrap_or_default();
        for t in movement.tracks.values_mut() {
            t.seen = false;
        }
        for (id, uuid, pose, sneak) in sim.players.vibration_players() {
            let key = chunk(block(pose.pos));
            if (report
                || listeners
                    .iter()
                    .any(|p| key.x.abs_diff(p.x) <= 1 && key.z.abs_diff(p.z) <= 1))
                && live.owns(key)
                && sim.players.shot_player(id, live) == Some(uuid)
            {
                let source = Source {
                    entity: Some(PlateEntity::Player(id)),
                    id: Some(uuid),
                    player: Some(id),
                    sneak,
                    ..Source::default()
                };
                self.motion(
                    chunks,
                    sim,
                    &mut movement,
                    id,
                    pose.pos,
                    pose.grounded,
                    source,
                );
            }
        }
        for group in actors {
            for mob in group.iter() {
                if mob.health <= 0.
                    || mob.kind.id() == "minecraft:warden"
                    || !live.owns(mob.pose.chunk())
                {
                    continue;
                }
                let subject = crate::play::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                };
                let source = Source {
                    entity: Some(PlateEntity::Mob(mob.id, subject)),
                    id: Some(mob.uuid),
                    ..Source::default()
                };
                self.motion(
                    chunks,
                    sim,
                    &mut movement,
                    mob.id,
                    mob.pose.pos,
                    mob.pose.grounded,
                    source,
                );
            }
        }
        movement.tracks.retain(|_, m| m.seen);
        chunks.sensor_motion = Some(movement);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    fn motion(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        movement: &mut Movement,
        id: i32,
        pos: Point,
        grounded: bool,
        mut source: Source,
    ) {
        let t = movement.tracks.entry(id).or_insert(Track {
            last: pos,
            moved: 0.,
            next_step: 1.,
            falling: false,
            seen: true,
        });
        t.seen = true;
        let last = std::mem::replace(&mut t.last, pos);
        let dx = pos[0] - last[0];
        let dy = pos[1] - last[1];
        let dz = pos[2] - last[2];
        // Teleports and owner changes are not walking displacement.
        if dx * dx + dy * dy + dz * dz > 100. {
            t.falling = false;
            return;
        }
        let under = block([pos[0], pos[1] - 1e-5, pos[2]]);
        let key = chunk(under);
        let Some(loaded) = chunks.get(&key) else {
            return;
        };
        let on_sensor = grounded
            && loaded
                .circuit
                .sensors
                .as_deref()
                .is_some_and(|s| s.iter().any(|s| s.pos == under));
        if !on_sensor && last == pos && (!grounded || !t.falling) {
            return;
        }
        let Some(state) = self
            .read(chunks, under)
            .and_then(|id| self.registry.block_state(id))
        else {
            return;
        };
        let name = state.name.as_str();
        if on_sensor && self.sensor_writable(loaded) && self.listens(chunks, under, name, 1) {
            self.step_on(chunks, sim, under, pos, &source);
        }
        let climb = matches!(
            name,
            "minecraft:ladder"
                | "minecraft:vine"
                | "minecraft:scaffolding"
                | "minecraft:powder_snow"
                | "minecraft:weeping_vines"
                | "minecraft:twisting_vines"
                | "minecraft:weeping_vines_plant"
                | "minecraft:twisting_vines_plant"
                | "minecraft:cave_vines"
                | "minecraft:cave_vines_plant"
        );
        let len = (dx * dx + dz * dz + if climb { dy * dy } else { 0. }).sqrt();
        t.moved += (len * f64::from(0.6f32)) as f32;
        // Player landings emit on the movement path after EntityLandEvent.
        if dy < 0. && !climb && source.player.is_none() {
            t.falling = true
        }
        let water = matches!(name, "minecraft:water" | "minecraft:bubble_column");
        let land = grounded && t.falling;
        if water || climb || grounded {
            t.falling = false
        }
        if !land && t.moved <= t.next_step {
            return;
        }
        if matches!(
            name,
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        ) {
            return;
        }
        source.dampened = chunks[&key]
            .chunk
            .read()
            .unwrap()
            .block(under[0], under[1], under[2])
            .is_some_and(dampens);
        if t.moved > t.next_step && (grounded || climb || water || source.sneak && dy == 0.) {
            t.next_step = t.moved.floor() + 1.;
            self.emit(
                chunks,
                sim,
                pos,
                if water {
                    "minecraft:swim"
                } else {
                    "minecraft:step"
                },
                source.clone(),
            );
        }
        if land {
            self.emit(chunks, sim, pos, "minecraft:hit_ground", source);
        }
    }

    /// Direct pressure bypasses normal sneak, ray and game-event screening.
    fn step_on(
        &self,
        chunks: &mut Chunks,
        sim: &mobs::Simulation,
        pos: Pos,
        origin: Point,
        source: &Source,
    ) {
        let key = chunk(pos);
        let loaded = &chunks[&key];
        let Some(i) = loaded
            .circuit
            .sensors
            .as_deref()
            .and_then(|s| s.iter().position(|s| s.pos == pos))
        else {
            return;
        };
        if let Some(hook) = &sim.plate_events {
            let (Some(owner), Some(entity)) = (self.owner.upgrade(), source.entity.clone()) else {
                return;
            };
            let snapshot = loaded.chunk.read().unwrap().clone();
            if !hook(crate::play::PlateEvent {
                pos,
                chunk: snapshot,
                owner,
                inside: false,
                entity,
            }) {
                return;
            }
        }
        self.propose(
            chunks,
            key,
            i,
            sim.clock.game_time(),
            Vibration {
                event: "minecraft:step",
                distance: distance(center(pos), origin),
                origin,
                source: source.id,
                projectile_owner: None,
            },
        );
    }
}
