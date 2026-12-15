//! CoralBlock and the floor and wall variants of live and dead corals.
use super::*;

fn species(name: &str) -> Option<&str> {
    let (species, suffix) = name.split_once('_')?;
    (matches!(species, "tube" | "brain" | "bubble" | "fire" | "horn")
        && matches!(
            suffix,
            "coral" | "coral_fan" | "coral_wall_fan" | "coral_block"
        ))
    .then_some(suffix)
}

pub(in crate::play) fn sound(id: &str) -> Option<&'static str> {
    let name = id.strip_prefix("minecraft:")?;
    let dead = name.strip_prefix("dead_");
    Some(match species(dead.unwrap_or(name))? {
        "coral_wall_fan" => return None,
        _ if dead.is_some() => "minecraft:block.stone.place",
        "coral_block" => "minecraft:block.coral_block.place",
        _ => "minecraft:block.wet_grass.place",
    })
}

pub(in crate::play::world::farming) fn scheduled(id: &str) -> bool {
    id.strip_prefix("minecraft:").and_then(species).is_some()
}

pub(in crate::play::world::farming) fn living(state: &BlockState) -> bool {
    let name = state.name().as_utf16();
    (name.ends_with(&b"_coral".map(u16::from))
        || name.ends_with(&b"_fan".map(u16::from))
        || name.ends_with(&b"_coral_block".map(u16::from)))
        && scheduled(&state.name().to_string_lossy())
}

pub(in crate::play::world::farming) fn place(
    patch: &mut Patch<'_>,
    id: &str,
    against: Pos,
    face: usize,
    rotation: [f32; 2],
) -> io::Result<Option<Pos>> {
    let Some(clicked) = patch.block(against) else {
        return Ok(None);
    };
    let pos = if plant::replaceable(patch.registry, &clicked) {
        against
    } else {
        offset(against, face)
    };
    let Some(old) = patch
        .block(pos)
        .filter(|s| plant::replaceable(patch.registry, s))
    else {
        return Ok(None);
    };
    let state = if id.ends_with("_block") {
        BlockState::new(id)
    } else {
        let wet = if full_water(patch.registry, &old) {
            "true"
        } else {
            "false"
        };
        let floor = BlockState::new(id).with_property("waterlogged", wet);
        if let Some(stem) = id.strip_suffix("_fan") {
            // BaseCoralWallFanBlock first chooses its own horizontal
            // candidate. StandingAndWallBlockItem then orders wall/floor.
            let mut order = crate::redstone::placement::nearest(rotation);
            if pos != against
                && let Some(i) = order.iter().position(|&side| side == face ^ 1)
            {
                order[..=i].rotate_right(1);
            }
            let wall = order.into_iter().filter(|&f| f >= 2).find_map(|f| {
                let wall = BlockState::new(format!("{stem}_wall_fan"))
                    .with_property("facing", FACES[f ^ 1])
                    .with_property("waterlogged", wet);
                (supported(patch, pos, &wall) == Some(true)).then_some(wall)
            });
            let Some(placed) = order.into_iter().find_map(|dir| match dir {
                0 if supported(patch, pos, &floor) == Some(true) => Some(floor.clone()),
                0 | 1 => None,
                _ => wall.clone(),
            }) else {
                return Ok(None);
            };
            placed
        } else {
            if supported(patch, pos, &floor) != Some(true) {
                return Ok(None);
            }
            floor
        }
    };
    Ok(patch.set(pos, state)?.then_some(pos))
}

pub(in crate::play::world::farming) fn dry(
    patch: &Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> bool {
    if !state.name().as_utf16().ends_with(&b"_block".map(u16::from))
        && !state.property("waterlogged").is_some_and(|v| *v == "false")
    {
        return false;
    }
    for face in 0..6 {
        let at = offset(pos, face);
        if !patch.sim.dimension.build_range().contains(&at[1]) {
            continue;
        }
        let Some(neighbor) = patch.block(at) else {
            return false;
        };
        if patch
            .registry
            .chunk_metadata(&neighbor)
            .and_then(|m| patch.registry.fluid_state(m.fluid_state))
            .is_none_or(|f| matches!(f.name.as_str(), WATER | "minecraft:flowing_water"))
        {
            return false;
        }
    }
    true
}

pub(in crate::play::world::farming) fn tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> io::Result<()> {
    if !dry(patch, pos, state) {
        return Ok(());
    }
    let id = state.name().to_string_lossy();
    let mut dead = BlockState::new(id.replacen("minecraft:", "minecraft:dead_", 1));
    if !id.ends_with("_block") {
        dead = dead.with_property("waterlogged", "false");
        if wall(&id) {
            let facing = state
                .property("facing")
                .map_or_else(|| "north".to_owned(), |s| s.to_string_lossy());
            dead = dead.with_property("facing", facing);
        }
    }
    if patch.allow_decay(pos, state, Some(dead.clone())) {
        patch.set(pos, dead)?;
    }
    Ok(())
}
