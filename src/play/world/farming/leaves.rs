//! LeavesBlock distance updates, natural decay and waterlogged placement.
use super::*;
use crate::random::RandomSource;

const DECAY: u8 = 7;

pub(super) fn is_leaf(state: &BlockState) -> bool {
    // Shape updates visit six neighbors on every edit. Most of their
    // names can be rejected directly in the palette's UTF-16 encoding.
    let name = state.name();
    name.as_utf16().ends_with(&b"_leaves".map(u16::from)) && leaf_name(&name.to_string_lossy())
}

pub(super) fn leaf_name(name: &str) -> bool {
    matches!(
        name,
        "minecraft:oak_leaves"
            | "minecraft:spruce_leaves"
            | "minecraft:birch_leaves"
            | "minecraft:jungle_leaves"
            | "minecraft:acacia_leaves"
            | "minecraft:cherry_leaves"
            | "minecraft:dark_oak_leaves"
            | "minecraft:pale_oak_leaves"
            | "minecraft:mangrove_leaves"
            | "minecraft:red_poplar_leaves"
            | "minecraft:orange_poplar_leaves"
            | "minecraft:yellow_poplar_leaves"
            | "minecraft:azalea_leaves"
            | "minecraft:flowering_azalea_leaves"
    )
}

// VanillaBlockTagsProvider delegates prevents_nearby_leaf_decay to logs,
// including the two Nether stem families and their stripped forms.
fn prevents_decay(name: &str) -> bool {
    let Some(name) = name.strip_prefix("minecraft:") else {
        return false;
    };
    let name = name.strip_prefix("stripped_").unwrap_or(name);
    matches!(
        name,
        "crimson_stem" | "warped_stem" | "crimson_hyphae" | "warped_hyphae"
    ) || matches!(
        name.strip_suffix("_log")
            .or_else(|| name.strip_suffix("_wood")),
        Some(
            "oak"
                | "dark_oak"
                | "pale_oak"
                | "birch"
                | "acacia"
                | "spruce"
                | "mangrove"
                | "poplar"
                | "jungle"
                | "cherry"
        )
    )
}

pub(super) fn distance(state: &BlockState) -> u8 {
    match state.property("distance").map(|s| s.as_utf16()) {
        Some(&[n @ 49..=55]) => n as u8 - b'0',
        _ => DECAY, // The palette can encode the default state as a bare ID.
    }
}

pub(super) fn ticks(state: &BlockState) -> bool {
    is_leaf(state)
        && distance(state) == DECAY
        && state.property("persistent").is_none_or(|v| *v == "false")
}

pub(super) fn schedules(state: &BlockState, neighbor: &BlockState) -> bool {
    // Only a log next to a leaf already at distance one skips the tick.
    is_leaf(state) && (distance(state) != 1 || !prevents_decay(&neighbor.name().to_string_lossy()))
}

fn nearest(patch: &Patch<'_>, pos: Pos) -> Option<u8> {
    let mut best = DECAY;
    let mut complete = true;
    for face in 0..6 {
        let at = offset(pos, face);
        if !(-64..320).contains(&at[1]) {
            continue;
        }
        let Some(neighbor) = patch.block(at) else {
            complete = false;
            continue;
        };
        let name = neighbor.name().to_string_lossy();
        if prevents_decay(&name) {
            return Some(1);
        }
        // Scaffolding's similarly named STABILITY_DISTANCE does not count.
        if leaf_name(&name) {
            best = best.min(distance(&neighbor) + 1);
        }
    }
    // A missing horizontal chunk may contain a closer trunk.
    complete.then_some(best)
}

pub(super) fn placement(patch: &Patch<'_>, pos: Pos, state: &BlockState) -> Option<BlockState> {
    if !is_leaf(state) {
        return None;
    }
    let old = patch.block(pos)?;
    let fluid = patch.registry.chunk_metadata(&old)?.fluid_state;
    let wet = patch.registry.fluid_state(fluid)?.name == "minecraft:water";
    Some(
        state
            .clone()
            .with_property("distance", nearest(patch, pos)?.to_string())
            .with_property("persistent", "true")
            .with_property("waterlogged", if wet { "true" } else { "false" }),
    )
}

pub(super) fn with_distance(state: &BlockState, next: u8) -> BlockState {
    let mut updated = state.clone().with_property("distance", next.to_string());
    if state.properties().is_none() {
        updated = updated
            .with_property("persistent", "false")
            .with_property("waterlogged", "false");
    }
    updated
}

pub(super) fn update_distance(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> io::Result<()> {
    if patch.settings.disable_leaf_decay || !is_leaf(state) {
        return Ok(());
    }
    if let Some(next) = nearest(patch, pos)
        && next != distance(state)
    {
        patch.set(pos, with_distance(state, next))?;
    }
    Ok(())
}

pub(super) fn random_tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if patch.settings.disable_leaf_decay
        || !ticks(state)
        || !patch.allow_decay(pos, state, None)
        || patch.block(pos).as_ref() != Some(state)
    {
        return Ok(());
    }
    decay(patch, pos, state, &mut reward_random()?)
}

/// Ravager.aiStep destroys every colliding leaf allowed by the per-block
/// hook. Delay the region snapshot until we actually encounter a leaf.
pub(in crate::play::world) fn ravager_leaves(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    id: i32,
    source: crate::play::HitMob,
    bounds: crate::registry::CollisionBox,
) -> io::Result<bool> {
    let Some(owner) = sim.owner.upgrade() else {
        return Ok(false);
    };
    let lo = bounds.min.map(|v| (v - 0.2).floor() as i32);
    let hi = bounds.max.map(|v| (v + 0.2).floor() as i32);
    let mut pending = None;
    let mut random = None;
    for z in lo[2]..=hi[2] {
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                let pos = [x, y, z];
                let key = cell(pos);
                if !owner.owns(key)
                    || !chunks.get(&key).is_some_and(|c| {
                        c.editable
                            && !c.copied
                            && c.writing.strong_count() == 0
                            && c.chunk.read().unwrap().block(x, y, z).is_some_and(is_leaf)
                    })
                {
                    continue;
                }
                let patch = pending.get_or_insert_with(|| Patch::new(sim, chunks, ground));
                let Some(old) = patch.block(pos).filter(is_leaf) else {
                    continue;
                };
                if let Some(handler) = &sim.entity_change_block_events
                    && !handler(crate::play::EntityChangeBlockEvent {
                        source: crate::play::EntityChangeSource::Mob(id, source.clone()),
                        default_cancelled: false,
                        pos,
                        new: fluid_state(&old),
                        old: old.clone(),
                        chunk: patch.terrain[&key].clone(),
                        owner: owner.clone(),
                    })
                {
                    continue;
                }
                if random.is_none() {
                    random = Some(reward_random()?);
                }
                decay(patch, pos, &old, random.as_mut().unwrap())?;
                if let Some(data) = patch.registry.block_id(&old) {
                    patch.batch.events.push((pos, 2001, data));
                }
            }
        }
    }
    let Some(patch) = pending.filter(|p| !p.batch.edits.is_empty()) else {
        return Ok(false);
    };
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, flow, None)?;
    Ok(true)
}

fn fluid_state(state: &BlockState) -> BlockState {
    if state.property("waterlogged").is_some_and(|v| *v == "true") {
        BlockState::new("minecraft:water").with_property("level", "0")
    } else {
        BlockState::new("minecraft:air")
    }
}

fn decay(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    // Level.removeBlock restores the contained fluid without a break effect.
    let replacement = fluid_state(state);
    if patch.set(pos, replacement)?
        && let Some(tables) = &patch.sim.loot
        && let Some(items) = tables.drops_with_random(patch.registry, state, None, random)
    {
        patch.drops.extend(
            items
                .into_iter()
                .map(|item| (ground::Source::Block(pos), item)),
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn leaf_tags_water_and_natural_drops() -> io::Result<()> {
    use crate::loot::{LootTables, VANILLA_LOOT};
    use crate::random::LegacyRandomSource;

    let settings = PlaySettings {
        loot: Some(Arc::new(LootTables::load(VANILLA_LOOT)?)),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let registry = patch.registry;
        let leaves = registry
            .tag_ids("minecraft:block", "minecraft:leaves")?
            .unwrap();
        let logs = registry
            .tag_ids("minecraft:block", "minecraft:prevents_nearby_leaf_decay")?
            .unwrap();
        for (id, name) in registry
            .entries("minecraft:block")
            .unwrap()
            .iter()
            .enumerate()
        {
            assert_eq!(leaf_name(name), leaves.contains(&(id as u32)), "{name}");
            assert_eq!(
                is_leaf(&BlockState::new(name.as_str())),
                leaf_name(name),
                "{name}"
            );
            assert_eq!(prevents_decay(name), logs.contains(&(id as u32)), "{name}");
        }

        let pos = [40, 64, 40];
        let root = offset(pos, 0);
        let water = BlockState::new("minecraft:water").with_property("level", "0");
        let log = BlockState::new("minecraft:stripped_warped_hyphae");
        patch.set(root, log.clone())?;
        patch.set(pos, water.clone())?;
        let placed = placement(patch, pos, &BlockState::new("minecraft:oak_leaves")).unwrap();
        assert_eq!(distance(&placed), 1);
        assert!(!schedules(&placed, &log));
        patch.set(pos, placed.clone())?;
        patch.set(root, BlockState::new("minecraft:air"))?;
        update_distance(patch, pos, &placed)?;
        let isolated = patch.block(pos).unwrap();
        assert_eq!(distance(&isolated), DECAY);
        assert!(!ticks(&isolated));
        let natural = isolated.with_property("persistent", "false");
        assert!(ticks(&natural));
        patch.set(pos, natural.clone())?;
        // Oak's three empty-tool rolls pick a sapling, no sticks and no apple.
        decay(patch, pos, &natural, &mut LegacyRandomSource::new(4640))?;
        assert_eq!(patch.block(pos), Some(water));
        assert!(patch.batch.events.is_empty());
        assert!(
            matches!(patch.drops.as_slice(), [(ground::Source::Block(at), item)]
            if *at == pos && item.id == "minecraft:oak_sapling" && item.count == 1)
        );
        Ok(())
    })
}
