//! StandingAndWallBlockItem placement and SignBlock interaction.
use super::*;
use crate::chunk::Sign;
use crate::play::world::SignAction;

#[cfg(test)]
mod comparison;
pub(super) mod hanging;

pub(super) fn order(clicked: Option<usize>, rotation: [f32; 2]) -> Option<[usize; 6]> {
    let mut order = redstone::placement::nearest(rotation);
    // BlockPlaceContext only promotes the clicked support when the
    // clicked cell itself was not replaceable.
    if let Some(face) = clicked {
        let index = order.iter().position(|&side| side == face ^ 1)?;
        order[..=index].rotate_right(1);
    }
    Some(order)
}

fn segment(yaw: f32) -> i32 {
    let turns = (yaw + 180.) * (16. / 360.);
    // Java Math.round(float) rounds ties toward positive infinity.
    (f64::from(turns) + 0.5).floor() as i32 & 15
}

pub(super) fn placed(
    item: &str,
    clicked: Option<usize>,
    rotation: [f32; 2],
    wet: bool,
    solid: impl Fn(usize) -> bool,
) -> Option<BlockState> {
    let order = order(clicked, rotation)?;
    // WallSignBlock and WallBannerBlock both select a wall first. That state
    // competes with the floor on *every* horizontal attempt.
    let wall = order.into_iter().find(|&d| d >= 2 && solid(d));
    let banner = crate::player_data::is_banner(item);
    for side in order {
        let state = if side == 0 && solid(0) {
            BlockState::new(item).with_property("rotation", segment(rotation[0]).to_string())
        } else if side >= 2
            && let Some(support) = wall
        {
            let suffix = if banner { "_banner" } else { "_sign" };
            let base = item.strip_suffix(suffix)?;
            let facing = ["south", "north", "east", "west"][support - 2];
            BlockState::new(format!("{base}_wall{suffix}")).with_property("facing", facing)
        } else {
            continue;
        };
        return Some(if banner {
            state
        } else {
            state.with_property("waterlogged", if wet { "true" } else { "false" })
        });
    }
    None
}

// SignBlockEntity.getSlotPlayerIsFacing uses the center of the sign shape,
// not the block's center or the face from the client's hit result.
fn front(state: &BlockState, [x, _, z]: [i32; 3], [px, pz]: [f64; 2]) -> bool {
    let name = state.name().to_string_lossy();
    let (yaw, cx, cz) = if name.ends_with("_wall_sign") || name.ends_with("_wall_hanging_sign") {
        let facing = state.property("facing").map(|s| s.to_string_lossy());
        let (yaw, cx, cz) = match facing.as_deref() {
            Some("south") => (0., 0.5, 1. / 16.),
            Some("west") => (90., 15. / 16., 0.5),
            Some("east") => (270., 1. / 16., 0.5),
            _ => (180., 0.5, 15. / 16.),
        };
        // Only ordinary WallSignBlock overrides the centered hitbox.
        if name.ends_with("_wall_hanging_sign") {
            (yaw, 0.5, 0.5)
        } else {
            (yaw, cx, cz)
        }
    } else {
        let segment = state
            .property("rotation")
            .and_then(|s| s.to_string_lossy().parse::<u8>().ok())
            // Standing and ceiling signs both omit rotation 8 on disk.
            .unwrap_or(8);
        let yaw = f32::from(segment) * 22.5;
        (if yaw >= 180. { yaw - 360. } else { yaw }, 0.5, 0.5)
    };
    let xd = px - (f64::from(x) + cx);
    let zd = pz - (f64::from(z) + cz);
    let player_yaw = crate::mobs::aim_degrees(zd, xd) - 90.;
    let difference = ((player_yaw - yaw) % 360.).abs();
    difference <= 90. || difference >= 270.
}

fn applicator(item: &Item) -> Option<(SignAction, &'static str)> {
    Some(match item.id.as_str() {
        "minecraft:honeycomb" => (SignAction::Wax, "minecraft:item.honeycomb.wax_on"),
        "minecraft:glow_ink_sac" => (SignAction::Glow(true), "minecraft:item.glow_ink_sac.use"),
        "minecraft:ink_sac" => (SignAction::Glow(false), "minecraft:item.ink_sac.use"),
        id => {
            let color = id.strip_prefix("minecraft:")?.strip_suffix("_dye")?;
            if !crate::player_data::DYE_COLORS.contains(&color) {
                return None;
            }
            (SignAction::Dye(color.to_owned()), "minecraft:item.dye.use")
        }
    })
}

impl Player {
    pub(super) fn use_sign(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
        face: usize,
        hit: [f64; 3],
    ) -> io::Result<()> {
        let index = if hand == 0 { self.selected } else { 40 };
        if self.dead() || self.has_transient_items() {
            return self.force_held_slot(session, index);
        }
        let Some((kind, sign)) = session.world.sign_in_view(&session.view, pos) else {
            return self.force_held_slot(session, index);
        };
        if Sign::entity_id(&state.name().to_string_lossy()) != Some(kind) {
            return self.force_held_slot(session, index);
        }
        // Supported sign data contains literal text only, hence no
        // executable click command can take precedence over chaining.
        let held = self.inventory[index].as_ref();
        let place = held.is_some_and(|item| {
            (hand != 0 && Sign::entity_id(&item.id).is_some())
                || (Sign::is_hanging(&item.id) && hanging::chains(state, face))
        });
        let [x, _, z] = self.pose.pos;
        let front = front(state, pos, [x, z]);
        if session.world.copied() {
            // Copies permit only text edits on existing, editable signs.
            // A rejected item interaction must never fall through to placement.
            if hand != 0
                || self.menus.active.id() != 0
                || sign.waxed
                || place
                || held.and_then(applicator).is_some()
            {
                return self.force_held_slot(session, index);
            }
            return self.open_sign_editor(session, pos, front);
        }
        if place {
            self.place(session, redstone::offset(pos, face), hand, face, hit)?;
            return Ok(());
        }
        if hand == 0 && sign.waxed {
            let sound = if Sign::is_hanging(&state.name().to_string_lossy()) {
                "minecraft:block.hanging_sign.waxed_interact_fail"
            } else {
                "minecraft:block.sign.waxed_interact_fail"
            };
            if let Some(id) = session.registry.id("minecraft:sound_event", sound) {
                session.world.effects.block_sound(pos, id, 1., 1., None);
                session.flush_effects(true)?;
            }
            return self.swing_interaction(session, false, false);
        }
        if let Some(item) = held
            && let Some((action, sound)) = applicator(item)
        {
            if crate::menu::metadata(session.registry, item).is_err() {
                return self.force_held_slot(session, index);
            }
            if session
                .world
                .apply_sign(&session.view, pos, front, session.slot, action)?
            {
                if let Some(id) = session.registry.id("minecraft:sound_event", sound) {
                    session.world.effects.block_sound(pos, id, 1., 1., None);
                }
                if self.abilities.mode == GameMode::Survival {
                    let stack = self.inventory[index].as_mut().unwrap();
                    stack.count -= 1;
                    if stack.count == 0 {
                        self.inventory[index] = None;
                    }
                    self.send_slot(session.conn, session.registry, index)?;
                }
                return Ok(());
            }
            self.force_held_slot(session, index)?;
        }
        // ServerPlayerGameMode only retries TRY_WITH_EMPTY_HAND for the
        // main hand. Reservation rechecks editability on the block owner.
        if hand == 0 {
            self.open_sign_editor(session, pos, front)?;
        }
        Ok(())
    }
}
