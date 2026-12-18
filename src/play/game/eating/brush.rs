//! BrushItem uses the current collider ray on every tick, even in water.
//! The clicked position in UseItemOn does not pin a target for the stroke.
use super::*;
use crate::targeting::{Hit as BrushHit, clip_entity, clip_path, view_vector};

impl Player {
    fn brush_hit(&self, session: &Session<'_>) -> Option<BrushHit> {
        let mut from = self.pose.pos;
        from[1] += self.geometry().eye();
        let reach = self.block_range();
        let direction = view_vector(self.pose.rotation);
        let end = std::array::from_fn(|i| from[i] + reach * direction[i]);
        let hit = clip_path(session.registry, from, end, |pos| {
            session.registry.block_id(&session.view.block(pos)?)
        })??;
        let border = session.world.border_at(session.level_time.game_time());
        let [x, _, z] = hit.pos;
        if (f64::from(x) - border.center_x).abs() >= border.size * 0.5
            || (f64::from(z) - border.center_z).abs() >= border.size * 0.5
            || session.spawn_protected(hit.pos)
        {
            return None;
        }
        // ProjectileUtil clips to the first block before testing pickable
        // entities, with zero projectile margin for this interaction.
        let nearer = |body| clip_entity(from, hit.location, body).is_some();
        let center = self.pose.chunk();
        if session.slot.rocket_contacts().into_iter().any(nearer)
            || session.world.mob_snapshot(center).iter().any(|group| {
                group
                    .iter()
                    .any(|m| m.health > 0. && nearer(m.body(m.pose.pos)))
            })
            || session
                .world
                .boat_snapshot(center)
                .iter()
                .any(|b| nearer(b.body()))
        {
            return None;
        }
        Some(hit)
    }

    pub(in crate::play::game) fn begin_brush(
        &mut self,
        session: &mut Session<'_>,
        hand: u32,
    ) -> io::Result<bool> {
        let hand = if hand == 0 { Hand::Main } else { Hand::Off };
        let slot = self.hand_slot(hand);
        if self.waiting
            || self.dead()
            || self.life.active.is_some()
            || self.has_transient_items()
            || (session.world.copied() && !session.world.in_place_java())
            || self.abilities.mode == GameMode::Spectator
            || self.inventory[slot].as_ref().is_none_or(|s| {
                s.id != "minecraft:brush"
                    || s.count != 1
                    || crate::menu::metadata(session.registry, s).is_err()
            })
        {
            return Ok(false);
        }
        if self.brush_hit(session).is_some() {
            self.life.active = Some((Active::Brush { hand, elapsed: 0 }, Instant::now()));
            self.use_flags(session, hand, true)?;
        }
        // UseOn consumes the interaction without a swing even on a ray miss.
        let original = self.inventory[slot].as_ref().unwrap().clone();
        self.complete_block_action(session, slot, &original)?;
        Ok(true)
    }

    pub(super) fn tick_brush(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        elapsed: &mut u16,
    ) -> io::Result<UseTick> {
        let Some(hit) = self.brush_hit(session) else {
            return Ok(UseTick::Cancelled);
        };
        *elapsed += 1;
        if *elapsed % 10 == 5 {
            let (completed, unpacked) =
                session
                    .world
                    .brush_stroke(&session.view, session.slot, hit)?;
            if let Some(key) = unpacked {
                self.advance_event(session, crate::advancements::Event::Loot, key)?;
            }
            if completed {
                self.wear_equipment(session, slot, 1, 64)?;
                if self.inventory[slot].is_none() {
                    return Ok(UseTick::Cancelled);
                }
            }
        }
        Ok(if *elapsed >= 200 {
            UseTick::Complete
        } else {
            UseTick::Using { emit: false }
        })
    }
}
