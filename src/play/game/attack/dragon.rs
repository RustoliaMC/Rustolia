//! ServerLevel.getEntityOrPart and ServerGamePacketListenerImpl.handleAttack.
//! Validate the actual part on its current owner. The dragon can move
//! between the connection's first lookup and delivery of the attack.
use super::*;
use crate::region::ChunkPos;
use crate::registry::CollisionBox;

#[derive(Clone, Copy)]
pub(super) struct Target {
    uuid: [u8; 16],
    offset: usize,
}

impl Target {
    pub(super) fn select(world: &World, id: i32) -> Option<Self> {
        let dragon = world
            .dragons()
            .into_iter()
            .find(|d| (d.id..=d.id + 8).contains(&id))?;
        let offset = usize::try_from(id.checked_sub(dragon.id)?).ok()?;
        (offset <= dragon.parts.len()).then_some(Self {
            uuid: dragon.uuid,
            offset,
        })
    }

    pub(super) fn part(self) -> bool {
        self.offset != 0
    }

    fn position(self, dragon: &world::Dragon) -> [f64; 3] {
        if self.part() {
            dragon.parts[self.offset - 1]
        } else {
            dragon.pose.pos
        }
    }

    fn bounds(self, dragon: &world::Dragon) -> CollisionBox {
        // EntityTypes.ENDER_DRAGON and EnderDragon.subEntities order.
        let (width, height) = match self.offset {
            0 => (16., 8.),
            1 => (1., 1.),     // head
            2 => (3., 3.),     // neck
            3 => (5., 3.),     // body
            4..=6 => (2., 2.), // tails
            7..=8 => (4., 2.), // wings
            _ => unreachable!(),
        };
        let [x, y, z] = self.position(dragon);
        let half = width * 0.5;
        CollisionBox {
            min: [x - half, y, z - half],
            max: [x + half, y + height, z + half],
        }
    }

    pub(super) fn hit(
        self,
        session: &Session<'_>,
        hit: &world::Hit,
    ) -> io::Result<Option<world::HitOutcome>> {
        if session.slot.dimension() != session.world.dimension() {
            return Ok(None);
        }
        let entity = session.slot.entity_handle();
        let center = session.view.center;
        let border = session.world.border_at(session.level_time.game_time());
        let live = session.world.live.clone();
        let (eye, reach) = (hit.eye, hit.reach);
        let validate = move |dragon: &world::Dragon| {
            if dragon.uuid != self.uuid {
                return false;
            }
            let pos @ [x, _, z] = self.position(dragon);
            if !allowed(pos) {
                return false;
            }
            let chunk = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
            let inside = |n: f64, c: f64| {
                (c - border.size * 0.5..c + border.size * 0.5).contains(&n.floor())
            };
            inside(x, border.center_x)
                && inside(z, border.center_z)
                && world::visible(center, chunk)
                && roster::combat::reachable(eye, &self.bounds(dragon), reach)
                && live.owns(center)
                && live.owns(chunk)
                && entity.while_attached(center, || ()).is_some()
        };
        let Some((dragon, loss)) = session
            .world
            .hit_dragon(hit.entity, hit.damage, hit.player, validate)?
        else {
            return Ok(None);
        };
        let bounds = self.bounds(&dragon);
        if loss.is_some() && hit.sweep.is_some() {
            for _ in 0..session.world.sweep_mobs(&session.view, hit, bounds)? {
                session.time.score_mob_kill(&session.slot.name);
            }
        }
        let [x, _, z] = self.position(&dragon);
        Ok(Some(world::HitOutcome {
            // EnderDragon.hurt reports success even if the parent's damage
            // cooldown prevented health loss. A part produces no damage hearts.
            hurt: loss.is_some(),
            lost: if self.part() {
                0.
            } else {
                loss.unwrap_or_default()
            },
            center: [x, (bounds.min[1] + bounds.max[1]) * 0.5, z],
            bounds,
            keep_charge: false,
            grounded: dragon.pose.grounded,
        }))
    }
}
