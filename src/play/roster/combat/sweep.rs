//! Player.doSweepAttack tests the inflated primary body and the distance
//! between feet. Never replace those checks with primary attack reach.
use super::*;

fn nearby(area: &CollisionBox, origin: [f64; 3], pos: [f64; 3], body: &CollisionBox) -> bool {
    area.intersects_entity(body)
        && pos
            .into_iter()
            .zip(origin)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>()
            < 9.
}

impl Slot {
    /// Called once after a successful primary hit. Enqueue all offers before
    /// waiting, using the same source revision and bounded mailboxes as PvP.
    pub(in crate::play) fn offer_sweep(
        &self,
        primary: i32,
        mut bounds: CollisionBox,
        sweep: &world::Sweep,
    ) -> Vec<Pending> {
        let mut pending = Vec::new();
        if !self.combat.get() || sweep.attacker != self.name || sweep.damage <= 0. {
            return pending;
        }
        let staged = self.staged.lock().unwrap();
        let Some(body) = staged.as_ref() else {
            return pending;
        };
        if body.mode == GameMode::Spectator || body.pose.pos != sweep.origin {
            return pending;
        }
        let mut eye = sweep.origin;
        eye[1] += body.metadata.geometry().eye();
        for (i, extra) in [1., 0.25, 1.].into_iter().enumerate() {
            bounds.min[i] -= extra;
            bounds.max[i] += extra;
        }
        let peers = self.roster.peers.lock().unwrap();
        let Some(source) = peers.get(&self.id) else {
            return pending;
        };
        for (&entity, target) in peers.iter() {
            if entity == self.id || entity == primary || target.dimension_key != source.dimension_key {
                continue;
            }
            let Some((pose, _)) = target.pose else {
                continue;
            };
            if !nearby(
                &bounds,
                sweep.origin,
                pose.pos,
                &target.metadata.geometry().body(pose.pos),
            ) {
                continue;
            }
            let hit = world::Hit {
                entity,
                player: self.id,
                uuid: self.profile_id,
                eye,
                reach: 3.,
                damage: sweep.damage,
                knockback: sweep
                    .direction
                    .map(|axis| f64::from(axis) * f64::from(0.4f32)),
                critical: false,
                cooled: 1.,
                disable_shield: false,
                sweep: None,
            };
            if let Some(offer) =
                self.queue_hit(source, target, body, hit, HitContact::Sweep(bounds))
            {
                pending.push(offer);
            }
        }
        pending
    }
}

impl Request {
    pub(in crate::play) fn swept(&self) -> bool {
        matches!(self.hit_contact, HitContact::Sweep(_))
    }

    /// Recheck the victim's live stance and position on the receiving
    /// connection. The primary body's position is fixed at the time of impact.
    pub(in crate::play) fn in_range(&self, pos: [f64; 3], body: &CollisionBox) -> bool {
        match &self.hit_contact {
            HitContact::Sweep(area) => nearby(area, self.origin, pos, body),
            HitContact::Spin(area) => area.intersects_entity(body),
            HitContact::Weapon => reachable(self.hit.eye, body, self.hit.reach),
        }
    }
}

#[test]
fn sweep_player_selection_rechecks_distance_overlap_and_receipt() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let roster = Roster::default();
    let center = [42.5, 64., 40.5];
    let inside = [42.5, 64., 41.5];
    let edge = [43.5, 64., 40.5];
    let attacker = tests::login(&world, &roster, 1, SPAWN);
    let primary = tests::login(&world, &roster, 2, center);
    let nearby = tests::login(&world, &roster, 3, inside);
    let distant = tests::login(&world, &roster, 4, edge);
    for slot in [&attacker, &primary, &nearby, &distant] {
        slot.set_mob_active(true);
    }
    let sweep = world::Sweep {
        origin: SPAWN,
        attacker: attacker.name.clone(),
        direction: [0., -1.],
        damage: 3.5,
    };
    let bounds = Stance::Standing.body(center);
    let offer = || attacker.offer_sweep(primary.id, bounds, &sweep);
    let mut pending = offer();
    assert_eq!(pending.len(), 1);
    let hit = nearby.incoming_hits.try_recv().unwrap();
    assert!(hit.swept() && !hit.hit.disable_shield && !hit.hit.critical);
    assert_eq!(hit.hit.damage, sweep.damage);
    assert_eq!(hit.hit.knockback, [0., -f64::from(0.4f32)]);
    assert!(hit.hit.sweep.is_none());
    assert!(hit.in_range(inside, &Stance::Standing.body(inside)));
    assert!(!hit.in_range(edge, &Stance::Standing.body(edge)));
    // Still within three blocks, but touching the inflated box is not overlap.
    let top = [42.5, bounds.max[1] + 0.25, 40.5];
    assert!(!hit.in_range(top, &Stance::Standing.body(top)));
    assert!(hit.valid(&nearby));
    hit.finish(None);
    assert!(matches!(pending[0].poll(), Ok(None)));
    drop(offer());
    assert!(!nearby.incoming_hits.try_recv().unwrap().valid(&nearby));
    nearby.set_mob_active(false);
    assert!(offer().is_empty());
    drop((attacker, primary, nearby, distant));
    executor.shutdown().unwrap();
    Ok(())
}
