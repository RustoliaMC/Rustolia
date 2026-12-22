//! StandingAndWallBlockItem placement and SignBlock interaction.
use super::*;
use crate::chunk::Sign;
use crate::nbt::{Compound, Tag};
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

fn text(tag: Option<&Tag>) -> Option<String> {
    match tag {
        Some(Tag::String(value)) => Some(value.to_string_lossy().to_string()),
        _ => None,
    }
}

/// The command of a top-level `run_command` click event. Only the outermost
/// style counts, like SignBlockEntity.executeClickCommandsIfPresent. Every
/// other click field stays in the stored text for the client.
fn run_command(message: &Tag) -> Option<String> {
    match message {
        Tag::Compound(parts) => {
            let Some(Tag::Compound(event)) =
                parts.get("click_event").or_else(|| parts.get("clickEvent"))
            else {
                return None;
            };
            if text(event.get("action"))? != "run_command" {
                return None;
            }
            text(event.get("command").or_else(|| event.get("value")))
        }
        Tag::String(json) => {
            let value: serde_json::Value = serde_json::from_str(&json.to_string_lossy()).ok()?;
            let event = value
                .get("click_event")
                .or_else(|| value.get("clickEvent"))?;
            if event.get("action")?.as_str()? != "run_command" {
                return None;
            }
            event
                .get("command")
                .or_else(|| event.get("value"))?
                .as_str()
                .map(str::to_owned)
        }
        Tag::List(parts) => run_command(parts.first()?),
        _ => None,
    }
}

/// Commands on the clicked side of a waxed sign record, in line order.
fn clicked_commands(entry: &Compound, front: bool) -> Vec<String> {
    if !matches!(entry.get("is_waxed"), Some(Tag::Byte(1))) {
        return Vec::new();
    }
    let side = if front { "front_text" } else { "back_text" };
    let Some(Tag::Compound(side)) = entry.get(side) else {
        return Vec::new();
    };
    let Some(Tag::List(messages)) = side.get("messages") else {
        return Vec::new();
    };
    messages.iter().filter_map(run_command).collect()
}

fn sign_commands(chunk: &crate::chunk::ChunkData, [x, y, z]: [i32; 3], front: bool) -> Vec<String> {
    let Ok(entries) = chunk.block_entities() else {
        return Vec::new();
    };
    entries
        .iter()
        .find_map(|entry| {
            let Tag::Compound(fields) = entry else {
                return None;
            };
            (fields.get("x") == Some(&Tag::Int(x))
                && fields.get("y") == Some(&Tag::Int(y))
                && fields.get("z") == Some(&Tag::Int(z)))
            .then(|| clicked_commands(fields, front))
        })
        .unwrap_or_default()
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

fn process_lines(
    commands: Vec<String>,
    mut preprocess: impl FnMut(String) -> io::Result<Option<String>>,
    mut execute: impl FnMut(&str) -> io::Result<()>,
) -> io::Result<bool> {
    for mut command in commands {
        if !command.starts_with('/') {
            command.insert(0, '/');
        }
        let Some(edited) = preprocess(command)? else {
            // Canvas returns immediately, including for multi-command signs.
            return Ok(false);
        };
        let body = edited.strip_prefix('/').unwrap_or(&edited);
        if body.contains(['\n', '\r', '\0'])
            || body.encode_utf16().count()
                > crate::protocol_game::ServerboundCommandSuggestionPacket::COMMAND_LIMIT
        {
            return Ok(false);
        }
        execute(body)?;
    }
    Ok(true)
}

// PlayerSignCommandPreprocessEvent shares the ordinary command handler list.
// Keep every other control (including game-mode changes) active during execution.
fn after_preprocess(controls: PlayerControls) -> PlayerControls {
    Arc::new(move |id, action| match action {
        PlayerControl::Command(_) => ControlReply::default(),
        other => controls(id, other),
    })
}

impl Player {
    /// A waxed sign runs its clicked side's commands as the clicking player,
    /// who keeps their own permission level. Component text is never edited.
    fn run_sign_commands(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
    ) -> io::Result<bool> {
        let [x, _, z] = pos;
        if Sign::entity_id(&state.name().to_string_lossy()).is_none() {
            return Ok(false);
        }
        let Some(chunk) = session.view.chunk(ChunkPos::new(x >> 4, z >> 4)) else {
            return Ok(false);
        };
        let [px, _, pz] = self.pose.pos;
        let front = front(state, pos, [px, pz]);
        let commands = sign_commands(&chunk, pos, front);
        if commands.is_empty() {
            return Ok(false);
        }
        let slot = session.slot;
        let world = session.world;
        if let Some(events) = slot.roster.extra_events.get() {
            let id = slot.id;
            let accepted = process_lines(
                commands,
                |command| {
                    let event = events.sign_command.clone();
                    slot.on_owner(&world.live, move || event(id, pos, front, &command))?
                },
                |body| {
                    let previous = session.controls;
                    session.controls = previous.map(|controls| {
                        slot.sign_controls
                            .get_or_init(|| after_preprocess(controls.clone()))
                    });
                    let result = self.execute_command(session, body);
                    session.controls = previous;
                    result
                },
            )?;
            if !accepted {
                return Ok(false);
            }
        } else {
            for command in commands {
                self.execute_command(session, &command)?;
            }
        }
        self.swing_interaction(session, false, false)?;
        Ok(true)
    }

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
        if hand == 0 && self.run_sign_commands(session, pos, state)? {
            return Ok(());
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
        if (session.world.copied() && !session.world.in_place_java()) && self.menus.active.id() != 0
        {
            return self.force_held_slot(session, index);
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
            // The copy-safe sign writer patches text lines on the original tag.
            // Styling still uses the full-record writer.
            if (session.world.copied() && !session.world.in_place_java())
                || crate::menu::metadata(session.registry, item).is_err()
            {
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

#[cfg(test)]
mod click_tests {
    use super::*;

    fn entry(waxed: u8) -> Compound {
        let snbt = format!(
            r#"{{id:"minecraft:sign",x:1,y:64,z:2,is_waxed:{waxed}b,
            front_text:{{color:"black",has_glowing_text:0b,messages:[
                {{text:"go",click_event:{{action:"run_command",command:"/say front"}}}},
                {{text:"copy",click_event:{{action:"copy_to_clipboard",value:"abc"}}}},
                {{text:"json"}},
                {{text:"",extra:[{{text:"x",click_event:{{action:"run_command",command:"/say nested"}}}}]}}
            ]}},
            back_text:{{color:"black",has_glowing_text:0b,messages:[
                {{text:"back",click_event:{{action:"run_command",command:"/say back"}}}},
                {{text:""}},{{text:""}},{{text:""}}
            ]}}}}"#
        );
        let mut record = crate::nbt::snbt::compound(&snbt).unwrap();
        // The legacy JSON string form of a component is also recognised.
        let Some(Tag::Compound(front)) = record.get_mut("front_text") else {
            unreachable!()
        };
        let Some(Tag::List(messages)) = front.get_mut("messages") else {
            unreachable!()
        };
        messages[2] = Tag::String(
            r#"{"text":"json","click_event":{"action":"run_command","command":"/say json"}}"#
                .into(),
        );
        record
    }

    #[test]
    fn sign_command_rewrite_and_veto_stop_the_remaining_lines() -> io::Result<()> {
        let mut commands = clicked_commands(&entry(1), true);
        commands.push("say never".into());
        commands[0] = "say front".into();
        let mut seen = Vec::new();
        let mut executed = Vec::new();
        let complete = process_lines(
            commands,
            |line| {
                seen.push(line.clone());
                Ok((line == "/say front").then(|| "/say changed".into()))
            },
            |body| {
                executed.push(body.to_owned());
                Ok(())
            },
        )?;
        assert!(!complete);
        assert_eq!(seen, ["/say front", "/say json"]);
        assert_eq!(executed, ["say changed"]);
        let controls = after_preprocess(Arc::new(|_, _| panic!("duplicate preprocess")));
        assert!(!controls(1, PlayerControl::Command("/say changed".into())).cancelled);
        Ok(())
    }

    #[test]
    fn waxed_sign_dispatches_only_the_clicked_sides_run_commands() {
        let waxed = entry(1);
        assert_eq!(
            clicked_commands(&waxed, true),
            ["/say front".to_owned(), "/say json".to_owned()]
        );
        assert_eq!(clicked_commands(&waxed, false), ["/say back".to_owned()]);
        assert!(clicked_commands(&entry(0), true).is_empty());
    }

    #[test]
    fn click_events_survive_the_sign_record_unchanged() {
        let record = entry(1);
        let tag = Sign::client_tag(&record, "minecraft:sign").unwrap();
        assert_eq!(tag.get("front_text"), record.get("front_text"));
        assert_eq!(tag.get("back_text"), record.get("back_text"));
        assert_eq!(tag.get("is_waxed"), record.get("is_waxed"));
    }
}
