//! Entity.baseTick, CactusBlock.entityInside and the deferred fire effects
//! in Entity.applyEffectsFromBlocks. The owner supplies callbacks, climate
//! and presentation. Pure item ticks use the same contact rules.
use super::{
    GroundItem,
    contact::{Effect, Exposure},
};
use crate::{auxiliary::EntityPose, region::ChunkPos};
use std::io;

type Pos = [i32; 3];
const FIRE: &str = "minecraft:in_fire";
const LAVA: &str = "minecraft:lava";
const CACTUS: &str = "minecraft:cactus";

pub(crate) trait Environment {
    fn active(&self, _cell: ChunkPos) -> bool {
        true
    }
    fn column(&self, _item: &GroundItem, _column: super::contact::Column) -> io::Result<bool> {
        Ok(true)
    }
    fn event(
        &self,
        _item: &GroundItem,
        _action: u8,
        _cause: &'static str,
        amount: f32,
        _pos: Option<Pos>,
    ) -> Option<f32> {
        Some(amount)
    }
    fn raining(&mut self, _item: &GroundItem) -> bool {
        false
    }
    fn lower(
        &mut self,
        _item: &GroundItem,
        _pos: Pos,
        _sweep: crate::registry::CollisionBox,
    ) -> io::Result<bool> {
        Ok(false)
    }
    fn sound(&self, _item: &GroundItem, _extinguish: bool) {}
}

impl Environment for () {}

impl GroundItem {
    pub fn fire_ticks(&self) -> i32 {
        self.fire_ticks
    }

    pub(super) fn fire_immune(&self) -> bool {
        // ItemEntity.fireImmune checks inFire specifically. A patch
        // covering lava alone leaves contact ignition and onFire intact.
        match &self.resistance {
            Some(keys) => keys.iter().any(|key| key == FIRE),
            None => self.item().is_some_and(|item| item.fireproof_default()),
        }
    }

    fn contact_damage(
        &mut self,
        env: &impl Environment,
        cause: &'static str,
        damage: f32,
        pos: Option<Pos>,
    ) {
        // CraftEventFactory.handleNonLivingEntityDamageEvent checks only
        // cancellation or zero damage. It doesn't replace the amount.
        if self.damageable(cause)
            && env
                .event(self, 0, cause, damage, pos)
                .is_some_and(|d| d != 0.)
            && self.command_hurt(cause, damage)
            && cause == LAVA
            && (self.health <= 0 || self.ticks % 10 == 0)
            && !self.silent
        {
            env.sound(self, false);
        }
    }

    pub(super) fn apply_contacts(
        &mut self,
        next: EntityPose,
        mut contacts: Exposure,
        env: &mut impl Environment,
    ) -> io::Result<()> {
        let immune = self.fire_immune();
        if self.fire_ticks > 0 {
            if immune {
                self.fire_ticks = 0;
            } else {
                // Entity.isInLava returns false on its first tick.
                if self.fire_ticks % 20 == 0 && (self.ticks == 1 || !contacts.in_lava) {
                    self.contact_damage(env, "minecraft:on_fire", 1., None);
                    if self.is_removed() {
                        return Ok(());
                    }
                }
                self.fire_ticks -= 1;
            }
        }
        self.pose = next;
        for column in contacts.columns {
            if env.column(self, column)? {
                column.apply(&mut self.pose.motion);
            }
        }
        let previous = self.fire_ticks;
        self.on_fire = self.fire_override.unwrap_or(previous > 0);

        // Cactus damage is immediate. Fire and lava callbacks run after
        // scanning, with one ignition but one damage action per block.
        contacts.cells.retain(|cell| {
            if self.is_removed() {
                return false;
            }
            let (cause, amount) = match cell.effect {
                Effect::Cactus => (CACTUS, 1.),
                Effect::LavaCauldron => (LAVA, 4.),
                Effect::LayeredCauldron { block, .. } => (block, 0.),
                Effect::Fire(power) => (FIRE, f32::from(power)),
                Effect::Wet | Effect::Lava => return true,
            };
            if env.event(self, 1, cause, amount, Some(cell.pos)).is_none() {
                return false;
            }
            if cell.effect == Effect::Cactus {
                self.contact_damage(env, cause, amount, Some(cell.pos));
                return false;
            }
            true
        });
        if immune || self.is_removed() {
            return Ok(());
        }
        for step in contacts.cells.chunk_by(|a, b| a.step == b.step) {
            let mut first = true;
            for cell in step {
                let Effect::Fire(power) = cell.effect else {
                    continue;
                };
                if first {
                    first = false;
                    if self.fire_ticks < 0 {
                        self.fire_ticks += 1;
                    }
                    if self.fire_ticks >= 0 {
                        if let Some(seconds) = env
                            .event(self, 2, FIRE, 8., Some(cell.pos))
                            .filter(|d| d.is_finite())
                        {
                            self.fire_ticks = self.fire_ticks.max((seconds * 20.).floor() as i32);
                        } else {
                            self.fire_ticks -= 1;
                        }
                    }
                }
                self.contact_damage(env, FIRE, f32::from(power), Some(cell.pos));
                if self.is_removed() {
                    return Ok(());
                }
            }
            for cell in step {
                if matches!(cell.effect, Effect::Lava | Effect::LavaCauldron) {
                    self.fire_ticks = self.fire_ticks.max(300);
                    self.contact_damage(env, LAVA, 4., Some(cell.pos));
                    if self.is_removed() {
                        return Ok(());
                    }
                }
            }
            // LayeredCauldronBlock registers a runBefore(EXTINGUISH)
            // callback. A veto must not clear the previous burn timer.
            for cell in step {
                if self.fire_ticks > 0
                    && let Effect::LayeredCauldron { sweep, .. } = cell.effect
                    && env.lower(self, cell.pos, sweep)?
                {
                    self.fire_ticks = 0;
                }
            }
            if step.iter().any(|c| c.effect == Effect::Wet) {
                self.fire_ticks = self.fire_ticks.min(0);
            }
        }
        if self.fire_ticks > 0 && env.raining(self) {
            self.fire_ticks = 0;
        }
        if previous > 0 && self.fire_ticks <= 0 && !self.silent {
            env.sound(self, true);
        }
        if self.fire_ticks <= 0 && self.fire_ticks <= previous {
            self.fire_ticks = 0;
        }
        Ok(())
    }
}
