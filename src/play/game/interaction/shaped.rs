//! BlockPlaceContext tries the clicked block before its neighbor. Only the
//! clicked half slab needs the face and hit height check for merging.
use super::*;
use crate::play::world::farming::cake;
use crate::play::world::farming::pointed;

pub(super) fn supports(item: &str) -> bool {
    matches!(
        redstone::kind(item),
        Kind::Door
            | Kind::Piston
            | Kind::Gate
            | Kind::LightningRod
            | Kind::Rail
            | Kind::Hook
            | Kind::Note
            | Kind::Skull
            | Kind::Daylight
            | Kind::WoodenShelf
    ) || item == redstone::tripwire::STRING
        || Item::shulker_box_id(item)
        || crate::chunk::ChestPair::named_variant(item)
        || crate::chunk::StorageGrid::dispenser_item(item)
        || item == "minecraft:powder_snow_bucket"
        || item == cake::CAKE
        || cake::candle(item)
        || item == crate::chunk::CRAFTER
        || item == redstone::sulfur::ID
        || redstone::fence::supports(item)
        || item.ends_with("_slab")
        || item.ends_with("_stairs")
        || item.ends_with("_trapdoor")
        || item == crate::play::world::SHRIEKER
        || item == pointed::ID
        || chains::supports(item)
}

/// DoorBlock computes the hinge from the hit relative to the placed
/// block, even if the original click was on an adjacent face.
pub(super) fn door_hit(hit: [f64; 3], against: [i32; 3], pos: [i32; 3]) -> [f64; 2] {
    [0, 2].map(|axis| hit[axis] - f64::from(pos[axis] - against[axis]))
}

pub(super) fn placement(
    session: &Session<'_>,
    item: &str,
    against: [i32; 3],
    face: usize,
    hit: [f64; 3],
    rotation: [f32; 2],
    secondary: bool,
) -> Option<([i32; 3], BlockState, BlockState)> {
    let registry = session.registry;
    let hit_y = hit[1];
    let item_id = registry.id("minecraft:item", item)?;
    if !registry.item_metadata(item_id)?.enabled
        || item != redstone::tripwire::STRING
            && item != "minecraft:powder_snow_bucket"
            && registry
                .block_state(registry.placement_state(item_id)?)?
                .name
                != item
    {
        return None;
    }
    let slab = item.ends_with("_slab");
    let adjacent = std::array::from_fn(|i| against[i] + FACES[face][i]);
    for pos in [against, adjacent] {
        let target = session.view.block(pos)?;
        let id = registry.block_id(&target)?;
        let meta = registry.block_metadata(id)?;
        let old = registry.block_state(id)?;
        if cake::candle(item) && !secondary && old.name == item {
            let count = target
                .property("candles")?
                .to_string_lossy()
                .parse::<u8>()
                .ok()?;
            if count < 4 && !session.world.copied() {
                let next = target
                    .clone()
                    .with_property("candles", (count + 1).to_string());
                return Some((pos, target, next));
            }
        }
        let merge = slab && old.name == item;
        if merge {
            let (_, half) = old.pairs().find(|(key, _)| *key == "type")?;
            let can_fill = match half {
                "bottom" => face == 1 || (face >= 2 && hit_y > 0.5),
                "top" => face == 0 || (face >= 2 && hit_y <= 0.5),
                _ => continue,
            };
            if pos == against && !can_fill {
                continue;
            }
        } else {
            let replaceable = if old.name == "minecraft:snow" {
                old.pairs().any(|pair| pair == ("layers", "1"))
            } else {
                meta.is_air || meta.replaceable
            };
            if !replaceable || meta.has_block_entity {
                continue;
            }
        }

        // Placement checks Fluids.WATER specifically. A flowing
        // water cell is replaceable but cannot waterlog the new half block.
        let wet = !merge && registry.fluid_state(meta.fluid_state)?.name == "minecraft:water";
        let y = hit_y - f64::from(pos[1] - against[1]);
        let state = if item == "minecraft:powder_snow_bucket" {
            BlockState::new("minecraft:powder_snow")
        } else if item == cake::CAKE || cake::candle(item) {
            if session.world.copied() {
                return None;
            }
            let below = session.view.block(redstone::offset(pos, 0))?;
            if item == cake::CAKE {
                if !session.world.sign_support(&below) {
                    return None;
                }
                BlockState::new(item).with_property("bites", "0")
            } else {
                if registry.chunk_metadata(&below)?.center_support_faces & 2 == 0 {
                    return None;
                }
                BlockState::new(item)
                    .with_property("candles", "1")
                    .with_property("lit", "false")
                    .with_property("waterlogged", if wet { "true" } else { "false" })
            }
        } else if slab {
            let half = if merge {
                "double"
            } else if face == 0 || (face >= 2 && y > 0.5) {
                "top"
            } else {
                "bottom"
            };
            BlockState::new(item)
                .with_property("type", half)
                .with_property("waterlogged", if wet { "true" } else { "false" })
        } else if item == redstone::music::NOTE {
            BlockState::new(item)
                .with_property("note", "0")
                .with_property("instrument", "harp")
                .with_property("powered", "false")
        } else if item == redstone::sulfur::ID {
            BlockState::new(item).with_property("potent_sulfur_state", "dry")
        } else if item == crate::chunk::DAYLIGHT {
            BlockState::new(item)
                .with_property("power", "0")
                .with_property("inverted", "false")
        } else if redstone::kind(item) == Kind::Skull {
            // StandingAndWallBlockItem falls back to a standing skull
            // if no horizontal wall is available. It never hangs from above.
            let order = signs::order((pos != against).then_some(face), rotation)?;
            let wall = order.into_iter().find(|&side| {
                side >= 2
                    && session
                        .view
                        .block(redstone::offset(pos, side))
                        .and_then(|s| registry.chunk_metadata(&s))
                        .is_some_and(|m| !m.replaceable && !m.is_air)
            });
            if let Some(side) = wall
                && order.into_iter().find(|&d| d != 1)? != 0
            {
                let (base, suffix) = item.rsplit_once('_')?;
                BlockState::new(format!("{base}_wall_{suffix}"))
                    .with_property("facing", ["south", "north", "east", "west"][side - 2])
                    .with_property("powered", "false")
            } else {
                let segment = (f64::from(rotation[0] * (16. / 360.)) + 0.5).floor() as i32 & 15;
                BlockState::new(item)
                    .with_property("rotation", segment.to_string())
                    .with_property("powered", "false")
            }
        } else if crate::chunk::WoodenShelf::named(item) {
            if session.world.copied() {
                return None;
            }
            let face = redstone::gate::heading(rotation[0]) ^ 1;
            BlockState::new(item)
                .with_property("facing", ["north", "south", "west", "east"][face - 2])
                .with_property("side_chain", "unconnected")
                .with_property("powered", "false")
                .with_property("waterlogged", if wet { "true" } else { "false" })
        } else if item == crate::chunk::CRAFTER {
            let front = crate::physics::barrel_facing(rotation);
            let horizontal = redstone::gate::heading(rotation[0]);
            let top = match front {
                "down" => horizontal ^ 1,
                "up" => horizontal,
                _ => 1,
            };
            let top = ["down", "up", "north", "south", "west", "east"][top];
            BlockState::new(item)
                .with_property("orientation", format!("{front}_{top}").as_str())
                .with_property("triggered", "false")
                .with_property("crafting", "false")
        } else if crate::chunk::StorageGrid::dispenser_item(item) {
            // DispenserBlock and BarrelBlock both use the opposite of
            // the nearest looking direction, including up and down.
            BlockState::new(item)
                .with_property("facing", crate::physics::barrel_facing(rotation))
                .with_property("triggered", "false")
        } else if crate::chunk::ChestPair::named_variant(item) {
            crate::chunk::ChestPair::placement_for(
                item,
                pos,
                rotation[0],
                FACES[face],
                secondary,
                wet,
                |p| session.view.block(p),
            )
        } else if matches!(item, redstone::tripwire::STRING | redstone::tripwire::HOOK) {
            if session.world.copied() {
                return None;
            }
            redstone::tripwire::placement(
                registry,
                item,
                pos,
                (pos != against).then_some(face),
                rotation,
                |at| registry.block_id(&session.view.block(at)?),
            )?
        } else if redstone::piston::base(item) {
            if session.world.copied() {
                return None;
            }
            redstone::piston::placed(item, rotation)
        } else if redstone::rail::rail(item) {
            if session.world.copied() {
                return None;
            }
            redstone::rail::placement(item, rotation[0], wet)
        } else if redstone::kind(item) == Kind::LightningRod {
            if session.world.copied() {
                return None;
            }
            redstone::placement::lightning_rod(item, face, wet)
        } else if Item::shulker_box_id(item) {
            // ShulkerBoxBlock faces the clicked face, even when the
            // clicked cell itself is replaceable.
            let facing = ["down", "up", "north", "south", "west", "east"][face];
            BlockState::new(item).with_property("facing", facing)
        } else if crate::chunk::Sign::is_hanging(item) {
            signs::hanging::placed(
                registry,
                item,
                signs::hanging::Placement {
                    pos,
                    face,
                    replace_clicked: pos == against,
                    rotation,
                    wet,
                    secondary,
                },
                |at| session.view.block(at),
            )?
        } else if item.ends_with("_sign") || crate::player_data::is_banner(item) {
            signs::placed(
                item,
                (pos != against).then_some(face),
                rotation,
                wet,
                |side| {
                    session
                        .view
                        .block(redstone::offset(pos, side))
                        .is_some_and(|state| session.world.sign_support(&state))
                },
            )?
        } else if item == crate::play::world::SHRIEKER {
            BlockState::new(item)
                .with_property("can_summon", "false")
                .with_property("shrieking", "false")
                .with_property("waterlogged", if wet { "true" } else { "false" })
        } else if item == pointed::ID {
            pointed::placement(registry, pos, rotation[1], secondary, wet, |at| {
                session.view.block(at)
            })?
        } else if chains::supports(item) {
            chains::placement(item, face, wet)
        } else if redstone::fence::supports(item) {
            if session.world.copied() {
                return None;
            }
            redstone::fence::placement(registry, item, wet, |side| {
                registry.block_id(&session.view.block(redstone::offset(pos, side))?)
            })?
        } else if redstone::kind(item) == Kind::Gate {
            if session.world.copied() {
                return None;
            }
            session
                .world
                .gate_placement(&session.view, pos, item, rotation[0])?
        } else if redstone::kind(item) == Kind::Door {
            session.world.door_placement(
                &session.view,
                pos,
                item,
                rotation[0],
                door_hit(hit, against, pos),
            )?
        } else if item.ends_with("_trapdoor") {
            if session.world.copied() {
                return None;
            }
            let state =
                redstone::placement::trapdoor(item, face, y, rotation[0], pos == against, wet);
            session
                .world
                .trapdoor_placement(&session.view, pos, state)?
        } else {
            stairs::placement(session, item, pos, face, y, rotation[0], wet)?
        };
        registry.block_id(&state)?;
        return Some((pos, target, state));
    }
    None
}
