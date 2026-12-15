//! A trader's natural escorts are linked by UUID, just as a persisted lead is.
//! An unresolved leash stays protected until the regular leash tick restores or drops it.
use super::*;
use crate::mobs::Leash;
use crate::random::RandomSource;

impl Simulation {
    pub(super) fn trader_guarded(&self, mob: &Mob) -> bool {
        mob.kind == Kind::TraderLlama
            && mob.leash.is_some_and(|link| {
                link.post.is_none()
                    && link.holder.is_none_or(|id| {
                        (FIRST_ID..END_ID).contains(&id)
                            && self
                                .holder_mob(mob.pose.chunk(), link, |m| {
                                    m.kind == Kind::WanderingTrader
                                })
                                .unwrap_or(true)
                    })
            })
    }

    pub(in crate::play::world) fn spawn_trader_llama(
        &self,
        trader: &Mob,
        pos: [f64; 3],
    ) -> io::Result<Mob> {
        let mut llama = self.spawn(Kind::TraderLlama, pos, false)?;
        farming::precipitation::with_level_random(|random| {
            let rotation = random.next_float() * 360.;
            let yaw = if rotation >= 180. {
                rotation - 360.
            } else {
                rotation
            };
            llama.pose.rotation = [yaw, 0.];
            llama.brain.head_yaw = yaw;
            llama.brain.last_head_yaw = yaw;
            llama.brain.body_yaw = yaw;
            llama.roll_horse(random, None);
            Ok(())
        })?;
        llama.leash = Some(Leash::new(trader.uuid, Some(trader.id)));
        Ok(llama)
    }

    pub(super) fn trader_llama_expired(&self, mob: &mut Mob) -> bool {
        if mob.kind != Kind::TraderLlama
            || mob.horse.tamed
            || mob.age_locked
            || mob.persistent
            || mob.passenger().is_some()
        {
            return false;
        }
        let delay = if let Some(link) = mob.leash {
            if link.post.is_some() || link.holder.is_none() {
                return false;
            }
            // Use the immutable pre-tick holder. In particular, do not decrement
            // independently while the merchant's trade menu pauses its timer.
            let Some(delay) = self
                .holder_mob(mob.pose.chunk(), link, |holder| {
                    (holder.kind == Kind::WanderingTrader).then_some(holder.trader.delay)
                })
                .flatten()
            else {
                return false;
            };
            delay
        } else {
            mob.trader.delay
        };
        mob.trader.delay = delay.saturating_sub(1);
        if mob.trader.delay <= 0 {
            mob.leash = None;
            return true;
        }
        false
    }
}
