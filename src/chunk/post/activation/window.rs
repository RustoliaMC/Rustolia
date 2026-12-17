//! Validate one ordered stream before publishing any of its destinations.

use super::{
    BTreeSet, BlockState, Change, ChunkData, ChunkIds, Kind, MAX_MARKS, MAX_TICKS, Plan, SECTIONS,
    StateId, Tag, Tick, invalid, io, saved_tick,
};
use crate::registry;
use std::collections::BTreeMap;

mod water;

type Pos = [i32; 3];
type Key = (Kind, Pos);
const MAX_COLUMNS: usize = 9;

struct Window<'a> {
    inputs: &'a [&'a ChunkData],
    marks: Vec<Pos>,
    passive: [bool; MAX_COLUMNS],
}

#[derive(Default)]
struct Writes {
    bubbles: BTreeSet<Pos>,
    pockets: water::Pockets,
    removals: BTreeSet<Pos>,
    reduced_lichen: BTreeMap<Pos, BlockState>,
    // A face callback can schedule an unmarked neighbor. A later visit to
    // an already written segment can schedule both block and fluid ticks.
    callbacks: BTreeSet<Key>,
    // Even an inert face or a tick already in the receiver's queue needs
    // to be present during the planner's neighbor checks.
    contacted: [bool; MAX_COLUMNS],
}

pub(super) fn stage(
    inputs: &[&ChunkData],
    changes: &[Change],
    plan: &Plan,
    map: impl Fn(StateId) -> Option<u32>,
) -> io::Result<Vec<ChunkData>> {
    let window = Window::new(inputs)?;
    let writes = window.writes(changes, map)?;
    for (slot, passive) in window.passive.iter().enumerate() {
        if *passive && !writes.contacted[slot] {
            return Err(invalid("unrelated mark-free terrain destination"));
        }
    }
    let mut output = window.queues(plan, &writes)?;
    for change in changes {
        let [x, y, z] = change.position;
        let data = &mut output[window.destination(change.position)?];
        if let Some(state) = writes.reduced_lichen.get(&change.position) {
            // Surviving dry lichen retains the same light and height predicates.
            // A complete removal goes through set_block below instead.
            data.at_mut(x, y, z)
                .and_then(|section| section.replace_block(x, y, z, state))
                .map_err(io::Error::other)?;
            data.block_revision = data.block_revision.wrapping_add(1);
            continue;
        }
        let state = if writes.pockets.is_target(change.position) {
            // The new fluid changes both light and live height predicates.
            BlockState::new("minecraft:water").with_property("level", "1")
        } else if writes.removals.contains(&change.position) {
            BlockState::new("minecraft:air")
        } else {
            BlockState::new("minecraft:bubble_column")
        };
        data.set_block(x, y, z, state).map_err(io::Error::other)?;
    }
    for chunk in &mut output {
        chunk.fields.insert(
            "PostProcessing",
            Tag::List(vec![Tag::List(Vec::new()); SECTIONS]),
        );
    }
    Ok(output)
}

impl<'a> Window<'a> {
    fn new(inputs: &'a [&'a ChunkData]) -> io::Result<Self> {
        if !(1..=MAX_COLUMNS).contains(&inputs.len()) {
            return Err(invalid("invalid terrain window size"));
        }
        let mut marks = Vec::new();
        let mut passive = [false; MAX_COLUMNS];
        for (index, input) in inputs.iter().enumerate() {
            let pos = input.pos();
            if ![pos.x, pos.z]
                .into_iter()
                .all(|v| (-1_875_000..1_875_000).contains(&v))
                || inputs[..index].iter().any(|other| {
                    let prior = other.pos();
                    pos == prior || pos.x.abs_diff(prior.x) > 2 || pos.z.abs_diff(prior.z) > 2
                })
            {
                return Err(invalid("invalid terrain window coordinates"));
            }
            let rows = input
                .terrain_window_marks()
                .ok_or_else(|| invalid("invalid terrain marks"))?;
            let start = marks.len();
            for (section, row) in (-4..20).zip(rows) {
                marks.extend(row.into_iter().map(|packed| {
                    let v = i32::from(packed);
                    [
                        pos.x * 16 + (v & 15),
                        section * 16 + ((v >> 4) & 15),
                        pos.z * 16 + (v >> 8),
                    ]
                }));
            }
            passive[index] = marks.len() == start;
        }
        Ok(Self {
            inputs,
            marks,
            passive,
        })
    }

    // ChunkData::at uses arithmetic shifts, including west/north of zero.
    fn destination(&self, [x, y, z]: Pos) -> io::Result<usize> {
        self.inputs
            .iter()
            .position(|data| data.at(x, y, z).is_some())
            .ok_or_else(|| invalid("terrain destination outside window"))
    }

    /// Match bases and known-shape edits to marks in the supplied order.
    /// A mark seen before its column forms cannot authorize a later revisit.
    fn writes(
        &self,
        changes: &[Change],
        map: impl Fn(StateId) -> Option<u32>,
    ) -> io::Result<Writes> {
        if changes.len() > self.inputs.len() * MAX_MARKS {
            return Err(invalid("too many terrain changes"));
        }
        if changes.is_empty() {
            return Ok(Writes::default());
        }
        let mut writes = Writes {
            pockets: water::Pockets::discover(self, changes, &map)?,
            ..Writes::default()
        };
        let mut remaining = changes.iter().peekable();
        for &at in &self.marks {
            if writes.bubbles.contains(&at) {
                writes.pockets.attempts += 7;
                writes.callbacks.insert((Kind::Water, at));
                writes.callbacks.insert((Kind::BubbleColumn, at));
                continue;
            }
            if let Some(target) = writes.pockets.visit(self, at)? {
                if remaining
                    .next()
                    .is_none_or(|change| change.position != target)
                {
                    return Err(invalid("repeated or disordered water source"));
                }
                writes.callbacks.insert((Kind::FlowingWater, target));
                writes.callbacks.insert((Kind::Water, at));
                continue;
            }
            if remaining.peek().is_none_or(|change| change.position != at) {
                continue;
            }
            let mut next = at;
            loop {
                let change = remaining
                    .next()
                    .filter(|change| change.position == next)
                    .ok_or_else(|| invalid("incomplete or disordered bubble column"))?;
                if !self.validate_change(change, &map, next == at, &mut writes)? {
                    break;
                }
                next[1] += 1;
            }
        }
        if remaining.next().is_some() {
            return Err(invalid("unmarked or disordered terrain replacement"));
        }
        Ok(writes)
    }

    /// Returns true when another contiguous source above must also change.
    fn validate_change(
        &self,
        change: &Change,
        map: &impl Fn(StateId) -> Option<u32>,
        first: bool,
        writes: &mut Writes,
    ) -> io::Result<bool> {
        let pos @ [x, y, z] = change.position;
        if !(-63..319).contains(&y) {
            return Err(invalid("out of range terrain replacement"));
        }
        let data = self.inputs[self.destination(pos)?];
        let registry = registry_of(data)?;
        let (before, state) = state_at(data, pos)?;
        if map(change.before) != Some(before)
            || data.find_block_entity_id(pos, "minecraft:air")?.is_some()
        {
            return Err(invalid("stale terrain replacement"));
        }
        let after = map(change.after).ok_or_else(|| invalid("missing terrain mapping"))?;
        if state.name == "minecraft:glow_lichen" {
            if !first || writes.removals.contains(&pos) || writes.reduced_lichen.contains_key(&pos)
            {
                return Err(invalid("unmarked or repeated lichen replacement"));
            }
            if let Some(reduced) = verified_lichen(registry, before, after)? {
                writes.reduced_lichen.insert(pos, reduced);
            } else {
                writes.removals.insert(pos);
            }
            return Ok(false);
        }
        if matches!(
            state.name.as_str(),
            "minecraft:brown_mushroom" | "minecraft:red_mushroom"
        ) {
            if !first
                || Some(after) != registry.default_block_state("minecraft:air")
                || !writes.removals.insert(pos)
            {
                return Err(invalid("invalid marked mushroom removal"));
            }
            // Known-shape removal sends no callbacks, including at the edge.
            return Ok(false);
        }
        if !source_water(state)
            || registry.block_state_id("minecraft:bubble_column", &[("drag", "true")])
                != Some(after)
            || registry.default_block_state("minecraft:bubble_column") != Some(after)
            || !writes.bubbles.insert(pos)
        {
            return Err(invalid("invalid bubble column replacement"));
        }
        let below = [x, y - 1, z];
        if first && state_at(data, below)?.1.name != "minecraft:magma_block" {
            return Err(invalid("unsupported bubble column base"));
        }
        let above = [x, y + 1, z];
        for neighbor in [
            [x - 1, y, z],
            [x + 1, y, z],
            [x, y, z - 1],
            [x, y, z + 1],
            below,
            above,
        ] {
            let slot = self.destination(neighbor)?;
            writes.contacted[slot] = true;
            let target = self.inputs[slot];
            let (_, original) = state_at(target, neighbor)?;
            let kind = if writes.bubbles.contains(&neighbor) || source_water(original) {
                Kind::Water
            } else {
                let name = if writes.removals.contains(&neighbor) {
                    "minecraft:air"
                } else {
                    &original.name
                };
                match name {
                    "minecraft:gravel" => Kind::Gravel,
                    "minecraft:sand" => Kind::Sand,
                    "minecraft:magma_block" if neighbor == below => continue,
                    "minecraft:air" | "minecraft:cave_air" if !first || neighbor == above => {
                        continue;
                    }
                    _ if inert_neighbor(name) => continue,
                    _ => return Err(invalid("unsupported bubble column neighbor")),
                }
            };
            writes.callbacks.insert((kind, neighbor));
            writes.pockets.attempts += 1;
        }
        Ok(source_water(state_at(data, above)?.1))
    }

    fn queues(&self, plan: &Plan, writes: &Writes) -> io::Result<Vec<ChunkData>> {
        // Attempts include skipped duplicates. Each source and changed segment
        // can notify six faces, plus one block request on a bubble revisit.
        let count = self.marks.len();
        let repeats = if writes.bubbles.is_empty() { 0 } else { count };
        if plan.attempts as usize > 6 * (count + writes.bubbles.len()) + repeats
            || plan.ticks.len() > plan.attempts as usize
        {
            return Err(invalid("too many terrain tick attempts"));
        }
        let mut pending = self
            .inputs
            .iter()
            .map(|input| {
                input
                    .terrain_tick_keys()
                    .ok_or_else(|| invalid("invalid terrain tick queue"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        writes.pockets.check_queue(self, plan, &pending)?;
        let mut sources = self.marks.iter();
        let mut output: Vec<ChunkData> = self.inputs.iter().copied().cloned().collect();
        let mut previous = None;
        for tick in &plan.ticks {
            if tick.order >= plan.attempts || previous.is_some_and(|prior| tick.order <= prior) {
                return Err(invalid("invalid terrain tick order"));
            }
            previous = Some(tick.order);
            let slot = self.destination(tick.position)?;
            if writes.removals.contains(&tick.position)
                || writes.reduced_lichen.contains_key(&tick.position)
            {
                return Err(invalid("unexpected tick for known-shape edit"));
            }
            let key = (tick.kind, tick.position);
            let notified = writes.callbacks.contains(&key);
            if !notified
                && (self.passive[slot]
                    || matches!(tick.kind, Kind::BubbleColumn | Kind::FlowingWater))
            {
                return Err(invalid("unverified terrain callback"));
            }
            if !pending[slot].insert(key) {
                continue;
            }
            if !notified
                && (!sources.any(|&at| at == tick.position)
                    || !ordinary_tick(self.inputs[slot], tick)?)
            {
                return Err(invalid("terrain tick does not follow its source marks"));
            }
            let queue = match tick.kind {
                Kind::Water | Kind::FlowingWater => "fluid_ticks",
                Kind::Gravel | Kind::Sand | Kind::BubbleColumn => "block_ticks",
            };
            let Some(Tag::List(rows)) = output[slot].fields.get_mut(queue) else {
                return Err(invalid("missing terrain tick queue"));
            };
            if rows.len() >= MAX_TICKS {
                return Err(invalid("terrain tick queue full"));
            }
            rows.push(saved_tick(tick));
        }
        Ok(output)
    }
}

fn registry_of(data: &ChunkData) -> io::Result<&registry::RegistrySnapshot> {
    data.live_blocks
        .as_ref()
        .map(|live| live.registry())
        .ok_or_else(|| invalid("unbound terrain"))
}

fn state_at(data: &ChunkData, [x, y, z]: Pos) -> io::Result<(u32, &registry::BlockState)> {
    let registry = registry_of(data)?;
    let id = data
        .block(x, y, z)
        .and_then(|state| registry.block_id(state))
        .ok_or_else(|| invalid("missing terrain state"))?;
    let state = registry
        .block_state(id)
        .ok_or_else(|| invalid("unknown terrain state"))?;
    Ok((id, state))
}

fn source_water(state: &registry::BlockState) -> bool {
    state.name == "minecraft:water" && state.pairs().any(|pair| pair == ("level", "0"))
}

fn verified_lichen(
    registry: &registry::RegistrySnapshot,
    before: u32,
    after: u32,
) -> io::Result<Option<BlockState>> {
    let original = registry
        .block_state(before)
        .ok_or_else(|| invalid("unknown lichen source"))?;
    let target = registry
        .block_state(after)
        .ok_or_else(|| invalid("unknown lichen target"))?;
    let old = registry
        .block_metadata(before)
        .ok_or_else(|| invalid("unknown lichen metadata"))?;
    let new = registry
        .block_metadata(after)
        .ok_or_else(|| invalid("unknown lichen metadata"))?;
    if old.has_fluid || new.has_fluid || old.is_air {
        return Err(invalid("invalid dry lichen metadata"));
    }
    let Some(reduced) = lichen_loss(original, target)? else {
        if registry.default_block_state("minecraft:air") != Some(after) || !new.is_air {
            return Err(invalid("invalid dry lichen removal"));
        }
        return Ok(None);
    };
    if new.is_air
        || old.blocks_motion != new.blocks_motion
        || old.blocks_motion_no_leaves != new.blocks_motion_no_leaves
        || old.propagates_skylight_down != new.propagates_skylight_down
        || !old.same_light(new)
        || registry.block_id(&reduced) != Some(after)
    {
        return Err(invalid("incompatible dry lichen metadata"));
    }
    Ok(Some(reduced))
}

fn dry_faces(state: &registry::BlockState) -> Option<u8> {
    const FACES: [&str; 6] = ["west", "east", "north", "south", "down", "up"];
    if state.name != "minecraft:glow_lichen"
        || state.properties.len() != 7
        || !state.pairs().any(|pair| pair == ("waterlogged", "false"))
    {
        return None;
    }
    let mut mask = 0;
    for (index, face) in FACES.into_iter().enumerate() {
        match state.pairs().find(|&(key, _)| key == face)?.1 {
            "true" => mask |= 1 << index,
            "false" => {}
            _ => return None,
        }
    }
    (mask != 0).then_some(mask)
}

/// The provider checks the supporting neighbors on its complete read set.
/// Here the registry must prove strict face loss without a fluid transition.
pub(super) fn lichen_loss(
    before: &registry::BlockState,
    after: &registry::BlockState,
) -> io::Result<Option<BlockState>> {
    let attached = dry_faces(before).ok_or_else(|| invalid("invalid dry lichen source"))?;
    if after.name == "minecraft:air" && after.properties.is_empty() {
        return Ok(None);
    }
    let retained = dry_faces(after).ok_or_else(|| invalid("invalid dry lichen target"))?;
    if retained == attached || retained & !attached != 0 {
        return Err(invalid("expected strict dry lichen face loss"));
    }
    let mut block = BlockState::new(after.name.as_str());
    for (key, value) in after.pairs() {
        block = block.with_property(key, value);
    }
    Ok(Some(block))
}

fn ordinary_tick(data: &ChunkData, tick: &Tick) -> io::Result<bool> {
    // The queue-only API also accepts unbound snapshots. Production activation
    // has a registry, so check that the marked source can issue this request.
    if !data.has_live_blocks() {
        return Ok(true);
    }
    let (_, state) = state_at(data, tick.position)?;
    Ok(match tick.kind {
        Kind::Gravel | Kind::Sand => state.name == tick.kind.id(),
        Kind::Water => {
            state.name == "minecraft:glow_lichen"
                && state.pairs().any(|pair| pair == ("waterlogged", "true"))
        }
        Kind::BubbleColumn | Kind::FlowingWater => false,
    })
}

// Only the verified 26.3 inert neighbors and caps from the activation planner.
// A newly supported provider shape needs a matching host check.
fn inert_neighbor(name: &str) -> bool {
    matches!(
        name,
        "minecraft:ice"
            | "minecraft:stone"
            | "minecraft:deepslate"
            | "minecraft:tuff"
            | "minecraft:sandstone"
            | "minecraft:diorite"
            | "minecraft:granite"
            | "minecraft:andesite"
            | "minecraft:dirt"
            | "minecraft:clay"
            | "minecraft:coal_ore"
            | "minecraft:iron_ore"
            | "minecraft:packed_ice"
            | "minecraft:blue_ice"
            | "minecraft:lapis_ore"
            | "minecraft:copper_ore"
            | "minecraft:diamond_ore"
            | "minecraft:emerald_ore"
            | "minecraft:gold_ore"
            | "minecraft:redstone_ore"
            | "minecraft:deepslate_coal_ore"
            | "minecraft:deepslate_copper_ore"
            | "minecraft:deepslate_diamond_ore"
            | "minecraft:deepslate_emerald_ore"
            | "minecraft:deepslate_gold_ore"
            | "minecraft:deepslate_iron_ore"
            | "minecraft:deepslate_lapis_ore"
            | "minecraft:deepslate_redstone_ore"
            | "minecraft:nether_gold_ore"
            | "minecraft:nether_quartz_ore"
            | "minecraft:moss_block"
            | "minecraft:smooth_basalt"
            | "minecraft:calcite"
            | "minecraft:amethyst_block"
            | "minecraft:budding_amethyst"
            | "minecraft:sulfur"
            | "minecraft:cinnabar"
            | "minecraft:spruce_log"
    )
}
