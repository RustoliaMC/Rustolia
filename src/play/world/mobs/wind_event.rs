//! Owner-local projectile launch and impact snapshots.
use super::*;
use crate::play::{HitMob, WindLaunchEvent};
use crate::thrown::{Kind as Shot, Thrown};

fn snapshot(mob: &Mob) -> HitMob {
    HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

impl Simulation {
    pub(super) fn wind_launch(
        &self,
        chunks: &Chunks,
        shot: &mut Thrown,
        shooter: Option<&Mob>,
    ) -> bool {
        let Some(callback) = &self.wind_launch_events else {
            return true;
        };
        let key = shot.pose.chunk();
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let Some(cell) = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && owner.owns(key))
        else {
            return false;
        };
        let shooter = match shooter {
            Some(mob)
                if ((shot.kind == Shot::BreezeWindCharge && mob.kind == Kind::Breeze)
                    || (shot.kind == Shot::Snowball
                        && shot.snow_golem
                        && mob.kind == Kind::SnowGolem)
                    || (shot.kind == Shot::Spit && mob.kind.llama())
                    || (shot.kind == Shot::Splash && shot.witch && mob.kind == Kind::Witch))
                    && mob.id == shot.owner
                    && owner.owns(mob.pose.chunk()) =>
            {
                Some((mob.id, snapshot(mob)))
            }
            None if matches!(
                shot.kind,
                Shot::WindCharge | Shot::Arrow(_) | Shot::SmallFireball { .. } | Shot::Lingering
            ) =>
            {
                None
            }
            _ => return false,
        };
        let chunk = cell.chunk.read().unwrap().clone();
        callback(WindLaunchEvent {
            id: shot.id,
            uuid: shot.uuid,
            pose: shot.pose,
            item: shot.item.clone(),
            shooter,
            chunk,
            owner,
        })
        .is_some_and(|edit| shot.apply_launch(edit))
    }

    pub(super) fn wind_prime(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        shooter: [u8; 16],
        radius: f32,
    ) -> Option<f32> {
        let Some(callback) = &self.wind_prime_events else {
            return Some(radius);
        };
        let owner = self.owner.upgrade()?;
        let key = shot.pose.chunk();
        let cell = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && owner.owns(key))?;
        let (breeze, mob) = self.wind_source(shot, shooter)?;
        let chunk = cell.chunk.read().unwrap().clone();
        callback(crate::play::WindPrimeEvent {
            projectile: WindLaunchEvent {
                id: shot.id,
                uuid: shot.uuid,
                pose: shot.pose,
                item: shot.item.clone(),
                shooter: mob.map(|m| (shot.owner, m)),
                chunk,
                owner,
            },
            breeze,
            shooter_id: shot.owner,
            shooter_uuid: (shooter != [0; 16]).then_some(shooter),
            ticks: shot.ticks,
            left_shooter: shot.left_owner,
            radius,
        })
        .filter(|r| (0.0..=6.0).contains(r))
    }

    pub(super) fn wind_source(
        &self,
        shot: &Thrown,
        shooter: [u8; 16],
    ) -> Option<(bool, Option<HitMob>)> {
        if !shot.kind.wind() {
            return None;
        }
        if shot.kind == Shot::WindCharge {
            return Some((false, None));
        }
        if !shot.breeze_owner() {
            // A deflection changes the owner, leaving the projectile type intact.
            return Some((true, None));
        }
        let owner = self.owner.upgrade()?;
        let groups = self.mob_snapshot(shot.pose.chunk());
        let mob = groups.iter().flat_map(|group| group.iter()).find(|m| {
            m.id == shot.owner
                && m.kind == Kind::Breeze
                && m.uuid == shooter
                && m.health > 0.
                && owner.owns(m.pose.chunk())
        });
        Some((true, mob.map(snapshot)))
    }
}
