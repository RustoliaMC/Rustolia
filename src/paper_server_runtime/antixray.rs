//! Chunk-packet obfuscation. The packet and loaded-neighbor snapshot can be
//! moved to a worker after capture on the owning region.

use super::util::BlockPos;
use std::collections::HashSet;
use std::num::NonZeroU32;

pub type StateId = u32;
pub const SECTION_VOLUME: usize = 4096;
pub type Section = [StateId; SECTION_VOLUME];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    BitWidth,
    Truncated,
    MissingPaletteEntry(StateId),
    ValueTooWide(StateId),
    OverlappingSections,
}

#[derive(Clone, Copy)]
struct BitCursor {
    bits: u8,
    offset: usize,
    shift: u8,
    mask: u64,
}

impl BitCursor {
    fn new(bits: u8, offset: usize) -> Result<Self, Error> {
        if bits > 32 {
            return Err(Error::BitWidth);
        }
        Ok(Self {
            bits,
            offset,
            shift: 0,
            mask: (1 << bits) - 1,
        })
    }

    fn range(self) -> Result<std::ops::Range<usize>, Error> {
        Ok(self.offset..self.offset.checked_add(8).ok_or(Error::Truncated)?)
    }

    fn next_word(self) -> bool {
        self.shift + self.bits > 64
    }

    fn advance_word(&mut self) -> Result<(), Error> {
        self.offset = self.range()?.end;
        self.shift = 0;
        Ok(())
    }

    fn word(self, buffer: &[u8]) -> Result<u64, Error> {
        let word = buffer.get(self.range()?).ok_or(Error::Truncated)?;
        Ok(u64::from_be_bytes(
            word.try_into().map_err(|_| Error::Truncated)?,
        ))
    }
}

pub struct BitStorageReader<'a> {
    buffer: &'a [u8],
    cursor: BitCursor,
}

impl<'a> BitStorageReader<'a> {
    pub fn new(buffer: &'a [u8], bits: u8, offset: usize) -> Result<Self, Error> {
        Ok(Self {
            buffer,
            cursor: BitCursor::new(bits, offset)?,
        })
    }

    pub fn read(&mut self) -> Result<StateId, Error> {
        if self.cursor.bits == 0 {
            return Ok(0);
        }
        if self.cursor.next_word() {
            self.cursor.advance_word()?;
        }
        let value = (self.cursor.word(self.buffer)? >> self.cursor.shift) & self.cursor.mask;
        self.cursor.shift += self.cursor.bits;
        Ok(value as StateId)
    }
}

pub struct BitStorageWriter<'a> {
    buffer: &'a mut [u8],
    cursor: BitCursor,
    dirty: Option<u64>,
}

impl<'a> BitStorageWriter<'a> {
    pub fn new(buffer: &'a mut [u8], bits: u8, offset: usize) -> Result<Self, Error> {
        Ok(Self {
            buffer,
            cursor: BitCursor::new(bits, offset)?,
            dirty: None,
        })
    }

    pub fn flush(&mut self) -> Result<(), Error> {
        if let Some(word) = self.dirty {
            self.buffer
                .get_mut(self.cursor.range()?)
                .ok_or(Error::Truncated)?
                .copy_from_slice(&word.to_be_bytes());
            self.dirty = None;
        }
        Ok(())
    }

    fn prepare(&mut self) -> Result<(), Error> {
        if self.cursor.next_word() {
            self.flush()?;
            self.cursor.advance_word()?;
        }
        Ok(())
    }

    /// Like Paper, a write masks the value to the configured width.
    pub fn write(&mut self, value: StateId) -> Result<(), Error> {
        if self.cursor.bits == 0 {
            return Ok(());
        }
        self.prepare()?;
        let word = match self.dirty {
            Some(word) => word,
            None => self.cursor.word(self.buffer)?,
        };
        let BitCursor {
            mask, shift, bits, ..
        } = self.cursor;
        self.dirty = Some(word & !(mask << shift) | (u64::from(value) & mask) << shift);
        self.cursor.shift += bits;
        Ok(())
    }

    pub fn skip(&mut self) -> Result<(), Error> {
        self.prepare()?;
        self.cursor.shift += self.cursor.bits;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub enum Palette {
    Global,
    Local(Vec<StateId>),
}

impl Palette {
    fn decode(&self, index: StateId) -> Result<StateId, Error> {
        match self {
            Self::Global => Ok(index),
            Self::Local(entries) => entries
                .get(index as usize)
                .copied()
                .ok_or(Error::MissingPaletteEntry(index)),
        }
    }

    fn encode(&self, state: StateId) -> Result<StateId, Error> {
        match self {
            Self::Global => Ok(state),
            Self::Local(entries) => entries
                .iter()
                .position(|&id| id == state)
                .and_then(|index| StateId::try_from(index).ok())
                .ok_or(Error::MissingPaletteEntry(state)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SectionPacket {
    pub bits: u8,
    pub offset: usize,
    pub palette: Palette,
    /// Whether the serializer reserved entries for the controller's presets.
    pub has_presets: bool,
}

#[derive(Debug, Clone)]
pub struct ChunkPacketInfo {
    pub min_section_y: i32,
    pub sections: Vec<Option<SectionPacket>>,
    pub buffer: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EngineMode {
    Hide = 1,
    Obfuscate = 2,
    ObfuscateLayer = 3,
}

#[derive(Debug, Clone, Copy)]
pub enum Environment {
    Overworld,
    Nether,
    End,
}

pub struct HidePresets {
    pub stone: StateId,
    pub deepslate: StateId,
    pub netherrack: StateId,
    pub end_stone: StateId,
}

pub struct BlockKind<'a> {
    pub default: StateId,
    pub states: &'a [StateId],
    pub air: bool,
    pub entity_block: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct StatePhysics {
    pub id: StateId,
    pub redstone_conductor: bool,
    /// Spawner, barrier, shulker box, slime block, or mangrove roots.
    pub excluded_conductor: bool,
    pub stationary_lava: bool,
}

pub struct AntiXrayConfig<'a> {
    pub mode: EngineMode,
    pub max_block_height: i32,
    pub update_radius: i32,
    pub use_permission: bool,
    pub lava_obscures: bool,
    pub hidden: &'a [BlockKind<'a>],
    pub replacement: &'a [BlockKind<'a>],
    pub hide_presets: HidePresets,
    pub diamond_ore: StateId,
}

pub struct ChunkPacketBlockControllerAntiXray {
    mode: EngineMode,
    max_height: i32,
    update_radius: i32,
    use_permission: bool,
    solid: HashSet<StateId>,
    hidden: HashSet<StateId>,
    hide_presets: HidePresets,
    presets: Vec<StateId>,
    unique_presets: Vec<StateId>,
}

/// Neighbor sections in west, east, north, south order, indexed from the
/// packet's minimum section Y. Missing neighbors are transparent.
#[derive(Default)]
pub struct ChunkSnapshot<'a> {
    pub center: &'a [Option<&'a Section>],
    pub west: &'a [Option<&'a Section>],
    pub east: &'a [Option<&'a Section>],
    pub north: &'a [Option<&'a Section>],
    pub south: &'a [Option<&'a Section>],
}

pub trait RevealHost {
    fn loaded_block(&self, pos: BlockPos) -> Option<StateId>;
    fn block_changed(&mut self, pos: BlockPos);
}

fn state_at(sections: &[Option<&Section>], section: usize, index: usize) -> Option<StateId> {
    sections
        .get(section)
        .copied()
        .flatten()
        .map(|states| states[index])
}

fn next_random(seed: &mut u32, count: usize) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    ((u128::from(*seed) * count as u128) >> 32) as usize
}

impl ChunkPacketBlockControllerAntiXray {
    pub fn new(config: AntiXrayConfig<'_>, states: impl IntoIterator<Item = StatePhysics>) -> Self {
        let mut hidden = HashSet::new();
        let mut presets = Vec::new();
        for block in config.hidden {
            if config.mode != EngineMode::Hide {
                if block.entity_block {
                    continue;
                }
                presets.push(block.default);
            }
            if !block.air {
                hidden.extend(block.states);
            }
        }
        if config.mode != EngineMode::Hide {
            for block in config.replacement.iter().filter(|block| !block.air) {
                hidden.extend(block.states);
            }
            if presets.is_empty() {
                presets.push(config.diamond_ore);
            }
        }
        let mut seen = HashSet::new();
        let unique_presets = presets
            .iter()
            .copied()
            .filter(|id| seen.insert(*id))
            .collect();
        let solid = states
            .into_iter()
            .filter(|state| {
                state.redstone_conductor && !state.excluded_conductor
                    || config.lava_obscures && state.stationary_lava
            })
            .map(|state| state.id)
            .collect();
        Self {
            mode: config.mode,
            max_height: config.max_block_height & !15,
            update_radius: config.update_radius,
            use_permission: config.use_permission,
            solid,
            hidden,
            hide_presets: config.hide_presets,
            presets,
            unique_presets,
        }
    }

    fn replacements(&self, environment: Environment, section_y: i64) -> &[StateId] {
        if self.mode != EngineMode::Hide {
            return &self.presets;
        }
        std::slice::from_ref(match environment {
            Environment::Nether => &self.hide_presets.netherrack,
            Environment::End => &self.hide_presets.end_stone,
            Environment::Overworld if section_y < 0 => &self.hide_presets.deepslate,
            Environment::Overworld => &self.hide_presets.stone,
        })
    }

    pub fn preset_states(&self, environment: Environment, section_y: i32) -> Option<&[StateId]> {
        (section_y < self.max_height / 16).then(|| {
            if self.mode == EngineMode::Hide {
                self.replacements(environment, i64::from(section_y))
            } else {
                &self.unique_presets
            }
        })
    }

    pub fn should_modify(&self, bypass_permission: bool) -> bool {
        !self.use_permission || !bypass_permission
    }

    pub fn obfuscate(
        &self,
        packet: &mut ChunkPacketInfo,
        world: &ChunkSnapshot<'_>,
        environment: Environment,
        seed: NonZeroU32,
    ) -> Result<(), Error> {
        let mut output = packet.buffer.clone();
        let mut decoded = Vec::with_capacity(packet.sections.len());
        let mut ranges = Vec::new();
        let mut random = seed.get();

        for metadata in &packet.sections {
            let Some(meta) = metadata.as_ref().filter(|meta| meta.bits != 0) else {
                decoded.push(None);
                continue;
            };
            let mut reader = BitStorageReader::new(&packet.buffer, meta.bits, meta.offset)?;
            let mut states = Box::new([0; SECTION_VOLUME]);
            for state in states.iter_mut() {
                *state = meta.palette.decode(reader.read()?)?;
            }
            ranges.push(meta.offset..reader.cursor.range()?.end);
            decoded.push(Some(states));
        }
        ranges.sort_unstable_by_key(|range| range.start);
        if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
            return Err(Error::OverlappingSections);
        }

        let eligible = |index: usize| {
            i64::from(packet.min_section_y) + (index as i64) < i64::from(self.max_height / 16)
                && packet
                    .sections
                    .get(index)
                    .and_then(Option::as_ref)
                    .is_some_and(|meta| meta.bits != 0 && meta.has_presets)
        };
        let solid = |state: Option<StateId>| state.is_some_and(|id| self.solid.contains(&id));

        for (index, (meta, states)) in packet.sections.iter().zip(&decoded).enumerate() {
            let (Some(meta), Some(states)) = (meta, states) else {
                continue;
            };
            if !eligible(index) {
                continue;
            }
            let section_y = i64::from(packet.min_section_y) + index as i64;
            let presets = self
                .replacements(environment, section_y)
                .iter()
                .map(|&id| {
                    let value = meta.palette.encode(id)?;
                    if u64::from(value) > (1_u64 << meta.bits) - 1 {
                        return Err(Error::ValueTooWide(value));
                    }
                    Ok(value)
                })
                .collect::<Result<Vec<_>, Error>>()?;
            let adjacent = |section: usize, cell: usize| {
                if eligible(section) {
                    decoded[section].as_ref().map(|states| states[cell])
                } else {
                    state_at(world.center, section, cell)
                }
            };
            let mut writer = BitStorageWriter::new(&mut output, meta.bits, meta.offset)?;
            for y in 0..16 {
                // The uppermost layer is never touched when there is no section above.
                if y == 15
                    && !eligible(index + 1)
                    && world.center.get(index + 1).copied().flatten().is_none()
                {
                    break;
                }
                let layer = if self.mode == EngineMode::ObfuscateLayer && presets.len() > 1 {
                    next_random(&mut random, presets.len())
                } else {
                    0
                };
                for z in 0..16 {
                    for x in 0..16 {
                        let cell = (y * 16 + z) * 16 + x;
                        let state = states[cell];
                        let west = if x == 0 {
                            state_at(world.west, index, cell + 15)
                        } else {
                            Some(states[cell - 1])
                        };
                        let east = if x == 15 {
                            state_at(world.east, index, cell - 15)
                        } else {
                            Some(states[cell + 1])
                        };
                        let north = if z == 0 {
                            state_at(world.north, index, cell + 240)
                        } else {
                            Some(states[cell - 16])
                        };
                        let south = if z == 15 {
                            state_at(world.south, index, cell - 240)
                        } else {
                            Some(states[cell + 16])
                        };
                        let below = if y == 0 {
                            index
                                .checked_sub(1)
                                .and_then(|section| adjacent(section, cell + 3840))
                        } else {
                            Some(states[cell - 256])
                        };
                        let above = if y == 15 {
                            adjacent(index + 1, cell - 3840)
                        } else {
                            Some(states[cell + 256])
                        };

                        if self.hidden.contains(&state)
                            && self.solid.contains(&state)
                            && [west, east, north, south, below, above]
                                .into_iter()
                                .all(solid)
                        {
                            let replacement =
                                if self.mode == EngineMode::Obfuscate && presets.len() > 1 {
                                    next_random(&mut random, presets.len())
                                } else {
                                    layer
                                };
                            writer.write(presets[replacement])?;
                        } else {
                            writer.skip()?;
                        }
                    }
                }
            }
            writer.flush()?;
        }
        packet.buffer = output;
        Ok(())
    }

    pub fn on_block_change(
        &self,
        host: &mut impl RevealHost,
        pos: BlockPos,
        old: Option<StateId>,
        new: StateId,
    ) {
        if old.is_some_and(|id| self.solid.contains(&id)) && !self.solid.contains(&new) {
            self.on_left_click(host, pos);
        }
    }

    pub fn on_left_click(&self, host: &mut impl RevealHost, pos: BlockPos) {
        if self.update_radius <= 0
            || i64::from(pos.y) >= i64::from(self.max_height) + i64::from(self.update_radius)
        {
            return;
        }

        const DIRECTIONS: [[i32; 3]; 6] = [
            [-1, 0, 0],
            [1, 0, 0],
            [0, -1, 0],
            [0, 1, 0],
            [0, 0, -1],
            [0, 0, 1],
        ];
        let mut reveal = |first: [i32; 3], second: [i32; 3]| {
            let delta = std::array::from_fn(|axis| first[axis] + second[axis]);
            if let Some(target) = pos.checked_offset(delta)
                && host
                    .loaded_block(target)
                    .is_some_and(|id| self.hidden.contains(&id))
            {
                host.block_changed(target);
            }
        };

        for (index, first) in DIRECTIONS.into_iter().enumerate() {
            reveal(first, [0; 3]);
            if self.update_radius >= 2 {
                reveal(first, first);
                for &second in &DIRECTIONS[(index | 1) + 1..] {
                    reveal(first, second);
                }
            }
        }
    }
}

pub enum ChunkPacketBlockController {
    Noop,
    AntiXray(Box<ChunkPacketBlockControllerAntiXray>),
}

impl ChunkPacketBlockController {
    pub fn prepare(
        &self,
        mut packet: ChunkPacketInfo,
        snapshot: &ChunkSnapshot<'_>,
        environment: Environment,
        bypass_permission: bool,
        seed: NonZeroU32,
    ) -> Result<ChunkPacketInfo, Error> {
        if let Self::AntiXray(controller) = self
            && controller.should_modify(bypass_permission)
        {
            controller.obfuscate(&mut packet, snapshot, environment, seed)?;
        }
        Ok(packet)
    }
}
