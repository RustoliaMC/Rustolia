//! Entity half of DragonRespawnStage. Each blast runs after the terrain
//! work has returned to its owner. The caller holds the arena tickets.
use super::*;
use crate::play::world::farming::blast::BlastSource;
use crate::random::RandomSource;

const FOCUS: [i32; 3] = [0, 128, 0];

impl Simulation {
    pub(in crate::play::world) fn respawn_spikes(&self) -> Option<[[i32; 3]; SLOTS]> {
        let guard = self.spikes.lock().unwrap();
        let state = guard.as_ref()?;
        Some(std::array::from_fn(|i| {
            let [x, z] = SPIKE_CENTERS[i];
            [x, state.heights[i], z]
        }))
    }

    pub(in crate::play::world) fn set_respawn_beams(
        &self,
        ids: &[[u8; 16]],
        target: Option<[i32; 3]>,
    ) {
        // The fight persists the ritual and participants. Beams are derived
        // from the stage and should not dirty the manual entity save.
        let set = |c: &mut Crystal| {
            if ids.contains(&c.uuid) {
                c.beam = target;
            }
        };
        if let Some(state) = self.spikes.lock().unwrap().as_mut() {
            state.live.iter_mut().flatten().for_each(set);
        }
        self.placed_crystals
            .lock()
            .unwrap()
            .entities_mut()
            .for_each(set);
    }

    pub(in crate::play::world) fn restore_spike_crystals(&self, completed: usize) {
        if let Some(state) = self.spikes.lock().unwrap().as_mut() {
            for (i, c) in state.live.iter_mut().enumerate() {
                if let Some(c) = c {
                    c.invulnerable = i < completed;
                    c.beam = c.invulnerable.then_some(FOCUS);
                }
            }
        }
    }

    pub(in crate::play::world) fn reset_spike_crystals(&self) {
        self.restore_spike_crystals(0);
    }

    pub(in crate::play::world) fn respawn_spike(&self, index: usize) -> io::Result<()> {
        let Some([x, z]) = SPIKE_CENTERS.get(index).copied() else {
            return Err(invalid("invalid spike index"));
        };
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let id = self.allocate()?;
        let yaw = reward_random()?.next_float() * 360.;
        let mut guard = self.spikes.lock().unwrap();
        let state = guard
            .as_mut()
            .ok_or_else(|| invalid("inactive End spike layout"))?;
        state.live[index] = Some(Crystal {
            id,
            uuid,
            showing_base: true,
            beam: Some(FOCUS),
            invulnerable: true,
            fire_ticks: 0,
            pose: EntityPose {
                pos: [
                    f64::from(x) + 0.5,
                    f64::from(state.heights[index]),
                    f64::from(z) + 0.5,
                ],
                rotation: [yaw, 0.],
                ..Default::default()
            },
        });
        state.edits[index] = None;
        state.uuids[index] = uuid;
        state.restored |= 1 << index;
        state.destroyed &= !(1 << index);
        Ok(())
    }

    // Never take the mob/ground checkpoint locks before verifying the
    // complete exposure area. damaging_blast samples all nine columns.
    fn ritual_owner(
        &self,
        chunks: &Chunks,
        centers: impl Iterator<Item = ChunkPos>,
    ) -> io::Result<Arc<TickWorld>> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| invalid("End arena owner stopped"))?;
        for key in centers {
            for x in key.x - 1..=key.x + 1 {
                for z in key.z - 1..=key.z + 1 {
                    let p = ChunkPos::new(x, z);
                    if !owner.owns(p) || !chunks.contains_key(&p) {
                        return Err(invalid("missing End explosion column"));
                    }
                }
            }
        }
        Ok(owner)
    }

    pub(in crate::play::world) fn respawn_blast(
        &self,
        [x, y, z]: [i32; 3],
        chunks: &mut Chunks,
        ground: &ground::Ground,
        _flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let owner = self.ritual_owner(chunks, std::iter::once(ChunkPos::new(x >> 4, z >> 4)))?;
        // The 21-cube has just been cleared, so the power-five explosion
        // has no further block targets. It still hits nearby entities.
        let center = [f64::from(x) + 0.5, f64::from(y - 1), f64::from(z) + 0.5];
        self.damaging_blast(chunks, &owner, ground, center, BlastSource::Pillar, 0)
    }

    pub(in crate::play::world) fn consume_crystals(
        &self,
        ids: &[[u8; 16]],
        chunks: &mut Chunks,
        ground: &ground::Ground,
        _flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let current = self.all_crystals();
        let mut participants = Vec::with_capacity(ids.len());
        for id in ids {
            let c = current
                .iter()
                .find(|c| &c.uuid == id)
                .ok_or_else(|| invalid("missing dragon ritual crystal"))?;
            participants.push(*c);
        }
        let owner = self.ritual_owner(chunks, participants.iter().map(|c| c.pose.chunk()))?;
        // Keep the complete participant list. The first explosion reaches
        // the other pedestals, but every participant still produces a burst.
        for c in &participants {
            self.remove_crystal(c.id);
        }
        for c in participants {
            let source = BlastSource::Crystal {
                entity: c.id,
                uuid: c.uuid,
                showing_base: c.showing_base,
                attacker: -1,
                radius: 6.,
                fire: false,
            };
            // ExplosionInteraction.NONE leaves the fountain and egg intact.
            self.damaging_blast(chunks, &owner, ground, c.pose.pos, source, 0)?;
        }
        Ok(())
    }
}
