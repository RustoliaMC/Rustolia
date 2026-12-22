//! One server travel step for ordinary motion, Elytra or Riptide. ServerPlayer
//! temporarily moves during doTick, then the packet handler restores the
//! accepted coordinates. Only the velocity and the swept contacts persist.
use super::*;
use crate::attributes::Key;
use crate::effects::Kind;

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub displacement: [f64; 3],
    pub velocity: [f64; 3],
    pub horizontal: bool,
}

pub(super) fn shapes(session: &Session<'_>, query: CollisionBox) -> io::Result<Vec<CollisionBox>> {
    let mut shapes = obstacles(&session.view, session.registry, query)?;
    session
        .world
        .hull_obstacles(session.view.center, query, &mut shapes);
    session
        .world
        .shulker_obstacles(session.view.center, query, &mut shapes);
    Ok(shapes)
}

fn in_fluid(session: &Session<'_>, pos: [i32; 3]) -> io::Result<bool> {
    let Some(state) = session.view.block(pos) else {
        return Ok(false);
    };
    let Some(meta) = session.registry.chunk_metadata(&state) else {
        return Ok(false);
    };
    Ok(session.registry.fluid_properties(meta)?.is_some())
}

// LivingEntity.jumpOutOfFluid tests the translated body, including fluid
// cells, rather than only the player's feet or the block at eye height.
fn free_exit(session: &Session<'_>, body: CollisionBox, step: Step) -> io::Result<bool> {
    let [x, y, z] = step.velocity;
    let target = body.translated([
        step.displacement[0] + x,
        y + f64::from(0.6f32),
        step.displacement[2] + z,
    ]);
    let Ok(boxes) = shapes(session, target) else {
        return Ok(false);
    };
    if boxes.iter().any(|b| b.intersects(&target)) {
        return Ok(false);
    }
    let min = target.min.map(|n| n.floor() as i32);
    let max = target.max.map(|n| n.ceil() as i32);
    for x in min[0]..max[0] {
        for y in min[1]..max[1] {
            for z in min[2]..max[2] {
                if in_fluid(session, [x, y, z])? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

fn climb_motion([x, y, z]: [f64; 3], hold: bool) -> [f64; 3] {
    let limit = f64::from(0.15f32);
    [
        x.clamp(-limit, limit),
        y.max(if hold { 0. } else { -limit }),
        z.clamp(-limit, limit),
    ]
}

impl Player {
    // Player.travel steers a swimmer vertically even while the Elytra flag
    // is set. ServerboundPlayerInput is intent, not a second application of
    // the client's horizontal acceleration to the server entity.
    fn steer_swimming(&self, session: &Session<'_>, velocity: &mut [f64; 3]) -> io::Result<()> {
        let y = crate::targeting::view_vector(self.pose.rotation)[1];
        let [x, feet, z] = self.pose.pos;
        if y <= 0.
            || in_fluid(
                session,
                [
                    x.floor() as i32,
                    (feet + 1. - 0.1).floor() as i32,
                    z.floor() as i32,
                ],
            )?
        {
            velocity[1] += (y - velocity[1]) * if y < -0.2 { 0.085 } else { 0.06 };
        }
        Ok(())
    }

    fn water_drag(&self, mc136249: bool) -> f32 {
        if self.life.effects.level(Kind::DolphinsGrace) > 0 {
            return 0.96;
        }
        let mut drag = if self.motion.sprint { 0.9f32 } else { 0.8 };
        if !(mc136249 && self.spinning()) {
            let mut efficiency =
                self.command_value(Key::Water, self.passives().water_movement_efficiency()) as f32;
            if !self.pose.grounded {
                efficiency *= 0.5;
            }
            drag += (0.54600006 - drag) * efficiency;
        }
        drag
    }

    fn fluid_drag(
        &self,
        session: &Session<'_>,
        liquid: Liquid,
        step: &mut Step,
        gravity: f64,
        falling: bool,
        mc136249: bool,
    ) -> io::Result<()> {
        let threshold = if self.geometry().eye() < 0.4 { 0. } else { 0.4 };
        let deep_lava = matches!(liquid, Liquid::Lava(depth) if depth > threshold);
        let drag = match liquid {
            Liquid::Water => {
                if step.horizontal
                    && attack::climbable(&session.view, self.pose.pos.map(|v| v.floor() as i32))
                {
                    step.velocity[1] = 0.2;
                }
                self.water_drag(mc136249)
            }
            Liquid::Lava(_) => 0.5,
        };
        step.velocity[0] *= f64::from(drag);
        step.velocity[2] *= f64::from(drag);
        let mut y = step.velocity[1] * if deep_lava { 0.5 } else { f64::from(0.8f32) };
        if !deep_lava && !self.motion.sprint {
            // LivingEntity.getFluidFallingAdjustedMovement
            let adjusted = y - gravity / 16.;
            y = if falling && (y - 0.005).abs() >= 0.003 && adjusted.abs() < 0.003 {
                -0.003
            } else {
                adjusted
            };
        }
        if matches!(liquid, Liquid::Lava(_)) {
            y -= gravity / 4.;
        }
        step.velocity[1] = y;
        if step.horizontal && free_exit(session, self.geometry().body(self.pose.pos), *step)? {
            step.velocity[1] = f64::from(0.3f32);
        }
        Ok(())
    }

    pub(super) fn flight_step(
        &self,
        session: &Session<'_>,
        mut delta: [f64; 3],
        mc136249: bool,
    ) -> io::Result<Option<Step>> {
        if delta[0] * delta[0] + delta[2] * delta[2] < 9.0e-6 {
            delta[0] = 0.;
            delta[2] = 0.;
        }
        if delta[1].abs() < 0.003 {
            delta[1] = 0.;
        }
        if self.motion.swimming {
            self.steer_swimming(session, &mut delta)?;
        }
        let falling = delta[1] <= 0.;
        let gravity = self.command_value(Key::Gravity, 0.08);
        let gravity = if falling && self.life.effects.level(Kind::SlowFalling) > 0 {
            gravity.min(0.01)
        } else {
            gravity
        };
        let liquid = self.motion.liquid.filter(|_| !self.abilities.flying);
        if liquid.is_none() {
            let feet = self.pose.pos.map(|n| n.floor() as i32);
            if self.gliding() {
                delta = glide::travel(delta, self.pose.rotation, gravity);
            } else if self.abilities.mode != GameMode::Spectator
                && attack::climbable(&session.view, feet)
            {
                let hold = self.motion.shift
                    && !session
                        .view
                        .block(feet)
                        .is_some_and(|block| *block.name() == "minecraft:scaffolding");
                delta = climb_motion(delta, hold);
            }
        }
        let body = self.geometry().body(self.pose.pos);
        let mut bounds = body.swept(delta);
        let step_height = self.step_height();
        bounds.max[1] += f64::from(step_height);
        // A missing subscription is not an obstacle or permission to hit
        // entities on the other side of an unobserved wall.
        let Ok(mut shapes) = shapes(session, bounds) else {
            return Ok(None);
        };
        session
            .world
            .border_obstacles(self.pose.pos, bounds, &mut shapes);
        let displacement = move_with_step(body, delta, &shapes, self.pose.grounded, step_height);
        let blocked =
            std::array::from_fn::<_, 3, _>(|i| (delta[i] - displacement[i]).abs() > EPSILON);
        let bounce = if self.motion.shift {
            0.
        } else {
            self.command_value(Key::Bounce, 0.)
        };
        let mut step = Step {
            displacement,
            velocity: std::array::from_fn(|i| {
                if !blocked[i] {
                    return delta[i];
                }
                if bounce == 0. {
                    return 0.;
                }
                if i != 1 {
                    return -delta[i] * bounce;
                }
                if delta[i] == 0. || falling && -delta[i] <= gravity {
                    return 0.;
                }
                let portion = displacement[i] / delta[i];
                let drag = f64::from(self.attributes.friction(Key::Drag, 0.98));
                (portion * gravity - delta[i]) * (1. + portion * (drag - 1.)) * bounce
            }),
            horizontal: blocked[0] || blocked[2],
        };
        if let Some(liquid) = liquid {
            self.fluid_drag(session, liquid, &mut step, gravity, falling, mc136249)?;
        } else if !self.gliding() {
            // Climbing a wall affects the simulated Y before gravity and drag.
            if step.horizontal && self.abilities.mode != GameMode::Spectator {
                let feet =
                    std::array::from_fn(|i| (self.pose.pos[i] + displacement[i]).floor() as i32);
                if attack::climbable(&session.view, feet) {
                    step.velocity[1] = 0.2;
                }
            }
            let friction = if self.pose.grounded {
                let [x, y, z] = self.pose.pos;
                session
                    .view
                    .block([
                        x.floor() as i32,
                        (y - f64::from(0.500001f32)).floor() as i32,
                        z.floor() as i32,
                    ])
                    .and_then(|s| session.registry.chunk_metadata(&s))
                    .map_or(0.6, |meta| meta.friction)
            } else {
                1.
            };
            let friction = self.attributes.friction(Key::Friction, friction)
                * self.attributes.friction(Key::Drag, 0.91);
            let vertical = f64::from(self.attributes.friction(Key::Drag, 0.98));
            step.velocity[0] *= f64::from(friction);
            step.velocity[2] *= f64::from(friction);
            let levitation = self.life.effects.level(Kind::Levitation);
            let y = step.velocity[1];
            step.velocity[1] = if self.abilities.flying {
                delta[1] * 0.6
            } else if levitation > 0 {
                (y + (0.05 * f64::from(levitation) - y) * 0.2) * vertical
            } else {
                (y - gravity) * vertical
            };
        }
        Ok(Some(step))
    }
}

#[test]
fn climbable_limits_descent_and_horizontal_speed_before_drag() {
    let limit = f64::from(0.15f32);
    assert_eq!(climb_motion([1., -1., -2.], false), [limit, -limit, -limit]);
    assert_eq!(climb_motion([0., -1., 0.], true), [0.; 3]);
    assert_eq!(climb_motion([0., 0.3, 0.], true), [0., 0.3, 0.]);
}
