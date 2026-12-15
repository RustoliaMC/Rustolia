//! Player.tryToStartFallFlying and LivingEntity.travelFallFlying.
//! ServerGamePacketListenerImpl.tickPlayer restores the accepted player
//! position after doTick. Simulate velocity and impacts without applying
//! the movement a second time on top of the client's position packets.
use super::*;
use crate::effects::Kind;
use crate::random::RandomSource;

const CHEST: usize = 38;
const DURABILITY: u32 = 432;

#[derive(Default)]
pub(super) struct Glide {
    pub(super) active: bool,
    ticks: u32,
    velocity: [f64; 3],
    unchecked_speed: bool,
    pub(super) step: Option<flight::Step>,
}

pub(super) fn travel(mut velocity: [f64; 3], rotation: [f32; 2], gravity: f64) -> [f64; 3] {
    let [x, _, z] = crate::targeting::view_vector(rotation);
    let pitch = rotation[1] * (std::f32::consts::PI / 180.);
    let horizontal = (x * x + z * z).sqrt();
    let speed = (velocity[0] * velocity[0] + velocity[2] * velocity[2]).sqrt();
    let lift = f64::from(pitch).cos().powi(2);
    velocity[1] += gravity * (-1. + lift * 0.75);
    if horizontal > 0. {
        if velocity[1] < 0. {
            let convert = velocity[1] * -0.1 * lift;
            velocity[0] += x * convert / horizontal;
            velocity[1] += convert;
            velocity[2] += z * convert / horizontal;
        }
        if pitch < 0. {
            let convert = speed * -f64::from(crate::terrain::trig::sin(pitch)) * 0.04;
            velocity[0] -= x * convert / horizontal;
            velocity[1] += convert * 3.2;
            velocity[2] -= z * convert / horizontal;
        }
        velocity[0] += (x / horizontal * speed - velocity[0]) * 0.1;
        velocity[2] += (z / horizontal * speed - velocity[2]) * 0.1;
    }
    [
        velocity[0] * f64::from(0.99f32),
        velocity[1] * f64::from(0.98f32),
        velocity[2] * f64::from(0.99f32),
    ]
}

// BlockTags.CAN_GLIDE_THROUGH contains every CLIMBABLE vine. Only the
// ladder/scaffolding and open-trapdoor-over-ladder paths stop gliding.
fn on_ladder(view: &View, [x, y, z]: [i32; 3]) -> bool {
    let Some(block) = view.block([x, y, z]) else {
        return false;
    };
    *block.name() == "minecraft:ladder"
        || *block.name() == "minecraft:scaffolding"
        || (block.name().to_string_lossy().ends_with("_trapdoor")
            && block.property("open").is_some_and(|v| *v == "true")
            && view.block([x, y - 1, z]).is_some_and(|below| {
                *below.name() == "minecraft:ladder"
                    && below.property("facing") == block.property("facing")
            }))
}

impl Player {
    pub(in crate::play::game) fn gliding(&self) -> bool {
        self.motion.glide.active
    }

    pub(in crate::play::game) fn glide_motion(&self) -> [f64; 3] {
        self.motion.glide.velocity
    }

    pub(in crate::play::game) fn restore_glide(&mut self, velocity: [f64; 3]) {
        self.motion.glide = Glide {
            active: true,
            velocity,
            ..Default::default()
        };
        self.motion.stance = Stance::FallFlying;
    }

    /// Keep server-simulated motion distinct from the last accepted
    /// position delta. A push adds to the flight that is already in progress.
    pub(in crate::play::game) fn flight_motion(&self) -> [f64; 3] {
        if self.gliding() {
            self.glide_motion()
        } else {
            self.motion.spin.map_or([0.; 3], |spin| spin.velocity)
        }
    }

    pub(in crate::play::game) fn set_flight_motion(&mut self, velocity: [f64; 3]) {
        if self.gliding() {
            self.motion.glide.velocity = velocity;
        }
        if let Some(spin) = &mut self.motion.spin {
            spin.velocity = velocity;
        }
    }

    pub(in crate::play::game) fn publish_glide(&self, session: &Session<'_>) {
        if self.gliding()
            && !self.waiting
            && !self.dead()
            && self.motion.glide.ticks.is_multiple_of(2)
        {
            session.slot.publish_glide(
                session.view.center,
                self.glide_motion(),
                session.filter_velocity_packet,
            );
        }
    }

    fn can_glide(&self) -> bool {
        !self.abilities.flying
            && !self.pose.grounded
            && self.ride.is_none()
            && self.life.effects.level(Kind::Levitation) == 0
            && self.inventory[CHEST].as_ref().is_some_and(|item| {
                item.id == "minecraft:elytra"
                    && (item.unbreakable()
                        || item.damage() < item.durability(DURABILITY).saturating_sub(1))
            })
    }

    fn glide_rules(&mut self, session: &Session<'_>) {
        let rules = session.level_time.rules();
        self.motion.glide.unchecked_speed =
            !rules.player_movement_check || !rules.elytra_movement_check;
    }

    pub(in crate::play::game) fn movement_limit(&self) -> f64 {
        if !self.gliding() {
            return 100.;
        }
        if self.motion.glide.unchecked_speed {
            return f64::INFINITY;
        }
        let speed = f64::from(self.abilities.walk_speed * 10.);
        self.glide_motion().into_iter().map(|d| d * d).sum::<f64>()
            + 300f64.max((10. * speed).powi(2))
    }

    pub(super) fn try_glide(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let start = !self.dead() && !self.gliding() && self.can_glide() && {
            let contact = hazards::Contact::at(session, self, false)?;
            !contact.water && !contact.lava
        };
        let veto = session
            .control(PlayerControl::ToggleGlide(start))?
            .cancelled;
        if start && !veto {
            let velocity = if self.spinning() {
                self.flight_motion()
            } else {
                self.attack.known_movement()
            };
            self.restore_glide(velocity);
            self.glide_rules(session);
        } else if start || !veto {
            // Vanilla dirties the bit even for false -> false to correct
            // the client's predicted START_FALL_FLYING.
            self.motion.glide = Default::default();
            self.life.metadata.flags |= 0x80;
        } else {
            return Ok(());
        }
        self.resolve_stance(session)?;
        let next = self.metadata(&session.world.visual_settings());
        self.life
            .metadata
            .sync(session.conn, session.slot.id, next)?;
        session.refresh(self)
    }

    pub(in crate::play::game) fn tick_glide(
        &mut self,
        session: &mut Session<'_>,
        mc136249: bool,
    ) -> io::Result<()> {
        if !self.gliding() {
            return Ok(());
        }
        self.glide_rules(session);
        self.motion.glide.step = None;
        let velocity = self.glide_motion();
        if velocity[1] > -0.5 {
            self.life.state.fall_distance = self.life.state.fall_distance.min(1.);
        }
        let ticks = self.motion.glide.ticks.wrapping_add(1);
        if !self.can_glide() {
            if !session
                .control(PlayerControl::ToggleGlide(false))?
                .cancelled
            {
                self.motion.glide = Default::default();
                return self.resolve_stance(session);
            }
        } else if ticks.is_multiple_of(20) {
            // Util.getRandom still draws with a single eligible slot.
            self.random.next_bounded(1);
            self.wear_equipment(session, CHEST, 1, DURABILITY)?;
        }
        self.motion.glide.ticks = ticks;
        if self.ride.is_some() || self.abilities.flying {
            return Ok(());
        }
        if self.motion.liquid.is_none()
            && on_ladder(&session.view, self.pose.pos.map(|v| v.floor() as i32))
        {
            if !session
                .control(PlayerControl::ToggleGlide(false))?
                .cancelled
            {
                self.motion.glide = Default::default();
                self.resolve_stance(session)?;
            }
            return Ok(());
        }
        let Some(step) = self.flight_step(session, velocity, mc136249)? else {
            return Ok(());
        };
        self.motion.glide.step = Some(step);
        let next = step.velocity;
        self.motion.glide.velocity = next;
        // Fluid travel retains the glide flag but bypasses travelFallFlying
        // and its wall-damage calculation.
        if self.motion.liquid.is_none() && step.horizontal {
            let speed = |v: [f64; 3]| (v[0] * v[0] + v[2] * v[2]).sqrt();
            let damage = ((speed(velocity) - speed(next)) * 10. - 3.) as f32;
            if damage > 0. {
                let name = if damage as i32 > 4 {
                    "minecraft:entity.player.big_fall"
                } else {
                    "minecraft:entity.player.small_fall"
                };
                if let Some(id) = session.registry.id("minecraft:sound_event", name) {
                    session.world.effects.sound_at(
                        self.pose.pos,
                        id,
                        crate::protocol::sound::PLAYERS,
                        1.,
                        1.,
                        None,
                    );
                }
                self.hurt(session, "fly_into_wall", damage)?;
            }
        }
        Ok(())
    }
}
