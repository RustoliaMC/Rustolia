//! FallingBlockEntity.causeFallDamage for a falling block.
//! The caller uses the landing pose before the block bounces or is discarded.
use super::*;

// Weapon hits use the same owner and publication machinery as falling impacts.
#[path = "../../game/attack/mob_hits.rs"]
mod mob_hits;

impl Loaded {
    pub(super) fn mob_damage(
        &self,
        entity: [u8; 16],
        amount: f32,
        cause: &str,
        attacker: Option<[u8; 16]>,
        projectile: Option<([u8; 16], &str)>,
    ) -> Option<f32> {
        let Some(events) = &self.events else {
            return Some(amount);
        };
        let Some(handler) = &events.damage else {
            return Some(amount);
        };
        handler(MobDamageEvent {
            world: events.world,
            entity,
            amount,
            cause: cause.to_owned(),
            attacker,
            projectile: projectile.map(|(id, _)| id),
            projectile_kind: projectile.map(|(_, kind)| kind.to_owned()),
        })
        .filter(|value| value.is_finite() && *value >= 0.)
    }
}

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
            let Some(damage) = chunks[&pos].mob_damage(
                source.uuid,
                damage,
                cause,
                None,
                Some((falling.uuid, "minecraft:falling_block")),
            ) else {
                return;
            };
            let mut mob = source.clone();
            let [x, _, z] = mob.pose.pos;
            let away = [x - falling.pose.pos[0], z - falling.pose.pos[2]];
            if mob.hurt_by_falling_block(&self.registry, damage, falling.id, cause, |mob| {
                sweep::push(mob, away)
            }) {
                mob.record_direct(falling.id, "minecraft:falling_block", falling.pose.pos);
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
            self.publish_area_impacts(chunks, ground, impacts)?;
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

#[test]
fn owner_validates_damage_edits_and_falling_source() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let settings = PlaySettings {
        mob_damage_events: Some(Arc::new(|event| {
            assert_eq!(event.entity, [1; 16]);
            assert_eq!(event.projectile, Some([2; 16]));
            assert_eq!(
                event.projectile_kind.as_deref(),
                Some("minecraft:falling_block")
            );
            assert!(event.attacker.is_none());
            match event.amount as u32 {
                1 => None,
                2 => Some(f32::INFINITY),
                3 => Some(-1.),
                4 => Some(0.),
                _ => Some(event.amount / 2.),
            }
        })),
        ..PlaySettings::default()
    };
    let (world, executor) = World::configured(root.path(), &settings)?;
    let (view, _) = world.watch(CENTER)?;
    let amounts = world.call(CENTER, |chunks| {
        [1., 2., 3., 4., 5.].map(|damage| {
            chunks[&CENTER].mob_damage(
                [1; 16],
                damage,
                "minecraft:falling_anvil",
                None,
                Some(([2; 16], "minecraft:falling_block")),
            )
        })
    })?;
    assert_eq!(amounts, [None, None, None, Some(0.), Some(2.5)]);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
