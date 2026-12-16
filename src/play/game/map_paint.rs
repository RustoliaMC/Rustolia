//! MapItem.update samples only already-visible chunk publications. No
//! terrain generation, chunk IO, or cross-region reads are needed to paint.
use super::*;
use crate::chunk::ChunkData;
use crate::level::BuiltinDimension;
use crate::maps::{
    MapData,
    colors::{self, Colors},
};
use std::collections::HashMap;
use std::sync::Weak;

impl Player {
    pub(super) fn use_empty_map(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<bool> {
        let Some(held) = self.inventory[slot]
            .as_ref()
            .filter(|s| s.id == "minecraft:map")
        else {
            return Ok(false);
        };
        let Some(store) = &session.world.maps else {
            return Ok(true);
        };
        if self.waiting || self.has_transient_items() || self.life.active.is_some() {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        let sound = session
            .registry
            .id(
                "minecraft:sound_event",
                "minecraft:ui.cartography_table.take_result",
            )
            .ok_or_else(|| invalid("missing cartography sound"))?;
        let [x, _, z] = self.pose.pos;
        let mut map = Item::new("filled_map", 1)?;
        map.set_map_id(store.create_in(
            x.floor() as i32,
            z.floor() as i32,
            session.world.dimension(),
        )?)?;
        session
            .world
            .effects
            .player_source_sound(self.pose.pos, sound, session.slot.id);
        if let Some(event) = session.world.map_filled_events.clone() {
            let uuid = session.slot.profile_id;
            let original = held.clone();
            let created = map.clone();
            // EmptyMapItem copies the original for the event before consume,
            // but listeners inspecting the player's hand see the remainder.
            // Leave the live inventory intact until exchange can settle it.
            if session.player_details && self.abilities.mode != GameMode::Creative {
                let mut inventory = self.inventory.clone();
                inventory[slot] = held.count.checked_sub(1).filter(|&n| n > 0).map(|count| {
                    let mut remainder = held.clone();
                    remainder.count = count;
                    remainder
                });
                session.slot.refresh_details(roster::DetailSource {
                    inventory: &inventory,
                    ..self.details()
                });
            }
            // Paper's callback is non-cancellable. Retain the assigned
            // map when the result is outside the host's item subset.
            if let Some(edited) = session
                .slot
                .on_owner(&session.world.live, move || event(uuid, original, created))?
                && edited.map_id() == map.map_id()
                && edited.map_post_processing().is_none()
                && crate::drops::stack_limit(&edited, session.registry).is_ok()
            {
                map = edited;
            }
        }
        if held.count == 1 && self.abilities.mode != GameMode::Creative {
            let original = held.clone();
            self.swing_interaction(session, slot == 40, true)?;
            self.inventory[slot] = Some(map);
            self.stats
                .increment(session, statistics::USED, &original.id, 1);
            self.complete_item_action(session, slot, &original, None)?;
            session.flush()?;
            self.force_held_slot(session, slot)?;
            session.refresh(self)?;
            return Ok(true);
        }
        // With another map still in the hand the new stack goes to an
        // empty inventory slot or is dropped by the existing exchange path.
        self.exchange_used_item(session, slot, Some(map))
    }
}

#[derive(Default)]
pub(super) struct Painter {
    last: Option<i64>,
    steps: HashMap<i32, u8>,
    chunks: HashMap<ChunkPos, Surface>,
}

#[derive(Clone, Copy, Default)]
struct Sample {
    height: i32,
    depth: i32,
    color: u8,
}

struct Surface {
    snapshot: Weak<ChunkData>,
    columns: Box<[Sample; 256]>,
    ceiling: Option<[u8; 2]>,
}

impl Surface {
    // Translate each palette once per publication. A copied chunk with an
    // unknown palette entry cannot be interpreted as ordinary air.
    fn new(
        snapshot: &Arc<ChunkData>,
        registry: &RegistrySnapshot,
        colors: &Colors,
        copied: bool,
    ) -> Option<Self> {
        Self::in_level(
            snapshot,
            registry,
            colors,
            copied,
            BuiltinDimension::Overworld,
        )
    }

    fn in_level(
        snapshot: &Arc<ChunkData>,
        registry: &RegistrySnapshot,
        colors: &Colors,
        copied: bool,
        dimension: BuiltinDimension,
    ) -> Option<Self> {
        let floor = dimension.build_range().start;
        let mut sections = Vec::new();
        for section in snapshot.sections() {
            if !dimension.section_range().contains(&i32::from(section.y())) {
                continue;
            }
            let Some(palette) = section.block_palette() else {
                continue;
            };
            let states = palette
                .iter()
                .map(|s| {
                    let id = registry.block_id(s)?;
                    Some((colors.get(id)?, registry.block_metadata(id)?.is_air))
                })
                .collect::<Option<Vec<_>>>()?;
            if states.iter().any(|s| !s.1) {
                sections.push((section, states));
            }
        }
        // Missing and proto chunks in a staged view are empty stand-ins.
        if copied && sections.is_empty() {
            return None;
        }
        if dimension == BuiltinDimension::Nether {
            let color = |name| Some(colors.get(registry.default_block_state(name)?)?.id);
            return Some(Self {
                snapshot: Arc::downgrade(snapshot),
                columns: Box::new([Sample::default(); 256]),
                ceiling: Some([color("minecraft:dirt")?, color("minecraft:stone")?]),
            });
        }
        sections.sort_unstable_by_key(|(section, _)| std::cmp::Reverse(section.y()));
        let bedrock = colors
            .get(registry.default_block_state("minecraft:bedrock")?)?
            .id;
        let mut columns = Box::new([Sample::default(); 256]);
        for (index, sample) in columns.iter_mut().enumerate() {
            // Transparent columns can reach the build floor through
            // omitted sections. Only a genuinely empty column uses bedrock.
            sample.height = floor;
            let mut seen = false;
            let mut fluid = false;
            'sections: for (section, palette) in &sections {
                for local in (0..16).rev() {
                    let y = i32::from(section.y()) * 16 + local as i32;
                    let (state, air) = palette[section.block_index(local * 256 + index)?];
                    if fluid {
                        if y != sample.height - sample.depth - 1 || !state.fluid || y <= floor + 1 {
                            sample.depth += 1;
                            fluid = false;
                            break 'sections;
                        }
                        sample.depth += 1;
                    } else {
                        seen |= !air;
                        if state.id == colors::NONE && y > floor {
                            continue;
                        }
                        if !seen {
                            break 'sections;
                        }
                        fluid = state.fluid && y > floor;
                        sample.height = y;
                        sample.color = if fluid { state.surface } else { state.id };
                        if !fluid {
                            break 'sections;
                        }
                    }
                }
            }
            if !seen {
                sample.color = bedrock;
            } else if fluid {
                // The depth loop includes the first non-fluid block,
                // even when it lies in an omitted all-air section.
                sample.depth += 1;
            }
        }
        Some(Self {
            snapshot: Arc::downgrade(snapshot),
            columns,
            ceiling: None,
        })
    }

    fn area(&self, x: i32, z: i32, scale: i32) -> Sample {
        if let Some(ceiling) = self.ceiling {
            // MapItem.update uses the averaging area's north-west corner,
            // with signed Java int overflow, instead of the roof surface.
            let noise = x.wrapping_add(z.wrapping_mul(231871));
            let hash = noise
                .wrapping_mul(noise)
                .wrapping_mul(31287121)
                .wrapping_add(noise.wrapping_mul(11));
            return Sample {
                height: 100 * scale * scale,
                depth: 0,
                color: ceiling[((hash >> 20) & 1) as usize],
            };
        }
        let mut counts = [0u16; 64];
        let mut order = [0u8; 64];
        let mut used = 0;
        let mut sample = Sample::default();
        for dx in 0..scale {
            for dz in 0..scale {
                let point = self.columns[((z + dz) & 15) as usize * 16 + ((x + dx) & 15) as usize];
                sample.height += point.height;
                sample.depth += point.depth;
                let count = &mut counts[point.color as usize];
                if *count == 0 {
                    order[used] = point.color;
                    used += 1;
                }
                *count += 1;
            }
        }
        // LinkedHashMultiset preserves first occurrence on equal counts.
        sample.color = order[0];
        for &candidate in &order[1..used] {
            if counts[candidate as usize] > counts[sample.color as usize] {
                sample.color = candidate;
            }
        }
        sample
    }
}

impl Painter {
    pub(super) fn update(
        &mut self,
        session: &Session<'_>,
        player: &Player,
        tick: i64,
    ) -> io::Result<()> {
        let (Some(store), Some(colors)) = (&session.world.maps, &session.world.map_colors) else {
            return Ok(());
        };
        if self.last == Some(tick) {
            return Ok(());
        }
        self.last = Some(tick);
        let ids =
            [player.selected, 40].map(|i| player.inventory[i].as_ref().and_then(Item::map_id));
        self.steps.retain(|&id, _| {
            player
                .inventory
                .iter()
                .flatten()
                .any(|s| s.map_id() == Some(id))
        });
        if ids == [None, None] {
            self.chunks.clear();
            return Ok(());
        }
        let mut ready = false;
        for id in ids.into_iter().flatten() {
            let Some(map) = store.get(id)? else { continue };
            let dimension = session.world.dimension();
            if map.locked || map.dimension != dimension.id() {
                continue;
            }
            if !ready {
                self.chunks
                    .retain(|pos, _| world::visible(session.view.center, *pos));
                for pos in world::grid(session.view.center) {
                    let Some(chunk) = session.view.chunk(pos) else {
                        continue;
                    };
                    if self
                        .chunks
                        .get(&pos)
                        .is_some_and(|s| s.snapshot.as_ptr() == Arc::as_ptr(&chunk))
                    {
                        continue;
                    }
                    self.chunks.remove(&pos);
                    let surface = match dimension {
                        BuiltinDimension::Overworld => {
                            Surface::new(&chunk, session.registry, colors, session.world.copied())
                        }
                        _ => Surface::in_level(
                            &chunk,
                            session.registry,
                            colors,
                            session.world.copied(),
                            dimension,
                        ),
                    };
                    if let Some(surface) = surface {
                        self.chunks.insert(pos, surface);
                    }
                }
                ready = true;
            }
            let step = self.steps.entry(id).or_default();
            *step = step.wrapping_add(1);
            let banners = store.banner_markers(id);
            let edits = if banners.is_empty() || dimension == BuiltinDimension::Nether {
                pixels(&map, player.pose.pos, *step, &self.chunks)
            } else {
                // MapItem.update checks sampled source columns, even if
                // shading or the circular mask suppresses the pixel edit.
                let mut sampled = [0u128; 129];
                let edits = sampled_pixels(&map, player.pose.pos, *step, &self.chunks, |i, j| {
                    sampled[(j + 1) as usize] |= 1u128 << i;
                });
                Self::check_banners(session, id, &map, banners, &sampled)?;
                edits
            };
            if !edits.is_empty() {
                store.paint(id, &edits)?;
            }
        }
        Ok(())
    }
}

fn pixels(
    map: &MapData,
    pos: [f64; 3],
    step: u8,
    chunks: &HashMap<ChunkPos, Surface>,
) -> Vec<(usize, u8)> {
    sampled_pixels(map, pos, step, chunks, |_, _| {})
}

fn sampled_pixels(
    map: &MapData,
    [x, _, z]: [f64; 3],
    step: u8,
    chunks: &HashMap<ChunkPos, Surface>,
    mut visit: impl FnMut(i32, i32),
) -> Vec<(usize, u8)> {
    let scale = 1 << map.scale;
    let px = ((x - f64::from(map.x)).floor() as i64 / i64::from(scale)) + 64;
    let pz = ((z - f64::from(map.z)).floor() as i64 / i64::from(scale)) + 64;
    let radius = if map.dimension == BuiltinDimension::Nether.id() {
        64
    } else {
        128
    } / scale;
    let mut changes = Vec::new();
    if !(-128..256).contains(&px) || !(-128..256).contains(&pz) {
        return changes;
    }
    let (px, pz) = (px as i32, pz as i32);
    let mut consecutive = false;
    for i in (px - radius + 1).max(0)..(px + radius).min(128) {
        if i & 15 != i32::from(step) & 15 && !consecutive {
            continue;
        }
        consecutive = false;
        let mut previous = 0.;
        for j in (pz - radius - 1).max(-1)..(pz + radius).min(128) {
            let bx = (map.x / scale).wrapping_add(i - 64).wrapping_mul(scale);
            let bz = (map.z / scale).wrapping_add(j - 64).wrapping_mul(scale);
            let Some(chunk) = chunks.get(&ChunkPos::new(bx >> 4, bz >> 4)) else {
                continue;
            };
            visit(i, j);
            let sample = chunk.area(bx, bz, scale);
            let height = f64::from(sample.height) / f64::from(scale * scale);
            let parity = (i + j) & 1;
            let color = colors::shade(
                sample.color,
                height,
                previous,
                sample.depth / (scale * scale),
                scale,
                parity,
            );
            previous = height;
            let distance = (i - px).pow(2) + (j - pz).pow(2);
            if j >= 0
                && distance < radius * radius
                && (distance <= (radius - 2).pow(2) || parity == 1)
            {
                let index = (j * 128 + i) as usize;
                if map.colors[index] != color {
                    changes.push((index, color));
                    consecutive = true;
                }
            }
        }
    }
    changes
}

#[cfg(test)]
mod comparison;
