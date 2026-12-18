//! TridentItem.releaseUsing. Stage a single thrown stack so a rejected
//! launch cannot charge durability or leave a second copy in the world.
use super::*;
use crate::thrown::{Kind, Thrown};

impl Player {
    pub(super) fn can_draw_trident(&self, session: &Session<'_>, stack: &Item) -> io::Result<bool> {
        if self.waiting
            || self.dead()
            || (session.world.copied() && !session.world.in_place_java())
            || self.abilities.mode == GameMode::Spectator
            || stack.count != 1
            || stack.id != "minecraft:trident"
        {
            return Ok(false);
        }
        let Ok(meta) = crate::menu::metadata(session.registry, stack) else {
            return Ok(false);
        };
        if !stack.unbreakable() && stack.damage() >= meta.max_damage.saturating_sub(1) {
            return Ok(false);
        }
        Ok(stack.enchantment("riptide") == 0
            || hazards::Contact::at(session, self, false)?.water
            || session.world.rain_on_player(
                &session.view,
                self.pose.pos,
                self.geometry().body(self.pose.pos).max[1],
            ))
    }

    // TridentItem uses ItemStack.hurtWithoutBreaking, including the cap
    // after the event has replaced its damage.
    fn wear_trident(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        stack: &mut Item,
    ) -> io::Result<()> {
        if !self.vulnerable() || crate::enchantments::wear(stack, 1, false, &mut self.random) == 0 {
            return Ok(());
        }
        let mut delta = 1;
        if session.controls.is_some() {
            let result = self.life_event(
                session,
                PlayerControl::ItemDamage {
                    slot,
                    item: stack.clone(),
                    damage: 1,
                    original: 1,
                },
            )?;
            if result.cancelled {
                return Ok(());
            }
            if let Some(LifeChange::ItemDamage(amount)) = result.life {
                delta = amount;
            }
        }
        let limit = crate::menu::metadata(session.registry, stack)?
            .max_damage
            .saturating_sub(1);
        stack.set_damage(((stack.damage() as i32).wrapping_add(delta).max(0) as u32).min(limit))
    }

    pub(super) fn release_trident(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        elapsed: u32,
    ) -> io::Result<()> {
        let slot = self.hand_slot(hand);
        let Some(item) = self.inventory[slot].clone() else {
            return Ok(());
        };
        if elapsed < 10 || self.has_transient_items() || !self.can_draw_trident(session, &item)? {
            return Ok(());
        }
        let level = item.enchantment("riptide");
        if level > 0 && self.ride.is_some() {
            return Ok(());
        }
        self.stats
            .increment(session, statistics::USED, "minecraft:trident", 1);
        if level > 0 {
            let mut worn = item;
            self.wear_trident(session, slot, &mut worn)?;
            if self.inventory[slot].as_ref() != Some(&worn) {
                self.inventory[slot] = Some(worn.clone());
                self.sync_inventory_hand(session, slot, false)?;
            }
            return self.start_riptide(session, level, slot, worn);
        }
        let Some(id) = session.world.allocate_shot()? else {
            return self.force_held_slot(session, slot);
        };
        let pose = self.projectile_pose(2.5);
        if pose
            .motion
            .into_iter()
            .any(|v| !v.is_finite() || v.abs() > 16.)
        {
            return self.force_held_slot(session, slot);
        }
        let mut shot = Thrown::player_trident(id, session.slot.id, pose, item.clone())?;
        let mut consume = true;
        if session.controls.is_some() {
            let event = self.life_event(
                session,
                PlayerControl::TridentLaunch {
                    shot: crate::play::ArrowSource::player(&shot, session.slot.profile_id),
                },
            )?;
            match event.life {
                _ if event.cancelled => return self.force_held_slot(session, slot),
                Some(LifeChange::Launch {
                    motion,
                    consume: charge,
                }) if motion.iter().all(|v| v.abs() <= 16.) => {
                    shot.pose.motion = motion;
                    consume = charge;
                }
                None => {}
                _ => return self.force_held_slot(session, slot),
            }
        }
        let creative = self.abilities.mode == GameMode::Creative;
        if consume && !creative {
            self.wear_trident(session, slot, &mut shot.item)?;
        }
        if creative && let Kind::Arrow(arrow) = &mut shot.kind {
            arrow.pickup = 2;
        }
        let sound = session
            .registry
            .id("minecraft:sound_event", "minecraft:item.trident.throw")
            .ok_or_else(|| invalid("missing trident throw sound"))?;
        if !session
            .world
            .launch_shot(&session.view, shot, session.slot.profile_id)?
        {
            return self.force_held_slot(session, slot);
        }
        if consume && !creative {
            self.inventory[slot] = None;
        }
        self.complete_item_action(session, slot, &item, None)?;
        if consume && !creative {
            self.sync_inventory_hand(session, slot, false)?;
        } else if !consume {
            self.force_held_slot(session, slot)?;
        }
        session
            .world
            .effects
            .player_source_sound(pose.pos, sound, id);
        session.flush_effects(true)?;
        session.refresh(self)
    }
}
