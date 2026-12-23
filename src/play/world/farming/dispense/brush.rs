//! A brush acts on the first adult armadillo intersecting the target block.
use super::*;
use crate::loot::LiveReward;
use crate::mobs::Kind;
use crate::play::{HitMob, PlateEntity};
use crate::registry::CollisionBox;

const WEAR: u32 = 16;

fn worn(brush: &Item, wear: u32, max_damage: u32) -> io::Result<Option<Item>> {
    let damage = brush.damage().saturating_add(wear);
    if damage >= max_damage {
        return Ok(None);
    }
    let mut brush = brush.clone();
    brush.set_damage(damage)?;
    Ok(Some(brush))
}

impl Device<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn brush(
        &self,
        sim: &mobs::Simulation,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        power: &circuit::Simulation,
        live: &Arc<TickWorld>,
        brush: &Item,
        detached: bool,
    ) -> io::Result<Outcome> {
        let dest = offset(self.pos, self.face);
        let min = dest.map(f64::from);
        let bounds = CollisionBox {
            min,
            max: min.map(|v| v + 1.),
        };
        let snapshot = sim.mob_snapshot(cell(dest));
        let Some(mob) = snapshot.iter().flat_map(|group| group.iter()).find(|mob| {
            let key = mob.pose.chunk();
            mob.kind == Kind::Armadillo
                && mob.health > 0.
                && !mob.baby()
                && live.owns(key)
                && chunks.get(&key).is_some_and(|loaded| {
                    loaded.editable
                        && (!loaded.copied || ground.in_place_java)
                        && loaded.writing.strong_count() == 0
                })
                && bounds.intersects_entity(&mob.body(mob.pose.pos))
        }) else {
            self.effects(chunks, false);
            return Ok(Outcome::Handled);
        };
        let max_damage = crate::menu::metadata(&sim.registry, brush)?.max_damage;
        let allow = sim.dispense_events.as_ref().is_none_or(|callback| {
            matches!(
                callback(DispenseEvent {
                    pos: self.pos,
                    chunk: self.source.clone(),
                    owner: live.clone(),
                    action: DispenseAction::Target {
                        item: brush.clone(),
                        pos: dest
                    },
                }),
                DispenseReply::Allow
            )
        });
        if !allow {
            self.effects(chunks, false);
            return Ok(Outcome::Handled);
        }
        let stage = if detached {
            None
        } else {
            let wear = precipitation::with_level_random(|rng| {
                Ok(crate::enchantments::tool_wear(brush, WEAR, rng))
            })?;
            if wear == 0 {
                None
            } else {
                let mut slots = self.slots.to_vec();
                slots[self.slot] = worn(brush, wear, max_damage)?;
                let mut stage = self.source.clone();
                if !StorageGrid::DISPENSER.write(
                    Arc::make_mut(&mut stage),
                    self.pos,
                    &slots,
                    &sim.registry,
                )? {
                    return Ok(Outcome::Handled);
                }
                Some(stage)
            }
        };
        let drops = ground.prepare(
            chunks,
            ground::Source::Mob(mob.pose.pos),
            sim.reward(
                chunks,
                "minecraft:brush/armadillo",
                LiveReward::Brush {
                    mob,
                    tool: brush,
                    player: None,
                },
            )?,
        )?;
        let key = cell(self.pos);
        let loaded = chunks.get_mut(&key).unwrap();
        if !Arc::ptr_eq(&loaded.chunk.read().unwrap(), self.source)
            || loaded.writing.strong_count() != 0
        {
            return Ok(Outcome::Retry);
        }
        if !ground.dispense_if(drops, || {
            if let Some(stage) = stage {
                loaded.replace(stage);
                sim.dirty.mark(key, loaded);
                loaded.container_changed(self.pos);
            }
            true
        }) {
            return Ok(Outcome::Retry);
        }
        if !mob.silent {
            sim.play_sound("minecraft:entity.armadillo.brush", 6, mob.pose.pos, 1., 1.);
        }
        power.contact_event_at(
            chunks,
            sim,
            mob.pose.pos,
            "minecraft:entity_interact",
            Some(&PlateEntity::Mob(
                mob.id,
                HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
            )),
        );
        self.effects(chunks, true);
        Ok(Outcome::Handled)
    }
}

#[test]
fn brush_wears_in_place_and_breaks_at_its_limit() -> io::Result<()> {
    let mut brush = Item::new(BRUSH, 1)?;
    assert_eq!(worn(&brush, WEAR, 64)?.unwrap().damage(), 16);
    brush.set_damage(48)?;
    assert!(worn(&brush, WEAR, 64)?.is_none());
    Ok(())
}
