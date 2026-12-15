//! DriedGhastBlock.spawnGhastling uses the facing of the removed block.
//! The spawn sound follows addFreshEntity even when admission was vetoed.
use super::*;

impl Simulation {
    pub(in crate::play::world) fn hatch_ghastling(
        &self,
        loaded: &Loaded,
        [x, y, z]: [i32; 3],
        yaw: f32,
    ) -> io::Result<()> {
        let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        let pose = EntityPose {
            pos: point,
            rotation: [yaw, 0.],
            ..Default::default()
        };
        let mut mob = self.spawn_at(Kind::HappyGhast, pose, false)?;
        mob.age = -24_000;
        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::Rehydration);
        if self.approve_creature(&mob, events::CreatureSpawnReason::Rehydration, || {
            loaded.chunk.read().unwrap().clone()
        }) {
            self.state.lock().unwrap().insert(mob);
        }
        self.play_sound("minecraft:entity.ghastling.spawn", 4, point, 1., 1.);
        Ok(())
    }
}
