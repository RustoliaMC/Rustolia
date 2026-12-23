use super::*;
use crate::physics::sin_cos_degrees;
use crate::play::roster::Stance;
use crate::registry::CollisionBox;

const STANCES: [Stance; 3] = [Stance::Standing, Stance::Crouching, Stance::Swimming];

// BlockGetter.getBlockFloorHeight accepts a solid top from the block below
// when there is no local shape. A full block at the candidate is too high.
fn floor(
    session: &Session<'_>,
    [x, y, z]: [i32; 3],
    avoid_lava: bool,
    cart: bool,
) -> Option<[f64; 3]> {
    let state = session.view.block([x, y, z])?;
    if avoid_lava && *state.name() == "minecraft:lava" {
        return None;
    }
    let top = |at, state: &BlockState| {
        collision_top(session.registry, state, cart, || {
            attack::climbable(&session.view, at)
        })
    };
    let height = if let Some(height) = top([x, y, z], &state) {
        height
    } else {
        let below = top([x, y - 1, z], &session.view.block([x, y - 1, z])?)?;
        if below < 1. {
            return None;
        }
        below - 1.
    };
    let pos = [
        f64::from(x) + 0.5,
        f64::from(y) + height,
        f64::from(z) + 0.5,
    ];
    (height < 1. && allowed(pos)).then_some(pos)
}

fn collision_top(
    registry: &RegistrySnapshot,
    state: &BlockState,
    cart: bool,
    climbable: impl FnOnce() -> bool,
) -> Option<f64> {
    if cart
        && (climbable()
            || state.name().to_string_lossy().ends_with("_trapdoor")
                && state.property("open").is_some_and(|value| *value == "true"))
    {
        return None;
    }
    registry
        .chunk_metadata(state)?
        .collision
        .iter()
        .map(|shape| shape.max[1])
        .reduce(f64::max)
}

fn fits(session: &Session<'_>, pos: [f64; 3], stance: Stance, rider: f32) -> io::Result<bool> {
    let body = stance.scaled(rider).body(pos);
    let edges = session
        .world
        .border_at(session.level_time.game_time())
        .edges(session.world.border.limit);
    Ok(inside_border(body, edges)
        && motion::obstacles(&session.view, session.registry, body)?.is_empty())
}

fn inside_border(body: CollisionBox, edges: [[f64; 2]; 2]) -> bool {
    [0, 2].into_iter().zip(edges).all(|(axis, [min, max])| {
        body.min[axis] >= min && body.max[axis] - f64::from(1e-5_f32) < max
    })
}

pub(super) fn boat(
    session: &Session<'_>,
    boat: &world::Boat,
    yaw: f32,
    rider: f32,
) -> io::Result<([f64; 3], Stance)> {
    let body = boat.body();
    let [x, _, z] = boat.pose.pos;
    if boat.is_cart() {
        let forward = boat.pose.rotation[0] + if boat.flipped { -90. } else { 90. };
        let mut pose = boat.pose;
        pose.rotation[0] = forward;
        return adjacent(session, pose, body.max[1], true, rider);
    }
    let width = body.max[0] - body.min[0];
    let distance = (width * f64::from(std::f32::consts::SQRT_2)
        + f64::from(0.6f32 * rider)
        + f64::from(1e-5f32))
        * 0.5;
    let (sin, cos) = sin_cos_degrees(yaw);
    let scale = f64::from(sin.abs().max(cos.abs()));
    let tx = x - f64::from(sin) * distance / scale;
    let tz = z + f64::from(cos) * distance / scale;
    let cx = tx.floor() as i32;
    let cy = body.max[1].floor() as i32;
    let cz = tz.floor() as i32;
    let water = session
        .view
        .block([cx, cy - 1, cz])
        .and_then(|state| session.registry.chunk_metadata(&state))
        .and_then(|meta| session.registry.fluid_properties(meta).ok().flatten())
        .is_some_and(|(kind, _)| kind == "water");
    if !water {
        for stance in STANCES {
            for y in [cy, cy - 1] {
                if let Some([_, height, _]) = floor(session, [cx, y, cz], false, false) {
                    let pos = [tx, height, tz];
                    if allowed(pos) && fits(session, pos, stance, rider)? {
                        return Ok((pos, stance));
                    }
                }
            }
        }
    }
    Ok(([x, body.max[1], z], Stance::Standing))
}

pub(super) fn landing(
    session: &Session<'_>,
    kind: Kind,
    pose: EntityPose,
    yaw: f32,
    size: [f64; 2],
    rider: f32,
) -> io::Result<([f64; 3], Stance)> {
    let [x, y, z] = pose.pos;
    let top = y + size[1];
    let distance = (size[0] + f64::from(0.6f32 * rider) + f64::from(1e-5f32)) * 0.5;
    if kind.horse_family() {
        // AbstractHorse tries the passenger's main hand side first. Keep
        // the continuous escape coordinates and scan upward for each pose.
        let side = if session.appearance.arm == 1 {
            90.
        } else {
            -90.
        };
        for turn in [side, -side] {
            let (sin, cos) = sin_cos_degrees(pose.rotation[0] + turn);
            let scale = f64::from(sin.abs().max(cos.abs()));
            let tx = x - f64::from(sin) * distance / scale;
            let tz = z + f64::from(cos) * distance / scale;
            let limit = top + 0.75;
            for stance in STANCES {
                for cy in y.floor() as i32..limit.ceil() as i32 {
                    let block = [tx.floor() as i32, cy, tz.floor() as i32];
                    if let Some([_, height, _]) = floor(session, block, false, false) {
                        let pos = [tx, height, tz];
                        if height <= limit && allowed(pos) && fits(session, pos, stance, rider)? {
                            return Ok((pos, stance));
                        }
                    }
                }
            }
        }
        return Ok((pose.pos, Stance::Standing));
    }
    if kind == Kind::Strider {
        // Strider visits escape columns in player look order, from the
        // collider top down, before trying the next horizontal angle.
        let mut visited = Vec::with_capacity(15);
        for turn in [0., -22.5, 22.5, -45., 45.] {
            let (sin, cos) = sin_cos_degrees(yaw + turn);
            let scale = f64::from(sin.abs().max(cos.abs()));
            let cx = (x - f64::from(sin) * distance / scale).floor() as i32;
            let cz = (z + f64::from(cos) * distance / scale).floor() as i32;
            for i in 0..3 {
                let h = top - f64::from(i);
                let block = [cx, h.floor() as i32, cz];
                if h <= y - 0.5 || visited.contains(&block) {
                    continue;
                }
                visited.push(block);
                if let Some(pos) = floor(session, block, true, false) {
                    for stance in STANCES {
                        if fits(session, pos, stance, rider)? {
                            return Ok((pos, stance));
                        }
                    }
                }
            }
        }
    } else if kind == Kind::Pig || kind.nautilus() {
        return adjacent(session, pose, top, false, rider);
    }
    Ok(([x, top, z], Stance::Standing))
}

// DismountHelper checks the sides, diagonals, back and front in this
// order. Minecarts try extra vertical offsets for each pose.
fn adjacent(
    session: &Session<'_>,
    pose: EntityPose,
    top: f64,
    cart: bool,
    rider: f32,
) -> io::Result<([f64; 3], Stance)> {
    let [x, y, z] = pose.pos;
    let [fx, fz] = match ((pose.rotation[0] / 90. + 0.5).floor() as i32) & 3 {
        0 => [0, 1],
        1 => [-1, 0],
        2 => [0, -1],
        _ => [1, 0],
    };
    for stance in STANCES {
        let levels: &[i32] = if !cart {
            &[0]
        } else if matches!(stance, Stance::Swimming) {
            &[0, 1]
        } else {
            &[0, 1, -1]
        };
        for &dy in levels {
            for [f, r] in [
                [0, 1],
                [0, -1],
                [-1, 1],
                [-1, -1],
                [1, 1],
                [1, -1],
                [-1, 0],
                [1, 0],
            ] {
                let block = [
                    x.floor() as i32 + fx * f - fz * r,
                    y.floor() as i32 + dy,
                    z.floor() as i32 + fz * f + fx * r,
                ];
                if let Some(pos) = floor(session, block, false, cart)
                    && fits(session, pos, stance, rider)?
                {
                    return Ok((pos, stance));
                }
            }
        }
    }
    let stance = if cart {
        let [cx, cz] = [x.floor() as i32, z.floor() as i32];
        cart_fallback(top, rider, |y| {
            let state = session.view.block([cx, y, cz])?;
            session
                .registry
                .chunk_metadata(&state)?
                .collision
                .iter()
                .map(|shape| shape.min[1])
                .reduce(f64::min)
        })
    } else {
        Stance::Standing
    };
    Ok(([x, top, z], stance))
}

fn cart_fallback(top: f64, rider: f32, mut shape_bottom: impl FnMut(i32) -> Option<f64>) -> Stance {
    let base = top.floor() as i32;
    let coverage =
        (top - f64::from(base) + Stance::Standing.scaled(rider).dimensions()[1]).ceil() as i32;
    let ceiling = (base..base + coverage)
        .find_map(|y| shape_bottom(y).map(|height| f64::from(y) + height))
        .unwrap_or(f64::INFINITY);
    STANCES
        .into_iter()
        .find(|stance| top + stance.scaled(rider).dimensions()[1] <= ceiling)
        .unwrap_or(Stance::Standing)
}

#[test]
fn dismount_border_contains_both_horizontal_edges_of_the_rider() {
    let edges = [[-2.25, 2.25], [-3.25, 3.25]];
    for (x, z) in [(2., 0.), (-2., 0.), (0., 3.), (0., -3.)] {
        let position = [x, 70., z];
        assert!(inside_border(
            Stance::Standing.scaled(0.5).body(position),
            edges
        ));
        assert!(!inside_border(
            Stance::Standing.scaled(1.).body(position),
            edges
        ));
    }
}

#[test]
fn minecart_fallback_uses_collision_shape_ceiling_and_scaled_pose_height() {
    assert_eq!(cart_fallback(70.9, 1., |_| None), Stance::Standing);
    assert_eq!(
        cart_fallback(70.9, 1., |y| (y == 72).then_some(0.5)),
        Stance::Crouching
    );
    assert_eq!(
        cart_fallback(70.9, 1., |y| (y == 71).then_some(0.51)),
        Stance::Swimming
    );
    assert_eq!(
        cart_fallback(70.9, 0.5, |y| (y == 71).then_some(0.7)),
        Stance::Crouching
    );
}

#[test]
fn minecart_floor_treats_climbables_and_open_trapdoors_as_empty() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let ladder = BlockState::new("minecraft:ladder");
    let closed = BlockState::new("minecraft:oak_trapdoor");
    let open = closed.clone().with_property("open", "true");
    assert!(collision_top(&registry, &ladder, false, || true).is_some());
    assert_eq!(collision_top(&registry, &ladder, true, || true), None);
    assert!(collision_top(&registry, &open, false, || false).is_some());
    assert_eq!(collision_top(&registry, &open, true, || false), None);
    assert!(collision_top(&registry, &closed, true, || false).is_some());
    Ok(())
}
