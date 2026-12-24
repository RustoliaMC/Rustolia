//! Shared WeatheringCopper state transitions for lightning, random ticks,
//! HoneycombItem and BlockTransformers.AXE.
use super::*;
use crate::random::RandomSource;

// WeatheringCopper.NEXT_BY_BLOCK. Only the solid copper block changes
// its suffix at the first oxidation step.
#[derive(Clone, Copy)]
pub(super) struct Copper {
    pub(super) family: &'static str,
    pub(super) stage: usize,
    pub(super) waxed: bool,
}
const STAGES: [&str; 4] = ["", "exposed_", "weathered_", "oxidized_"];
const FAMILIES: [&str; 15] = [
    "copper",
    "cut_copper",
    "chiseled_copper",
    "cut_copper_slab",
    "cut_copper_stairs",
    "copper_door",
    "copper_trapdoor",
    "copper_bars",
    "copper_grate",
    "copper_bulb",
    "copper_lantern",
    "copper_chest",
    "copper_golem_statue",
    "lightning_rod",
    "copper_chain",
];
impl Copper {
    pub(super) fn from_state(state: &BlockState) -> Option<Self> {
        use std::sync::OnceLock;
        // Moonrise indexes palette entries. Reuse their UTF-16 names when
        // scanning neighbors rather than allocating a string at each cell.
        static ALL: OnceLock<HashMap<crate::nbt::NbtString, Copper>> = OnceLock::new();
        ALL.get_or_init(|| {
            let mut entries = HashMap::with_capacity(FAMILIES.len() * STAGES.len() * 2);
            for family in FAMILIES {
                for stage in 0..STAGES.len() {
                    for waxed in [false, true] {
                        let metal = Copper {
                            family,
                            stage,
                            waxed,
                        };
                        entries.insert(metal.name().into(), metal);
                    }
                }
            }
            entries
        })
        .get(state.name())
        .copied()
    }

    pub(super) fn name(self) -> String {
        let wax = if self.waxed { "waxed_" } else { "" };
        if self.stage == 0 && self.family == "copper" {
            format!("minecraft:{wax}copper_block")
        } else {
            format!("minecraft:{wax}{}{}", STAGES[self.stage], self.family)
        }
    }

    pub(super) fn state(self, old: &BlockState, stage: usize, waxed: bool) -> BlockState {
        old.clone().with_name(
            Copper {
                stage,
                waxed,
                ..self
            }
            .name(),
        )
    }

    pub(super) fn companion(self, pos: Pos, state: &BlockState) -> Option<Pos> {
        match self.family {
            "copper_door" => {
                let upper = state.property("half").is_some_and(|v| *v == "upper");
                Some(offset(pos, usize::from(!upper)))
            }
            "copper_chest" => {
                // CopperChestBlock inherits ChestBlock's facing and type.
                crate::chunk::ChestPair::from_half(pos, state)?.partner(pos)
            }
            _ => None,
        }
    }

    // Verify all destinations before the first write. A missing partner or
    // a different owner must not break a double chest or drop a door half.
    fn writable(self, patch: &Patch<'_>, pos: Pos) -> bool {
        let key = cell(pos);
        if patch.writing.contains(&key)
            || !patch.sim.dimension.build_range().contains(&pos[1])
            || !patch.sim.owner.upgrade().is_some_and(|o| o.owns(key))
        {
            return false;
        }
        let Some(chunk) = patch.terrain.get(&key) else {
            return false;
        };
        let id = match self.family {
            "copper_chest" => "minecraft:chest",
            "copper_golem_statue" => "minecraft:copper_golem_statue",
            _ => return true,
        };
        chunk.find_block_entity_id(pos, id).is_ok()
    }

    pub(super) fn apply(
        self,
        patch: &mut Patch<'_>,
        pos: Pos,
        old: &BlockState,
        new: BlockState,
    ) -> io::Result<bool> {
        if old == &new || !self.writable(patch, pos) || patch.registry.block_id(&new).is_none() {
            return Ok(false);
        }
        let next = Self::from_state(&new);
        let other = self.companion(pos, old);
        if next.is_none_or(|n| n.family != self.family) {
            // A BlockFormEvent may substitute an ordinary block. Never
            // synthesize a block entity or discard an existing one here.
            if other.is_some()
                || patch
                    .registry
                    .chunk_metadata(old)
                    .is_none_or(|m| m.has_block_entity)
                || patch
                    .registry
                    .chunk_metadata(&new)
                    .is_none_or(|m| m.has_block_entity)
            {
                return Ok(false);
            }
            if patch.set(pos, new)? {
                patch
                    .batch
                    .notify_neighbors
                    .push(patch.batch.edits.len() - 1);
                return Ok(true);
            }
            return Ok(false);
        }
        if other != self.companion(pos, &new) {
            return Ok(false);
        }
        let pair = if let Some(at) = other {
            let Some(mate) = patch.block(at) else {
                return Ok(false);
            };
            if mate.name() != old.name()
                || self.companion(at, &mate) != Some(pos)
                || !self.writable(patch, at)
            {
                return Ok(false);
            }
            let replacement = if self.family == "copper_door" {
                // DoorBlock.updateShape copies everything except HALF.
                new.clone()
                    .with_property("half", if at[1] > pos[1] { "upper" } else { "lower" })
            } else {
                // CopperChestBlock.updateShape retains TYPE and WATERLOGGED.
                let pair = crate::chunk::ChestPair::from_half(pos, old);
                if pair != crate::chunk::ChestPair::from_half(at, &mate)
                    || pair
                        != crate::chunk::ChestPair::from_half(
                            pos,
                            &new.clone().with_name(old.name().clone()),
                        )
                {
                    return Ok(false);
                }
                mate.with_name(new.name().clone())
            };
            if patch.registry.block_id(&replacement).is_none() {
                return Ok(false);
            }
            Some((at, replacement))
        } else {
            None
        };
        for (at, replacement) in std::iter::once((pos, new)).chain(pair) {
            // Both halves retain the same block entity type. Change only
            // the palette, keeping contents, loot seed and opaque NBT.
            let chunk = Arc::make_mut(patch.terrain.get_mut(&cell(at)).unwrap());
            let prior = chunk
                .set_block(at[0], at[1], at[2], replacement.clone())
                .map_err(io::Error::other)?;
            if prior != replacement {
                patch.batch.notify_neighbors.push(patch.batch.edits.len());
                patch.batch.edits.push(Edit {
                    pos: at,
                    old: prior,
                    new: replacement,
                    revision: chunk.block_revision(),
                    fire_delay: None,
                    thawed: false,
                });
            }
        }
        Ok(true)
    }
}

pub(super) fn weathering(state: &BlockState) -> Option<Copper> {
    Copper::from_state(state).filter(|c| !c.waxed && c.stage + 1 < STAGES.len())
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    chunks: &Chunks,
    pos: Pos,
    old: &BlockState,
    metal: Copper,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    // All halves are in the ticking palette but only one draws a chance.
    if metal.family == "copper_door" && old.property("half").is_some_and(|h| *h == "upper") {
        return Ok(());
    }
    if metal.family == "copper_chest"
        && (old.property("type").is_some_and(|t| *t == "right")
            || chunks[&cell(pos)].lids.contains_key(&pos)
            || !matches!(
                patch.terrain[&cell(pos)].find_block_entity_id(pos, "minecraft:chest"),
                Ok(Some(_))
            ))
    {
        return Ok(());
    }
    if random.next_float() >= 0.05688889 {
        return Ok(());
    }

    // ChangeOverTimeBlock scans all unwaxed families in a Manhattan
    // radius of four. A younger neighbor suppresses even the second draw.
    let mut same = 0;
    let mut older = 0;
    let range = patch.sim.dimension.build_range();
    for dy in -4i32..=4 {
        let y = pos[1] + dy;
        if !range.contains(&y) {
            continue;
        }
        let span = 4 - dy.abs();
        for dx in -span..=span {
            let width = span - dx.abs();
            for dz in -width..=width {
                if [dx, dy, dz] == [0; 3] {
                    continue;
                }
                let x = pos[0] + dx;
                let z = pos[2] + dz;
                let Some(state) = patch
                    .terrain
                    .get(&cell([x, y, z]))
                    .and_then(|chunk| chunk.block(x, y, z))
                else {
                    // An unowned column cannot prove absence of younger copper.
                    return Ok(());
                };
                if let Some(found) = Copper::from_state(state).filter(|c| !c.waxed) {
                    match found.stage.cmp(&metal.stage) {
                        std::cmp::Ordering::Less => return Ok(()),
                        std::cmp::Ordering::Equal => same += 1,
                        std::cmp::Ordering::Greater => older += 1,
                    }
                }
            }
        }
    }
    let ratio = (older + 1) as f32 / (older + same + 1) as f32;
    let chance = ratio * ratio * if metal.stage == 0 { 0.75 } else { 1.0 };
    if random.next_float() >= chance {
        return Ok(());
    }

    let mut new = metal.state(old, metal.stage + 1, false);
    if let Some(handler) = &patch.sim.form_events {
        let Some(owner) = patch.sim.owner.upgrade() else {
            return Ok(());
        };
        let Some(approved) = handler(FormEvent {
            snow_golem: None,
            wither_rose: None,
            player: None,
            pos,
            old: old.clone(),
            new,
            chunk: patch.terrain[&cell(pos)].clone(),
            owner,
        }) else {
            return Ok(());
        };
        new = approved;
    }
    metal.apply(patch, pos, old, new)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum CopperUse {
    Wax,
    Scrape,
    Unwax,
}

impl CopperUse {
    pub(in crate::play) fn applies(old: &BlockState, item: &str, secondary: bool) -> bool {
        Copper::from_state(old).is_some_and(|metal| {
            (secondary || metal.family != "copper_chest") && Self::action(metal, item).is_some()
        })
    }

    fn action(metal: Copper, item: &str) -> Option<Self> {
        if item == "minecraft:honeycomb" {
            return (!metal.waxed).then_some(Self::Wax);
        }
        if !item.starts_with("minecraft:") || !item.ends_with("_axe") {
            return None;
        }
        if metal.waxed {
            Some(Self::Unwax)
        } else {
            (metal.stage > 0).then_some(Self::Scrape)
        }
    }

    pub(super) fn interact(
        patch: &mut Patch<'_>,
        player: [u8; 16],
        pos: Pos,
        old: &BlockState,
        item: &Item,
    ) -> io::Result<FarmResult> {
        let Some(metal) = Copper::from_state(old) else {
            return Ok(FarmResult::Pass);
        };
        let Some(action) = Self::action(metal, &item.id) else {
            return Ok(FarmResult::Pass);
        };
        if crate::menu::metadata(patch.registry, item).is_err()
            || (action != Self::Wax && item.count != 1)
        {
            return Ok(FarmResult::Denied);
        }
        let stage = metal.stage - usize::from(action == Self::Scrape);
        let mut new = metal.state(old, stage, action == Self::Wax);
        // The axe's CopyPropertiesProvider refreshes neighbor-dependent
        // shapes before calling the player EntityChangeBlockEvent.
        if action != Self::Wax {
            let registry = patch.registry;
            let read = |at| registry.block_id(&patch.block(at)?);
            if metal.family == "copper_bars" {
                let wet = old.property("waterlogged").is_some_and(|v| *v == "true");
                let Some(shaped) = crate::redstone::fence::placement(
                    registry,
                    &new.name().to_string_lossy(),
                    wet,
                    |face| read(offset(pos, face)),
                ) else {
                    return Ok(FarmResult::Denied);
                };
                new = shaped;
            } else if metal.family == "cut_copper_stairs" {
                let Some(state) = registry
                    .block_id(&new)
                    .and_then(|id| registry.block_state(id))
                else {
                    return Ok(FarmResult::Denied);
                };
                let Some(shape) = crate::redstone::placement::stair_shape(pos, state, |at| {
                    registry.block_state(read(at)?)
                }) else {
                    return Ok(FarmResult::Denied);
                };
                new = new.with_property("shape", shape);
            }
        }
        if let Some(handler) = &patch.sim.entity_change_block_events {
            let Some(owner) = patch.sim.owner.upgrade() else {
                return Ok(FarmResult::Denied);
            };
            if !handler(crate::play::EntityChangeBlockEvent {
                source: crate::play::EntityChangeSource::Player(player),
                default_cancelled: false,
                pos,
                old: old.clone(),
                new: new.clone(),
                chunk: patch.terrain[&cell(pos)].clone(),
                owner,
            }) {
                return Ok(FarmResult::Denied);
            }
        }
        Ok(if metal.apply(patch, pos, old, new)? {
            FarmResult::Copper(action)
        } else {
            FarmResult::Denied
        })
    }

    pub(super) fn queue_vibrations(patch: &mut Patch<'_>, pos: Pos, actor: i32) {
        let companion = patch.batch.edits.first().and_then(|edit| {
            let metal = Copper::from_state(&edit.old)?;
            (metal.family == "copper_chest")
                .then(|| metal.companion(pos, &edit.old))
                .flatten()
        });
        for at in std::iter::once(pos).chain(companion) {
            if patch.batch.edits.iter().any(|edit| edit.pos == at) {
                patch
                    .batch
                    .vibrations
                    .push((at, "minecraft:block_change", Some(actor)));
            }
        }
    }

    pub(super) fn effects(self, patch: &Patch<'_>, loaded: &Loaded, actor: i32) -> io::Result<()> {
        let (sound, event) = match self {
            Self::Wax => ("minecraft:item.honeycomb.wax_on", 3003),
            Self::Scrape => ("minecraft:item.axe.scrape", 3005),
            Self::Unwax => ("minecraft:item.axe.wax_off", 3004),
        };
        let sound = patch
            .registry
            .id("minecraft:sound_event", sound)
            .ok_or_else(|| invalid("missing copper sound"))?;
        let pos = patch.batch.edits[0].pos;
        // Both chest halves emit particles. HoneycombItem repeats its
        // sound at the original click, whereas an axe only sounds once.
        if self != Self::Wax {
            loaded.effects.block_sound(pos, sound, 1., 1., Some(actor));
        }
        for edit in &patch.batch.edits {
            if edit.pos != pos
                && Copper::from_state(&edit.old).is_none_or(|metal| metal.family != "copper_chest")
            {
                continue;
            }
            effects::level_except(&patch.sim.players, edit.pos, event, 0, Some(actor));
            if self == Self::Wax {
                loaded.effects.block_sound(pos, sound, 1., 1., Some(actor));
            }
        }
        Ok(())
    }
}
