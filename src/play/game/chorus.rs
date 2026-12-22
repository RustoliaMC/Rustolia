use super::*;
use crate::consumption::chorus::*;
use std::collections::HashMap;

impl Player {
    pub(super) fn eat_chorus(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.random_consumable_teleport(session, 16., true)
    }

    pub(super) fn random_consumable_teleport(
        &mut self,
        session: &mut Session<'_>,
        diameter: f32,
        directional: bool,
    ) -> io::Result<()> {
        let rules = session
            .consumables
            .and_then(|table| table.chorus())
            .ok_or_else(|| invalid("missing chorus rules"))?;
        let registry = session
            .world
            .registry
            .clone()
            .ok_or_else(|| invalid("missing world registry"))?;
        let dimension = session.world.dimension();
        let mut left = 16;
        let mut target = None;
        while left != 0 {
            // The first coordinate triple uses the mounted position, then
            // TeleportRandomlyConsumeEffect calls stopRiding before scanning.
            // A vetoed exit is retried only after a failed trial.
            let first = self.pose.pos;
            self.stop_ride_for_teleport(session, false)?;
            let tries = if self.ride.is_some() { 1 } else { left };
            left -= tries;
            let origin = self.pose.pos;
            let stance = self.geometry();
            let access = session.world.access();
            let registry = registry.clone();
            let border = session.world.border_at(session.level_time.game_time());
            let border_limit = session.world.border.limit;
            let mut random = self.random.clone();
            // LivingEntity.checkPositionAndTeleport suppresses teleport events.
            // The owner's section claim must cover radius 8.
            let test = rules.clone();
            let (random, found) = session.slot.on_owner(&session.world.live, move || {
                let world = access.scheduler();
                let mut approved = HashMap::new();
                let mut snapshots = HashMap::new();
                let target = test.find(
                    Search {
                        registry: &registry,
                        dimension,
                        border,
                        border_limit,
                        diameter,
                    },
                    std::iter::once(first).chain(std::iter::repeat_n(origin, tries - 1)),
                    &mut random,
                    |pos| stance.body(pos),
                    |x, z| {
                        *approved
                            .entry((x, z))
                            .or_insert_with(|| world.owns_teleport_area(ChunkPos::new(x, z)))
                    },
                    |[x, y, z]| {
                        let pos = ChunkPos::new(x >> 4, z >> 4);
                        let chunk = snapshots
                            .entry(pos)
                            .or_insert_with(|| access.owned_chunk(pos))
                            .as_ref()?;
                        registry.block_id(chunk.block(x, y, z)?)
                    },
                );
                (random, target)
            })?;
            self.random = random;
            if let Some(pos) = found {
                // TELEPORT_FLAG_UNMOUNT suppresses cancellation on commit.
                self.stop_ride_for_teleport(session, true)?;
                if self.ride.is_none() {
                    target = Some((origin, pos));
                }
                break;
            }
        }
        if let Some((origin, target)) = target {
            let motion = self.attack.known_movement();
            self.attack.impulse.clear();
            let from = self.pose.into();
            self.begin_teleport(target);
            if self.life.dismount_correction.is_some() {
                self.life.dismount_correction = Some((self.teleport, motion));
            } else {
                session
                    .conn
                    .send(73, &position_with_motion(self.teleport, self.pose, motion))?;
            }
            // Canvas suppresses the cancellable pre-event for random
            // teleports within a region. The completion hook still runs.
            const CONSUMABLE_EFFECT: u8 = 7;
            self.post_teleport(
                session,
                dimension,
                from,
                self.pose.into(),
                TeleportCause::Api(CONSUMABLE_EFFECT),
            )?;
            let mut body = session.slot.id.to_be_bytes().to_vec();
            body.push(TELEPORT);
            session.entity_event(34, &body)?;
            session
                .world
                .player_game_event(session.slot.id, origin, "minecraft:teleport")?;
            let mut seed = [0; 8];
            getrandom::fill(&mut seed).map_err(io::Error::other)?;
            session.entity_event(SOUND, &rules.sound_packet(target, i64::from_le_bytes(seed)))?;
            if directional {
                session.entity_event(
                    LEVEL_EVENT,
                    &particles_packet(
                        origin.map(|c| c.floor() as i32),
                        target.map(|c| c.floor() as i32),
                    ),
                )?;
            }
        }
        Ok(())
    }
}
