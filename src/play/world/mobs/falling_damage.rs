//! FallingBlockEntity.causeFallDamage for a falling block.
//! The caller uses the landing pose before the block bounces or is discarded.
use super::*;

// Weapon hits use the same owner and publication machinery as falling impacts.
#[path = "../../game/attack/mob_hits.rs"]
mod mob_hits;

impl World {
    pub(in crate::play) fn falling_damage_type(block: &str) -> &'static str {
        match block {
            "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil" => {
                "minecraft:falling_anvil"
            }
            "minecraft:pointed_dripstone" => "minecraft:falling_stalactite",
            _ => "minecraft:falling_block",
        }
    }
}

impl Simulation {
    pub(in crate::play::world) fn falling_hit(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        falling: &Falling,
        damage: f32,
    ) -> io::Result<()> {
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let center = falling.pose.chunk();
        if !live.owns(center)
            || !chunks
                .get(&center)
                .is_some_and(|entry| entry.editable && !entry.copied)
        {
            return Ok(());
        }
        let state = self
            .registry
            .block_id(&falling.state)
            .ok_or_else(|| invalid("unregistered falling block state"))?;
        let bounds = falling.body();
        let cause = World::falling_damage_type(&falling.state.name().to_string_lossy());
        let mut impacts = Vec::new();
        self.area_targets(chunks, &live, center, |pos, index, source| {
            if !bounds.intersects_entity(&source.body(source.pose.pos)) {
                return;
            }
            let mut mob = source.clone();
            let [x, _, z] = mob.pose.pos;
            let away = [x - falling.pose.pos[0], z - falling.pose.pos[2]];
            if mob.hurt_by_falling_block(damage, falling.id, cause, |mob| sweep::push(mob, away)) {
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: source.damage_sequence,
                });
            }
        });
        if !impacts.is_empty() {
            let _publication = self.rewards.read().unwrap();
            self.publish_area_impacts(chunks, ground, impacts, false)?;
        }
        self.players.falling_hit(&live, falling, state, damage);
        Ok(())
    }
}

#[test]
fn falling_damage_uses_the_block_type() {
    for (name, expected) in [
        ("minecraft:anvil", "minecraft:falling_anvil"),
        ("minecraft:chipped_anvil", "minecraft:falling_anvil"),
        ("minecraft:damaged_anvil", "minecraft:falling_anvil"),
        (
            "minecraft:pointed_dripstone",
            "minecraft:falling_stalactite",
        ),
        ("minecraft:sand", "minecraft:falling_block"),
    ] {
        assert_eq!(World::falling_damage_type(name), expected);
    }
}
