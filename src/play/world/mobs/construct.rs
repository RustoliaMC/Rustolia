use super::*;

impl Simulation {
    pub(in crate::play::world) fn new_construct(
        &self,
        blocks: &[[i32; 3]],
        chunks: HashMap<ChunkPos, Arc<ChunkData>>,
        owner: Arc<crate::scheduler::TickWorld>,
        wither_yaw: Option<f32>,
    ) -> io::Result<Option<Mob>> {
        // A copper golem spawns at the pumpkin. Other constructs spawn
        // at the foot of the pattern, even when constructed sideways.
        let (kind, foot, reason) = match (blocks.len(), wither_yaw) {
            (2, None) => (
                Kind::CopperGolem,
                0,
                events::CreatureSpawnReason::BuildCopperGolem,
            ),
            (3, None) => (
                Kind::SnowGolem,
                2,
                events::CreatureSpawnReason::BuildSnowman,
            ),
            (9, None) => (
                Kind::IronGolem,
                5,
                events::CreatureSpawnReason::BuildIronGolem,
            ),
            (9, Some(_)) => (Kind::Wither, 5, events::CreatureSpawnReason::BuildWither),
            _ => return Ok(None),
        };
        let [x, y, z] = blocks[foot].map(f64::from);
        let elevation = if wither_yaw.is_some() { 0.55 } else { 0.05 };
        let mut mob = self.spawn_at(
            kind,
            EntityPose {
                pos: [x + 0.5, y + elevation, z + 0.5],
                rotation: [wither_yaw.unwrap_or(0.), 0.],
                ..Default::default()
            },
            false,
        )?;
        if let Some(wither) = mob.wither.as_mut() {
            wither.invulnerable = 220;
            mob.health = 100.;
        }
        mob.golem.player_created = kind == Kind::IronGolem;
        let Some(origin) = chunks.get(&mob.pose.chunk()).cloned() else {
            return Ok(None);
        };
        if let Some(hook) = &self.golem_events
            && !hook(events::GolemEvent {
                entity: mob.id,
                mob: events::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                blocks: blocks.to_vec(),
                chunks,
                owner,
            })
        {
            return Ok(None);
        }
        Ok(self
            .approve_creature(&mob, reason, || origin)
            .then_some(mob))
    }
}
