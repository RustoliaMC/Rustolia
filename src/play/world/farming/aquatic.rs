//! BoneMealItem.growWaterPlant, SeagrassBlock and SeaPickleBlock. All
//! growth reads the working capture, including earlier walks in this use.
use super::*;
use crate::random::RandomSource;
pub(super) mod coral;

pub(super) const GRASS: &str = "minecraft:seagrass";
pub(super) const TALL: &str = "minecraft:tall_seagrass";
pub(super) const PICKLE: &str = "minecraft:sea_pickle";
const WATER: &str = "minecraft:water";
const FACES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
const HORIZONTAL: [usize; 4] = [2, 5, 3, 4];

pub(in crate::play::world) struct Rules {
    wall: Vec<BlockState>,
    underwater: Vec<BlockState>,
    coral_blocks: HashSet<String>,
}

impl Rules {
    pub(in crate::play::world) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        const BLOCK: &str = "minecraft:block";
        const WALL: &str = "minecraft:wall_corals";
        const UNDERWATER: &str = "minecraft:underwater_bonemeals";
        const CORAL: &str = "minecraft:coral_blocks";
        let tags = registry.selected_tag_ids(|table, key| {
            table == BLOCK && matches!(key, WALL | UNDERWATER | CORAL)
        })?;
        let members = |key: &'static str| {
            tags.get(&(BLOCK, key))
                .filter(|ids| !ids.is_empty())
                .ok_or_else(|| invalid("missing underwater growth tag"))
        };
        let name = |id| {
            registry
                .name(BLOCK, id)
                .ok_or_else(|| invalid("unknown coral state"))
        };
        let palette = |key| {
            members(key)?
                .iter()
                .map(|&id| {
                    let id = name(id)?;
                    let state = registry
                        .default_block_state(id)
                        .and_then(|id| registry.block_state(id))
                        .ok_or_else(|| invalid("missing underwater plant state"))?;
                    Ok(state
                        .pairs()
                        .fold(BlockState::new(id), |s, (k, v)| s.with_property(k, v)))
                })
                .collect::<io::Result<Vec<_>>>()
        };
        Ok(Self {
            wall: palette(WALL)?,
            underwater: palette(UNDERWATER)?,
            coral_blocks: members(CORAL)?
                .iter()
                .map(|&id| name(id).map(str::to_owned))
                .collect::<io::Result<_>>()?,
        })
    }
}

pub(super) fn full_water(registry: &RegistrySnapshot, state: &BlockState) -> bool {
    registry
        .chunk_metadata(state)
        .filter(|m| m.has_fluid)
        .and_then(|m| registry.fluid_state(m.fluid_state))
        .is_some_and(|f| {
            matches!(f.name.as_str(), WATER | "minecraft:flowing_water")
                && f.pairs().all(|(k, v)| k != "level" || v == "8")
        })
}

fn water(patch: &Patch<'_>, pos: Pos) -> bool {
    patch.block(pos).is_some_and(|s| *s.name() == WATER)
}

fn wall(id: &str) -> bool {
    id.ends_with("_coral_wall_fan")
}

pub(super) fn plant(id: &str) -> bool {
    matches!(id, GRASS | TALL | PICKLE)
        || wall(id)
        || id.ends_with("_coral_fan")
        || id.ends_with("_coral")
}

fn half(state: &BlockState) -> bool {
    state.property("half").is_some_and(|v| *v == "upper")
}

pub(super) fn supported(patch: &Patch<'_>, pos: Pos, state: &BlockState) -> Option<bool> {
    let id = state.name().to_string_lossy();
    let face = if wall(&id) {
        let side = state.property("facing").map(|v| v.to_string_lossy());
        HORIZONTAL
            .into_iter()
            .find(|&i| side.as_deref().unwrap_or("north") == FACES[i])?
    } else {
        1
    };
    let support = offset(pos, face ^ 1);
    if !patch.sim.dimension.build_range().contains(&support[1]) {
        return Some(false);
    }
    let below = patch.block(support)?;
    if id == TALL {
        if half(state) {
            return Some(*below.name() == TALL && !half(&below));
        }
        let upper = patch.block(offset(pos, 1))?;
        if *upper.name() != TALL || !half(&upper) {
            return Some(false);
        }
    }
    let m = patch.registry.chunk_metadata(&below)?;
    let sturdy = m.sturdy_faces & (1 << face) != 0;
    Some(match id.as_str() {
        PICKLE => {
            sturdy
                || m.collision
                    .iter()
                    .any(|b| b.min[1] <= 1. - 1e-7 && b.max[1] > 1. - 1e-7)
        }
        TALL | GRASS => sturdy && *below.name() != "minecraft:magma_block",
        _ => sturdy,
    })
}

fn grow_grass(patch: &mut Patch<'_>, pos: Pos) -> io::Result<bool> {
    let upper = offset(pos, 1);
    if !water(patch, upper) || !patch.sim.dimension.build_range().contains(&upper[1]) {
        return Ok(false);
    }
    patch.set(pos, BlockState::new(TALL).with_property("half", "lower"))?;
    patch.set(upper, BlockState::new(TALL).with_property("half", "upper"))
}

fn warm(patch: &Patch<'_>, pos: Pos) -> Option<bool> {
    let at @ [x, y, z] = patch.sim.biome_cell(pos);
    Some(*patch.terrain.get(&cell(at))?.biome(x, y, z)? == "minecraft:warm_ocean")
}

pub(super) fn spread(
    patch: &mut Patch<'_>,
    origin: Pos,
    clicked_face: Option<usize>,
) -> io::Result<bool> {
    if !patch
        .block(origin)
        .is_some_and(|s| *s.name() == WATER && full_water(patch.registry, &s))
        || patch.writing.contains(&cell(origin))
    {
        return Ok(false);
    }
    precipitation::with_level_random(|random| {
        'walk: for j in 0..128 {
            let mut at = origin;
            for _ in 0..j / 16 {
                at[0] += random.next_bounded(3) - 1;
                at[1] += (random.next_bounded(3) - 1) * random.next_bounded(3) / 2;
                at[2] += random.next_bounded(3) - 1;
                if patch
                    .block(at)
                    .and_then(|s| patch.registry.chunk_metadata(&s))
                    .is_none_or(|m| m.full_collision)
                {
                    continue 'walk;
                }
            }
            let Some(coral) = warm(patch, at) else {
                continue;
            };
            let mut next = BlockState::new(GRASS);
            if coral {
                let rules = &patch.sim.aquatic;
                if j == 0
                    && let Some(side @ 2..=5) = clicked_face
                {
                    next = rules.wall[random.next_bounded(rules.wall.len() as i32) as usize]
                        .clone()
                        .with_property("facing", FACES[side]);
                } else if random.next_bounded(4) == 0 {
                    next = rules.underwater
                        [random.next_bounded(rules.underwater.len() as i32) as usize]
                        .clone();
                }
            }
            if wall(&next.name().to_string_lossy()) {
                for _ in 0..4 {
                    if supported(patch, at, &next) == Some(true) {
                        break;
                    }
                    let side = HORIZONTAL[random.next_bounded(4) as usize];
                    next = next.with_property("facing", FACES[side]);
                }
            }
            if supported(patch, at, &next) != Some(true) {
                continue;
            }
            let Some(old) = patch.block(at) else { continue };
            if *old.name() == WATER && full_water(patch.registry, &old) {
                patch.set(at, next)?;
            } else if *old.name() == GRASS
                && water(patch, offset(at, 1))
                && random.next_bounded(10) == 0
            {
                grow_grass(patch, at)?;
            }
        }
        Ok(true)
    })
}

fn coral_base(patch: &Patch<'_>, pos: Pos) -> bool {
    patch.block(offset(pos, 0)).is_some_and(|s| {
        patch
            .sim
            .aquatic
            .coral_blocks
            .contains(&s.name().to_string_lossy())
    })
}

fn pickle(count: i32, wet: bool) -> BlockState {
    BlockState::new(PICKLE)
        .with_property("pickles", count.to_string())
        .with_property("waterlogged", if wet { "true" } else { "false" })
}

pub(super) fn bonemeal(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    if *state.name() == GRASS {
        return grow_grass(patch, pos);
    }
    if *state.name() != PICKLE
        || state.property("waterlogged").is_some_and(|v| *v == "false")
        || !coral_base(patch, pos)
    {
        return Ok(false);
    }
    for dx in -2_i32..=2 {
        let span = 2 - dx.abs();
        for dz in -span..=span {
            for dy in -1..=0 {
                let at = [x + dx, y + dy, z + dz];
                if at != pos
                    && random.next_bounded(6) == 0
                    && water(patch, at)
                    && coral_base(patch, at)
                {
                    patch.set(at, pickle(1 + random.next_bounded(4), true))?;
                }
            }
        }
    }
    patch.set(pos, pickle(4, true))?;
    Ok(true)
}

pub(super) fn place_pickle(
    patch: &mut Patch<'_>,
    against: Pos,
    face: usize,
    secondary: bool,
) -> io::Result<Option<Pos>> {
    for at in [against, offset(against, face)] {
        let Some(old) = patch.block(at) else {
            return Ok(None);
        };
        let next = if *old.name() == PICKLE && !secondary {
            let count = old
                .property("pickles")
                .and_then(|v| v.to_string_lossy().parse::<i32>().ok())
                .unwrap_or(1);
            if count >= 4 {
                continue;
            }
            pickle(
                count + 1,
                old.property("waterlogged").is_none_or(|v| *v == "true"),
            )
        } else if plant::replaceable(patch.registry, &old) {
            let source = patch
                .registry
                .chunk_metadata(&old)
                .and_then(|m| patch.registry.fluid_state(m.fluid_state))
                .is_some_and(|f| f.name == WATER);
            pickle(1, source)
        } else {
            continue;
        };
        return Ok(
            (supported(patch, at, &next) == Some(true) && patch.set(at, next)?).then_some(at),
        );
    }
    Ok(None)
}
