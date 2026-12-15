//! Shared mechanics used by mob construction and saved entity records.
#![forbid(unsafe_code)]

use super::{Kind, Mob};
use crate::auxiliary::{EntityPose, EntityRecord};
use crate::entity_ai_behaviors::{IntRange, Random};
use crate::entity_core::EntityTypeIds;
use crate::nbt::Compound;
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;

impl EntityRecord {
    /// Prepare a mob record with the same defaults as an in-world spawn.
    /// The caller supplies the UUID and owns insertion into the destination chunk.
    pub fn create_mob(
        entity_type: EntityTypeIds,
        uuid: [u8; 16],
        pose: EntityPose,
        persistent: bool,
    ) -> io::Result<Compound> {
        let kind = Kind::from_entity_type(entity_type).ok_or_else(|| invalid("unsupported mob"))?;
        if uuid[6] >> 4 != 4 || uuid[8] >> 6 != 2 {
            return Err(invalid("invalid mob UUID"));
        }
        pose.validate()?;
        Ok(Mob::initialize(1, uuid, kind, pose, persistent).save())
    }

    /// Resolve the melee damage of a saved mob using its active effects,
    /// attributes and equipment, as the live mob simulation does.
    pub fn mob_attack_damage(record: &Compound) -> io::Result<f32> {
        Ok(Mob::load(1, record)?.melee_damage())
    }
}

pub(super) fn chicken_egg_delay(random: &mut impl RandomSource) -> i32 {
    // IntRange supplies the inclusive bounds, while draws stay on the mob's
    // existing legacy stream.
    struct BehaviorRandom<'a, R>(&'a mut R);

    impl<R: RandomSource> Random for BehaviorRandom<'_, R> {
        fn next_u64(&mut self) -> u64 {
            self.0.next_long() as u64
        }

        fn below(&mut self, bound: u64) -> u64 {
            self.0.next_bounded(bound as i32) as u64
        }
    }

    const DELAY: IntRange = IntRange::new(6000, 11999).unwrap();
    DELAY.sample(&mut BehaviorRandom(random))
}
