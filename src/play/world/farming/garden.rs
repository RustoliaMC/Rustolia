//! Surface flora use the same owner capture for direct placement, dispenser
//! growth, player bone meal and the resulting support changes.
use super::*;
use crate::random::RandomSource;
use crate::terrain::{Flowers, mushroom::MushroomShape};
use saplings::mangrove::{ID as PROPAGULE, propagule};
pub(super) mod hanging;
mod moss;
mod multiface;
pub(in crate::play::world) use multiface::{pale_log, spread_resin};
mod mushrooms;
pub(super) mod pitcher;

const GRASS: &str = "minecraft:short_grass";
const FERN: &str = "minecraft:fern";
const TALL: &str = "minecraft:tall_grass";
const LARGE: &str = "minecraft:large_fern";
const MOSS: &str = "minecraft:moss_block";
const PALE: &str = "minecraft:pale_moss_block";
const PINK: &str = "minecraft:pink_petals";
const WILD: &str = "minecraft:wildflowers";
const LITTER: &str = "minecraft:leaf_litter";
const AZALEA: &str = "minecraft:azalea";
const FLOWERING: &str = "minecraft:flowering_azalea";
const SHORT_DRY: &str = "minecraft:short_dry_grass";
const TALL_DRY: &str = "minecraft:tall_dry_grass";
const BUSH: &str = "minecraft:bush";
const SHRUB: &str = "minecraft:red_shrub";
const FIREFLY: &str = "minecraft:firefly_bush";
const BROWN: &str = "minecraft:brown_mushroom";
const ROOTS: &str = "minecraft:hanging_roots";
const BEANS: &str = "minecraft:cocoa_beans";
const COCOA: &str = "minecraft:cocoa";
const SHELF: &str = "minecraft:shelf_mushroom";
const RED: &str = "minecraft:red_mushroom";
const FACES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
pub(super) const CARPET: &str = "minecraft:pale_moss_carpet";

pub(in crate::play::world) struct Rules {
    flowers: Flowers,
    replaceable: HashSet<String>,
    soil: [HashSet<String>; 2],
    shapes: [MushroomShape; 2],
    stem: u32,
    clear: HashSet<String>,
    moss: HashSet<String>,
    dry: HashSet<String>,
    cocoa: HashSet<String>,
}

impl Rules {
    pub(in crate::play::world) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        const BLOCK: &str = "minecraft:block";
        const TAGS: [&str; 7] = [
            "minecraft:replaceable_by_mushrooms",
            "minecraft:huge_brown_mushroom_can_place_on",
            "minecraft:huge_red_mushroom_can_place_on",
            "minecraft:leaves",
            "minecraft:moss_replaceable",
            "minecraft:supports_dry_vegetation",
            "minecraft:supports_cocoa",
        ];
        let tags = registry.selected_tag_ids(|kind, tag| kind == BLOCK && TAGS.contains(&tag))?;
        let group = |i: usize| {
            tags.get(&(BLOCK, TAGS[i]))
                .ok_or_else(|| invalid("missing live growth tag"))?
                .iter()
                .map(|&id| {
                    registry
                        .name(BLOCK, id)
                        .map(str::to_owned)
                        .ok_or_else(|| invalid("unknown growth target"))
                })
                .collect::<io::Result<_>>()
        };
        let stem = registry
            .block_state_id(
                "minecraft:mushroom_stem",
                &[
                    ("down", "false"),
                    ("east", "true"),
                    ("north", "true"),
                    ("south", "true"),
                    ("up", "false"),
                    ("west", "true"),
                ],
            )
            .ok_or_else(|| invalid("missing huge mushroom stem"))?;
        Ok(Self {
            flowers: Flowers::load(registry)?,
            replaceable: group(0)?,
            soil: [group(1)?, group(2)?],
            shapes: [
                MushroomShape::new(registry, false)?,
                MushroomShape::new(registry, true)?,
            ],
            stem,
            clear: group(3)?,
            moss: group(4)?,
            dry: group(5)?,
            cocoa: group(6)?,
        })
    }
}

fn state(registry: &RegistrySnapshot, id: u32) -> io::Result<BlockState> {
    let s = registry
        .block_state(id)
        .ok_or_else(|| invalid("unknown garden state"))?;
    Ok(s.pairs()
        .fold(BlockState::new(s.name.as_str()), |b, (k, v)| {
            b.with_property(k, v)
        }))
}

fn air(patch: &Patch<'_>, pos: Pos) -> bool {
    patch.sim.dimension.build_range().contains(&pos[1])
        && patch.block(pos).is_some_and(|s| patch.registry.is_air(&s))
}

fn tall_flower(name: &str) -> bool {
    matches!(
        name,
        "minecraft:sunflower" | "minecraft:lilac" | "minecraft:rose_bush" | "minecraft:peony"
    )
}

fn double(name: &str) -> bool {
    tall_flower(name) || matches!(name, TALL | LARGE | "minecraft:pitcher_plant")
}

pub(in crate::play) fn sound(name: &str) -> Option<&'static str> {
    Some(match name {
        PINK | WILD => "minecraft:block.pink_petals.place",
        LITTER => "minecraft:block.leaf_litter.place",
        SHELF => "minecraft:block.shelf_mushroom.place",
        ROOTS => "minecraft:block.hanging_roots.place",
        hanging::ID => "minecraft:block.moss_carpet.place",
        hanging::SPORE => "minecraft:block.spore_blossom.place",
        dripleaf::SMALL => "minecraft:block.small_dripleaf.place",
        dripleaf::BIG => "minecraft:block.big_dripleaf.place",
        BEANS => "minecraft:block.wood.place",
        multiface::VINE => "minecraft:block.vine.place",
        multiface::LICHEN => "minecraft:block.grass.place",
        "minecraft:sculk_vein" => "minecraft:block.sculk_vein.place",
        "minecraft:resin_clump" => "minecraft:block.resin.place",
        PROPAGULE => "minecraft:block.grass.place",
        AZALEA => "minecraft:block.azalea.place",
        FLOWERING => "minecraft:block.flowering_azalea.place",
        SHRUB => "minecraft:block.red_shrub.place",
        FIREFLY => "minecraft:block.sweet_berry_bush.place",
        CARPET | "minecraft:moss_carpet" => "minecraft:block.moss_carpet.place",
        "minecraft:pitcher_plant" => "minecraft:item.crop.plant",
        GRASS | FERN | RED | BROWN | SHORT_DRY | TALL_DRY | BUSH | "minecraft:dead_bush" => {
            "minecraft:block.grass.place"
        }
        id if crate::mobs::carried::small_flower(id) || double(id) => "minecraft:block.grass.place",
        _ => return None,
    })
}

fn upper(s: &BlockState) -> bool {
    s.property("half").is_some_and(|h| *h == "upper")
}
fn property(litter: bool) -> &'static str {
    if litter {
        "segment_amount"
    } else {
        "flower_amount"
    }
}
fn amount(s: &BlockState) -> i32 {
    s.property(property(*s.name() == LITTER))
        .and_then(|a| a.to_string_lossy().parse().ok())
        .unwrap_or(1)
}
fn segment(name: &str, n: i32, facing: &str) -> BlockState {
    BlockState::new(name)
        .with_property(property(name == LITTER), n.to_string())
        .with_property("facing", facing)
}
fn increase(s: &BlockState) -> BlockState {
    let facing = s.property("facing").map(|v| v.to_string_lossy());
    segment(
        &s.name().to_string_lossy(),
        amount(s) + 1,
        facing.as_deref().unwrap_or("north"),
    )
}

fn soil(patch: &Patch<'_>, pos: Pos, id: &str) -> Option<bool> {
    let below = offset(pos, 0);
    if !patch.sim.dimension.build_range().contains(&below[1]) {
        return Some(false);
    }
    let ground = patch.block(below)?;
    let name = ground.name().to_string_lossy();
    Some(match id {
        LITTER => patch.registry.chunk_metadata(&ground)?.sturdy_faces & 2 != 0,
        SHORT_DRY | TALL_DRY | "minecraft:dead_bush" => patch.sim.garden.dry.contains(&name),
        AZALEA | FLOWERING | PROPAGULE => {
            plant::supports_vegetation(&name) || name == "minecraft:clay"
        }
        "minecraft:wither_rose" => {
            plant::supports_vegetation(&name)
                || matches!(
                    name.as_str(),
                    "minecraft:netherrack" | "minecraft:soul_sand" | "minecraft:soul_soil"
                )
        }
        "minecraft:moss_carpet" | CARPET => !patch.registry.is_air(&ground),
        _ => plant::supports_vegetation(&name),
    })
}

fn shelf_support(patch: &Patch<'_>, pos: Pos, facing: usize) -> Option<bool> {
    let behind = patch.block(offset(pos, facing ^ 1))?;
    Some(patch.registry.chunk_metadata(&behind)?.sturdy_faces & (1 << facing) != 0)
}

fn cocoa_support(patch: &Patch<'_>, pos: Pos, direction: usize) -> Option<bool> {
    let jungle = patch.block(offset(pos, direction))?;
    Some(
        patch
            .sim
            .garden
            .cocoa
            .contains(&jungle.name().to_string_lossy()),
    )
}

fn facing(s: &BlockState) -> usize {
    s.property("facing")
        .and_then(|f| (2..6).find(|&d| *f == FACES[d]))
        .unwrap_or(2)
}

pub(super) fn survives(
    patch: &mut Patch<'_>,
    pos: Pos,
    s: &BlockState,
    unknown: bool,
) -> io::Result<bool> {
    let id = s.name().to_string_lossy();
    if id == COCOA {
        return Ok(cocoa_support(patch, pos, facing(s)).unwrap_or(unknown));
    }
    if matches!(id.as_str(), hanging::ID | hanging::SPORE) {
        return Ok(hanging::supported(patch, pos, &id).unwrap_or(unknown));
    }
    if id == ROOTS {
        return Ok(shelf_support(patch, pos, 0).unwrap_or(unknown));
    }
    if multiface::matches(&id) {
        return multiface::repair(patch, pos, s, unknown);
    }
    if id == SHELF {
        return Ok(shelf_support(patch, pos, facing(s)).unwrap_or(unknown));
    }
    if id == PROPAGULE && s.property("hanging").is_some_and(|v| *v == "true") {
        return Ok(patch
            .block(offset(pos, 1))
            .map_or(unknown, |b| *b.name() == "minecraft:mangrove_leaves"));
    }
    if matches!(id.as_str(), RED | BROWN) {
        return mushrooms::survives(patch, pos, unknown);
    }
    if dripleaf::member(&id) {
        return Ok(dripleaf::survives(patch, pos, s, unknown));
    }
    if double(&id) || id == dripleaf::SMALL {
        let top = upper(s);
        let other = offset(pos, usize::from(!top));
        if !patch.sim.dimension.build_range().contains(&other[1]) {
            return Ok(false);
        }
        let Some(other) = patch.block(other) else {
            return Ok(unknown);
        };
        if s.name() != other.name() || top == upper(&other) {
            return Ok(false);
        }
        if top {
            return Ok(true);
        }
        if id == dripleaf::SMALL {
            return Ok(patch
                .block(offset(pos, 0))
                .map_or(unknown, |below| dripleaf::small_soil(patch, &below, s)));
        }
    }
    if id == CARPET && !moss::base(s) {
        return Ok(patch.block(offset(pos, 0)).as_ref().is_some_and(moss::base));
    }
    Ok(soil(patch, pos, &id).unwrap_or(unknown))
}

// DoublePlantBlock.updateShape removes the orphan immediately. It must
// not drop a second item when a player has already broken either half.
pub(super) fn orphan(patch: &Patch<'_>, pos: Pos, s: &BlockState) -> bool {
    paired(s)
        && patch
            .block(offset(pos, usize::from(!upper(s))))
            .is_some_and(|other| s.name() != other.name() || upper(s) == upper(&other))
}

pub(super) fn replaceable_pair(s: &BlockState) -> bool {
    *s.name() == TALL || *s.name() == LARGE || *s.name() == aquatic::TALL
}

fn paired(s: &BlockState) -> bool {
    *s.name() == aquatic::TALL
        || *s.name() == dripleaf::SMALL
        || double(&s.name().to_string_lossy())
        || pitcher::paired(s)
}

pub(super) fn empty(old: &BlockState) -> BlockState {
    if *old.name() == aquatic::TALL || old.property("waterlogged").is_some_and(|v| *v == "true") {
        BlockState::new("minecraft:water").with_property("level", "0")
    } else {
        BlockState::new("minecraft:air")
    }
}

pub(in crate::play::world) fn partner(
    data: &ChunkData,
    pos: Pos,
    old: &BlockState,
) -> Option<(Pos, BlockState)> {
    if !paired(old) {
        return None;
    }
    let other @ [x, y, z] = offset(pos, usize::from(!upper(old)));
    let counterpart = data.block(x, y, z)?;
    (counterpart.name() == old.name()
        && upper(old) != upper(counterpart)
        && paired(counterpart)
        && data.bed_space(other))
    .then(|| (other, empty(counterpart)))
}

// BlockLootSubProvider.createDoublePlantWithSeedDrops requires the
// opposite half to be present. The block-only loot resolver can't test
// this location predicate, so only call here after validating the pair.
pub(in crate::play::world) fn seed_drops(
    s: &BlockState,
    tool: Option<&Item>,
    random: &mut impl RandomSource,
) -> io::Result<Option<Vec<Item>>> {
    let id = match s.name().to_string_lossy().as_str() {
        TALL => GRASS,
        LARGE => FERN,
        _ => return Ok(None),
    };
    Ok(Some(if tool.is_some_and(|i| i.id == "minecraft:shears") {
        vec![Item::new(id, 2)?]
    } else if random.next_float() < 0.125 {
        vec![Item::new("minecraft:wheat_seeds", 1)?]
    } else {
        Vec::new()
    }))
}

fn pair(patch: &mut Patch<'_>, pos: Pos, id: &str, hand: bool) -> io::Result<bool> {
    let above = offset(pos, 1);
    if !patch.sim.dimension.build_range().contains(&above[1]) || patch.writing.contains(&cell(pos))
    {
        return Ok(false);
    }
    let Some(old) = patch.block(above) else {
        return Ok(false);
    };
    if !patch.registry.is_air(&old)
        && (!can_replace_block(patch.registry, &old, id)
            || !hand
                && patch
                    .registry
                    .chunk_metadata(&old)
                    .is_none_or(|m| m.has_fluid))
    {
        return Ok(false);
    }
    patch.set(pos, BlockState::new(id).with_property("half", "lower"))?;
    patch.set(above, BlockState::new(id).with_property("half", "upper"))
}

pub(super) fn place(
    patch: &mut Patch<'_>,
    against: Pos,
    face: usize,
    id: &str,
    rotation: [f32; 2],
    secondary: bool,
) -> io::Result<Option<Pos>> {
    let id = if id == BEANS { COCOA } else { id };
    for pos in [against, offset(against, face)] {
        let Some(old) = patch.block(pos) else {
            return Ok(None);
        };
        let stack = matches!(id, PINK | WILD | LITTER)
            && *old.name() == id
            && !secondary
            && amount(&old) < 4;
        let multiple = multiface::matches(id);
        let stack = stack || (multiple && *old.name() == id && multiface::vacant(&old));
        if !stack && (*old.name() == id || !can_replace_block(patch.registry, &old, id)) {
            continue;
        }
        if matches!(id, dripleaf::SMALL | dripleaf::BIG) {
            let face = FACES[crate::redstone::gate::heading(rotation[0]) ^ 1];
            return Ok(dripleaf::place(patch, pos, id, &old, face)?.then_some(pos));
        }
        if id == SHELF || id == COCOA || multiple {
            let mut directions = crate::redstone::placement::nearest(rotation);
            if pos != against
                && let Some(i) = directions.iter().position(|&side| side == face ^ 1)
            {
                directions[..=i].rotate_right(1);
            }
            if multiple {
                return multiface::place(patch, pos, id, &old, directions);
            }
            if id == COCOA {
                let Some(d) = directions
                    .into_iter()
                    .find(|&d| d >= 2 && cocoa_support(patch, pos, d) == Some(true))
                else {
                    return Ok(None);
                };
                let pod = BlockState::new(COCOA)
                    .with_property("age", "0")
                    .with_property("facing", FACES[d]);
                return Ok(patch.set(pos, pod)?.then_some(pos));
            }
            let Some(side) = directions
                .into_iter()
                .find(|&side| side >= 2 && shelf_support(patch, pos, side ^ 1) == Some(true))
            else {
                return Ok(None);
            };
            let shelf = BlockState::new(SHELF)
                .with_property("age", "0")
                .with_property("facing", FACES[side ^ 1]);
            return Ok(patch.set(pos, shelf)?.then_some(pos));
        }
        if matches!(id, hanging::ID | hanging::SPORE) {
            if hanging::supported(patch, pos, id) != Some(true) {
                return Ok(None);
            }
            let new = if id == hanging::ID {
                hanging::state(!patch.block(offset(pos, 0)).is_some_and(|b| *b.name() == id))
            } else {
                BlockState::new(id)
            };
            return Ok(patch.set(pos, new)?.then_some(pos));
        }
        let ok = if id == ROOTS {
            shelf_support(patch, pos, 0) == Some(true)
        } else if matches!(id, BROWN | RED) {
            mushrooms::survives(patch, pos, false)?
        } else {
            soil(patch, pos, id) == Some(true)
        };
        if !ok {
            return Ok(None);
        }
        let changed = if double(id) {
            pair(patch, pos, id, true)?
        } else if id == CARPET {
            precipitation::with_level_random(|r| moss::carpet(patch, pos, r))?
        } else {
            let next = if matches!(id, PROPAGULE | ROOTS) {
                let wet = patch
                    .registry
                    .chunk_metadata(&old)
                    .and_then(|m| patch.registry.fluid_state(m.fluid_state))
                    .is_some_and(|f| f.name == "minecraft:water");
                if id == ROOTS {
                    BlockState::new(ROOTS).with_property("waterlogged", wet.to_string())
                } else {
                    propagule(false, 4, wet)
                }
            } else if stack {
                increase(&old)
            } else if matches!(id, PINK | WILD | LITTER) {
                segment(
                    id,
                    1,
                    FACES[crate::redstone::gate::heading(rotation[0]) ^ 1],
                )
            } else {
                BlockState::new(id)
            };
            patch.set(pos, next)?
        };
        return Ok(changed.then_some(pos));
    }
    Ok(None)
}

fn taller(patch: &mut Patch<'_>, pos: Pos, name: &str) -> io::Result<bool> {
    let id = if name == FERN { LARGE } else { TALL };
    if soil(patch, pos, id) != Some(true) || !air(patch, offset(pos, 1)) {
        return Ok(false);
    }
    pair(patch, pos, id, false)
}

fn spread(
    patch: &mut Patch<'_>,
    pos: Pos,
    name: &str,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let id = if name == TALL_DRY { SHORT_DRY } else { name };
    let available = |side| {
        let at = offset(pos, side);
        air(patch, at) && soil(patch, at, id) == Some(true)
    };
    let mut sides = [2usize, 5, 3, 4];
    if !sides.into_iter().any(available) {
        return Ok(false);
    }
    for end in (1..4).rev() {
        sides.swap(end, random.next_bounded(end as i32 + 1) as usize);
    }
    let Some(face) = sides.into_iter().find(|&side| available(side)) else {
        return Ok(false);
    };
    patch.set(offset(pos, face), BlockState::new(id))
}

fn grass(patch: &mut Patch<'_>, pos: Pos, random: &mut impl RandomSource) -> io::Result<bool> {
    let above = offset(pos, 1);
    if !air(patch, above) {
        return Ok(false);
    }
    'walk: for attempt in 0..128 {
        let mut at = above;
        for _ in 0..attempt / 16 {
            at[0] += random.next_bounded(3) - 1;
            at[1] += (random.next_bounded(3) - 1) * random.next_bounded(3) / 2;
            at[2] += random.next_bounded(3) - 1;
            if patch
                .block(offset(at, 0))
                .is_none_or(|s| *s.name() != "minecraft:grass_block")
                || patch
                    .block(at)
                    .and_then(|s| patch.registry.chunk_metadata(&s))
                    .is_none_or(|m| m.full_collision)
            {
                continue 'walk;
            }
        }
        let Some(old) = patch.block(at) else {
            continue;
        };
        if *old.name() == GRASS && random.next_float() < 0.1 {
            taller(patch, at, GRASS)?;
        }
        if !patch.registry.is_air(&old) || !patch.sim.dimension.build_range().contains(&at[1]) {
            continue;
        }
        let next = if random.next_float() < 0.125 {
            let p @ [x, y, z] = patch.sim.biome_cell(at);
            let Some(biome) = patch.terrain.get(&cell(p)).and_then(|c| c.biome(x, y, z)) else {
                continue;
            };
            let Some(id) = patch
                .sim
                .garden
                .flowers
                .sample(&biome.to_string_lossy(), at, random)
            else {
                continue;
            };
            state(patch.registry, id)?
        } else {
            BlockState::new(GRASS)
        };
        if *next.name() == TALL {
            pair(patch, at, TALL, false)?;
        } else {
            let schedule = *next.name() == eyeblossom::CLOSED;
            if patch.set(at, next)? && schedule {
                patch.batch.plant_ticks.push((at, eyeblossom::CLOSED, 1));
            }
        }
    }
    Ok(true)
}

pub(super) fn bonemeal(
    patch: &mut Patch<'_>,
    pos: Pos,
    current: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    let id = current.name().to_string_lossy();
    match id.as_str() {
        "minecraft:grass_block" => grass(patch, pos, random),
        hanging::ID => hanging::bonemeal(patch, pos),
        dripleaf::BIG | dripleaf::STEM | dripleaf::SMALL => {
            dripleaf::bonemeal(patch, pos, current, random)
        }
        multiface::LICHEN => multiface::fertilize(patch, pos, current, random),
        "minecraft:rooted_dirt" if air(patch, offset(pos, 0)) => {
            let below = offset(pos, 0);
            let roots = BlockState::new(ROOTS).with_property("waterlogged", "false");
            if let Some(next) = fire::spread_proposal(patch, pos, below, roots) {
                patch.set(below, next)?;
            }
            Ok(true)
        }
        "minecraft:mangrove_leaves" if air(patch, offset(pos, 0)) => {
            patch.set(offset(pos, 0), propagule(true, 0, false))
        }
        SHELF if current.property("age").is_none_or(|v| *v == "0") => patch.set(
            pos,
            BlockState::new(SHELF)
                .with_property("facing", FACES[facing(current)])
                .with_property("age", "1"),
        ),
        MOSS | PALE => moss::spread(patch, pos, &id, random),
        CARPET => moss::top(patch, pos, current, || true),
        BROWN | RED => mushrooms::grow(patch, pos, current, id == RED, random),
        pitcher::ID => pitcher::grow(patch, pos, current),
        BUSH | SHRUB | FIREFLY | TALL_DRY => spread(patch, pos, &id, random),
        SHORT_DRY => patch.set(pos, BlockState::new(TALL_DRY)),
        AZALEA | FLOWERING => saplings::fertilize_azalea(patch, pos, current, random),
        GRASS | FERN => taller(patch, pos, &id),
        PINK | WILD if amount(current) < 4 => patch.set(pos, increase(current)),
        name if matches!(name, PINK | WILD) || tall_flower(name) => {
            patch
                .drops
                .push((ground::Source::Block(pos), Item::new(name, 1)?));
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub(super) use moss::reshape;
pub(super) fn ticks(s: &BlockState) -> bool {
    *s.name() == multiface::VINE || mushrooms::ticks(s)
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if *state.name() == multiface::VINE {
        multiface::tick(patch, pos, state, random)
    } else {
        mushrooms::random_tick(patch, pos, state, random)
    }
}
