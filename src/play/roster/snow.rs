//! Region-side contacts with the new part of a snow layer's collision shape.
use super::{PlayerEntities, Slot};
use crate::physics::collide;
use crate::registry::CollisionBox;

#[derive(Clone, Copy)]
pub(in crate::play) enum BlockLift {
    Published {
        pos: [i32; 3],
        layers: u8,
    },
    Dirt {
        pos: [i32; 3],
    },
    BeforeForm {
        body: CollisionBox,
        top: f64,
        revision: u64,
    },
}

/// SnowLayerBlock uses the preceding layer's outline for collision.
/// Block.pushEntitiesUp clips one block downward from a raised body against
/// only the added slab. A body intersecting solely at the head may not move.
pub(in crate::play) fn snow_top(pos: [i32; 3], layers: u8, body: CollisionBox) -> Option<f64> {
    if !(2..=8).contains(&layers) {
        return None;
    }
    let [x, y, z] = pos.map(f64::from);
    let top = y + f64::from(layers - 1) / 8.;
    let slab = CollisionBox {
        min: [x, top - 0.125, z],
        max: [x + 1., top, z + 1.],
    };
    lift_top(body, slab)
}

fn lift_top(body: CollisionBox, slab: CollisionBox) -> Option<f64> {
    if !body.intersects_entity(&slab) {
        return None;
    }
    let raised = body.translated([0., 1., 0.]);
    let delta = 1. + collide(raised, [0., -1., 0.], &[slab])[1];
    (delta > 0.).then_some(body.min[1] + delta)
}

impl PlayerEntities {
    pub(in crate::play) fn raise_snow(&self, pos: [i32; 3], layers: u8) {
        self.queue_snow(pos, layers, false);
    }

    /// ServerLevel pushes before BlockFormEvent. The event can change or
    /// cancel the block placement without undoing that displacement.
    pub(in crate::play) fn raise_snow_before_form(&self, pos: [i32; 3], layers: u8) {
        self.queue_snow(pos, layers, true);
    }

    fn queue_snow(&self, pos: [i32; 3], layers: u8, before_form: bool) {
        self.queue_lift(
            |body| snow_top(pos, layers, body),
            (!before_form).then_some(BlockLift::Published { pos, layers }),
        );
    }

    pub(in crate::play) fn raise_dirt(&self, pos: [i32; 3]) {
        self.queue_lift(
            |body| crate::play::world::farming::dirt_lift(pos, body),
            Some(BlockLift::Dirt { pos }),
        );
    }

    pub(in crate::play) fn raise_clay(&self, pos: [i32; 3]) {
        self.queue_lift(
            |body| crate::play::world::farming::clay_lift(pos, body),
            None,
        );
    }

    pub(in crate::play) fn raise_end_frame(&self, pos: [i32; 3]) {
        let [x, y, z] = pos.map(f64::from);
        let eye = CollisionBox {
            min: [x + 0.25, y + 13. / 16., z + 0.25],
            max: [x + 0.75, y + 1., z + 0.75],
        };
        self.queue_lift(|body| lift_top(body, eye), None);
    }

    fn queue_lift(
        &self,
        height: impl Fn(CollisionBox) -> Option<f64>,
        published: Option<BlockLift>,
    ) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        // Read only already-published poses here. A connection must never
        // need to acknowledge its teleport while the owner holds this lock.
        for (&id, peer) in self.iter(&players.lock().unwrap()) {
            if let Some(target) = peer.mob_target(id)
                && let Some(top) = height(target.body)
            {
                let lift = published.unwrap_or(BlockLift::BeforeForm {
                    body: target.body,
                    top,
                    revision: peer.body_revision,
                });
                let _ = peer.block_lift.try_send(lift);
            }
        }
    }
}

impl Slot {
    pub(in crate::play) fn current_lift_contact(&self, revision: u64) -> bool {
        self.mob_active.get()
            && self.kick.get().is_none()
            && self
                .staged
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|staged| staged.body_revision == revision)
    }
}

#[test]
fn snow_pushes_only_the_new_collision_slab() {
    let pos = [47, 64, 40];
    let standing = |x, y| CollisionBox::standing([x, y, 40.5]);
    assert_eq!(snow_top(pos, 1, standing(47.5, 64.)), None);
    for layers in 2..=8 {
        let old = 64. + f64::from(layers - 2) / 8.;
        assert_eq!(
            snow_top(pos, layers, standing(47.5, old)),
            Some(old + 0.125)
        );
        assert_eq!(
            snow_top(pos, layers, standing(48.1, old)),
            Some(old + 0.125)
        );
        assert_eq!(snow_top(pos, layers, standing(48.5, old)), None);
        assert_eq!(snow_top(pos, layers, standing(47.5, old + 0.125)), None);
        assert_eq!(snow_top(pos, layers, standing(47.5, old - 1.5)), None);
    }
}
