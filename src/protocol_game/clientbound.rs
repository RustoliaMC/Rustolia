use std::io;

use crate::nbt::Compound;

use super::wire::{LIST_LIMIT, invalid, read_id, read_list, write_id, write_list};
use super::*;

wire_struct!(ClientboundAddTransientBlockPacket { pos: BlockPos, state_id: u32 => id });
wire_struct!(ClientboundAnimatePacket { entity_id: i32 => var, action: u8 });

impl ClientboundAnimatePacket {
    pub const WAKE_UP: u8 = 0;
    pub const CRITICAL_HIT: u8 = 1;
    pub const MAGIC_CRITICAL_HIT: u8 = 2;
}

wire_struct!(StatValue { stat_type_id: u32 => id, stat_value_id: u32 => id, value: i32 => var });
wire_struct!(ClientboundAwardStatsPacket { stats: Vec<StatValue> });
wire_struct!(ClientboundBlockChangedAckPacket { sequence: i32 => var });
wire_struct!(ClientboundBlockDestructionPacket { entity_id: i32 => var, pos: BlockPos, progress: u8 });
wire_struct!(ClientboundBlockEntityDataPacket { pos: BlockPos, block_entity_type_id: u32 => id, tag: Compound });
wire_struct!(ClientboundBlockEventPacket { pos: BlockPos, b0: u8, b1: u8, block_id: u32 => id });
wire_struct!(ClientboundBlockUpdatePacket { pos: BlockPos, state_id: u32 => id });
wire_struct!(CommandSuggestion {
    text: String,
    tooltip: Option<Component> => trusted_optional_component,
});
wire_struct!(ClientboundCommandSuggestionsPacket {
    id: i32 => var,
    start: i32 => var,
    length: i32 => var,
    suggestions: Vec<CommandSuggestion>,
});
wire_enum!(ChatCompletionAction { Add = 0, Remove = 1, Set = 2 });
wire_struct!(ClientboundCustomChatCompletionsPacket { action: ChatCompletionAction, entries: Vec<String> });
wire_struct!(ClientboundDebugBlockValuePacket {
    block_pos: BlockPos,
    update: DebugUpdate
});
wire_struct!(ClientboundDebugChunkValuePacket {
    chunk_pos: ChunkPos,
    update: DebugUpdate
});
wire_struct!(ClientboundDebugEntityValuePacket { entity_id: i32 => var, update: DebugUpdate });
wire_struct!(ClientboundDebugEventPacket { event: DebugEvent });
wire_enum!(RemoteDebugSampleType { TickTime = 0 });

#[derive(Clone, Debug, PartialEq)]
pub struct ClientboundDebugSamplePacket {
    pub sample: Vec<i64>,
    pub sample_type: RemoteDebugSampleType,
}

impl WireCodec for ClientboundDebugSamplePacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            sample: read_list(input, LIST_LIMIT / 8, 8)?,
            sample_type: WireCodec::read(input)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        write_list(&self.sample, output, LIST_LIMIT / 8)?;
        self.sample_type.write(output)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackedMessageSignature {
    Full(Box<[u8; 256]>),
    Cached(u32),
}

impl WireCodec for PackedMessageSignature {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        match read_id(input)? {
            0 => Ok(Self::Full(Box::new(WireCodec::read(input)?))),
            index => Ok(Self::Cached(index - 1)),
        }
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        match self {
            Self::Full(signature) => {
                output.var_int(0)?;
                signature.write(output)
            }
            Self::Cached(index) => write_id(
                index
                    .checked_add(1)
                    .ok_or_else(|| invalid("signature ID overflow"))?,
                output,
            ),
        }
    }
}

wire_struct!(ClientboundDeleteChatPacket {
    signature: PackedMessageSignature
});
wire_struct!(ClientboundEntityEventPacket {
    entity_id: i32,
    event_id: i8
});
wire_struct!(ClientboundGameRuleValuesPacket { values: Vec<GameRuleEntry> });
wire_struct!(ClientboundGameTestHighlightPosPacket {
    absolute_pos: BlockPos,
    relative_pos: BlockPos
});
wire_struct!(ClientboundHurtAnimationPacket { entity_id: i32 => var, yaw: f32 });
wire_struct!(ClientboundLowDiskSpaceWarningPacket {});

#[derive(Clone, Debug, PartialEq)]
pub struct MapDecoration {
    pub type_id: u32,
    pub x: i8,
    pub y: i8,
    pub rotation: u8,
    pub name: Option<Component>,
}

impl WireCodec for MapDecoration {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            type_id: read_id(input)?,
            x: WireCodec::read(input)?,
            y: WireCodec::read(input)?,
            rotation: u8::read(input)? & 15,
            name: WireCodec::read(input)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        write_id(self.type_id, output)?;
        self.x.write(output)?;
        self.y.write(output)?;
        (self.rotation & 15).write(output)?;
        self.name.write(output)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapPatch {
    pub width: u8,
    pub height: u8,
    pub start_x: u8,
    pub start_y: u8,
    pub colors: ByteArray,
}

impl MapPatch {
    fn validate(&self) -> io::Result<()> {
        let width = usize::from(self.width);
        let height = usize::from(self.height);
        if width == 0
            || height == 0
            || width + usize::from(self.start_x) > 128
            || height + usize::from(self.start_y) > 128
            || self.colors.0.len() != width * height
        {
            return Err(invalid("invalid map patch rectangle or color count"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClientboundMapItemDataPacket {
    pub map_id: i32,
    pub scale: i8,
    pub locked: bool,
    pub decorations: Option<Vec<MapDecoration>>,
    pub patch: Option<MapPatch>,
}

impl WireCodec for ClientboundMapItemDataPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let map_id = input.var_int()?;
        let scale = i8::read(input)?;
        let locked = bool::read(input)?;
        let decorations = Option::read(input)?;
        let width = u8::read(input)?;
        let patch = if width == 0 {
            None
        } else {
            let height = u8::read(input)?;
            let start_x = u8::read(input)?;
            let start_y = u8::read(input)?;
            let count = input.length(128 * 128, 1)?;
            let patch = MapPatch {
                width,
                height,
                start_x,
                start_y,
                colors: ByteArray(input.take(count)?.to_vec()),
            };
            patch.validate()?;
            Some(patch)
        };
        Ok(Self {
            map_id,
            scale,
            locked,
            decorations,
            patch,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.var_int(self.map_id)?;
        self.scale.write(output)?;
        self.locked.write(output)?;
        self.decorations.write(output)?;
        if let Some(patch) = &self.patch {
            patch.validate()?;
            patch.width.write(output)?;
            patch.height.write(output)?;
            patch.start_x.write(output)?;
            patch.start_y.write(output)?;
            patch.colors.write(output)
        } else {
            0u8.write(output)
        }
    }
}

/// Position-bearing variants put the on-ground bit below the step count.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityMovePosition {
    pub on_ground: bool,
    pub delta: VecDelta,
}

impl WireCodec for EntityMovePosition {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let properties = read_id(input)?;
        Ok(Self {
            on_ground: properties & 1 != 0,
            delta: VecDelta::read(input, (properties >> 1) as usize)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        let steps = self.delta.step_count();
        if steps > LIST_LIMIT / 7 {
            return Err(invalid("too many entity movement steps"));
        }
        output.var_int((steps as i32) << 1 | i32::from(self.on_ground))?;
        self.delta.write(output)
    }
}

wire_struct!(ClientboundMoveEntityPos { entity_id: i32 => var, position: EntityMovePosition });
wire_struct!(ClientboundMoveEntityPosRot {
    entity_id: i32 => var,
    position: EntityMovePosition,
    y_rot: i8,
    x_rot: i8,
});
wire_struct!(ClientboundMoveEntityRot { entity_id: i32 => var, on_ground: bool, y_rot: i8, x_rot: i8 });

#[derive(Clone, Debug, PartialEq)]
pub enum ClientboundMoveEntityPacket {
    Pos(ClientboundMoveEntityPos),
    PosRot(ClientboundMoveEntityPosRot),
    Rot(ClientboundMoveEntityRot),
}

impl MovementPacket for ClientboundMoveEntityPacket {
    fn has_position(&self) -> bool {
        !matches!(self, Self::Rot(_))
    }

    fn has_rotation(&self) -> bool {
        !matches!(self, Self::Pos(_))
    }
}

impl ClientboundMoveEntityPacket {
    pub fn entity_id(&self) -> i32 {
        match self {
            Self::Pos(packet) => packet.entity_id,
            Self::PosRot(packet) => packet.entity_id,
            Self::Rot(packet) => packet.entity_id,
        }
    }

    pub fn position_delta(&self) -> &VecDelta {
        match self {
            Self::Pos(packet) => &packet.position.delta,
            Self::PosRot(packet) => &packet.position.delta,
            Self::Rot(_) => &VecDelta::ZERO,
        }
    }

    pub fn on_ground(&self) -> bool {
        match self {
            Self::Pos(packet) => packet.position.on_ground,
            Self::PosRot(packet) => packet.position.on_ground,
            Self::Rot(packet) => packet.on_ground,
        }
    }

    pub fn rotation(&self) -> Option<[f32; 2]> {
        let (yaw, pitch) = match self {
            Self::Pos(_) => return None,
            Self::PosRot(packet) => (packet.y_rot, packet.x_rot),
            Self::Rot(packet) => (packet.y_rot, packet.x_rot),
        };
        Some([unpack_degrees(yaw), unpack_degrees(pitch)])
    }
}

wire_struct!(
    /// Each vector uses three big-endian doubles, as in Canvas's Vec3.STREAM_CODEC.
    MinecartStep {
        position: Vec3,
        movement: Vec3,
        y_rot: i8,
        x_rot: i8,
        weight: f32,
    }
);
wire_struct!(ClientboundMoveMinecartPacket { entity_id: i32 => var, lerp_steps: Vec<MinecartStep> });
wire_struct!(ClientboundOpenBookPacket {
    hand: InteractionHand
});
wire_struct!(ClientboundOpenSignEditorPacket {
    pos: BlockPos,
    slot: SignTextSlot
});
wire_struct!(LookAtEntity { entity_id: i32 => var, anchor: EntityAnchor });
wire_struct!(ClientboundPlayerLookAtPacket {
    from_anchor: EntityAnchor,
    position: Vec3,
    entity: Option<LookAtEntity>,
});
wire_struct!(ClientboundProjectilePowerPacket { entity_id: i32 => var, acceleration_power: f64 });
wire_struct!(ClientboundRotateHeadPacket { entity_id: i32 => var, y_head_rot: i8 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionBlockChange {
    pub relative_pos: u16,
    pub state_id: u32,
}

impl SectionBlockChange {
    pub fn relative_coordinates(self) -> [u8; 3] {
        [
            ((self.relative_pos >> 8) & 15) as u8,
            (self.relative_pos & 15) as u8,
            ((self.relative_pos >> 4) & 15) as u8,
        ]
    }
}

impl WireCodec for SectionBlockChange {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let packed = input.var_long()?;
        let state_id = u32::try_from(packed >> 12)
            .ok()
            .filter(|&id| id <= i32::MAX as u32)
            .ok_or_else(|| invalid("invalid section block state ID"))?;
        Ok(Self {
            relative_pos: (packed & 0xfff) as u16,
            state_id,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        if self.relative_pos > 0xfff || self.state_id > i32::MAX as u32 {
            return Err(invalid("section block change exceeds packed range"));
        }
        output.var_long((i64::from(self.state_id) << 12) | i64::from(self.relative_pos))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClientboundSectionBlocksUpdatePacket {
    pub section_pos: SectionPos,
    pub changes: Vec<SectionBlockChange>,
}

impl WireCodec for ClientboundSectionBlocksUpdatePacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            section_pos: WireCodec::read(input)?,
            changes: read_list(input, 4096, 1)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.section_pos.write(output)?;
        write_list(&self.changes, output, 4096)
    }
}

wire_struct!(ClientboundSelectAdvancementsTabPacket { tab: Option<Identifier> });
wire_struct!(ClientboundServerDataPacket {
    motd: Component => trusted_component,
    icon_bytes: Option<ByteArray>,
});
wire_struct!(ClientboundSetHeldSlotPacket { slot: i32 => var });
wire_struct!(ClientboundSetPlayerInventoryPacket { slot: i32 => var, contents: ItemStack });
wire_struct!(ClientboundSetSimulationDistancePacket { simulation_distance: i32 => var });
wire_struct!(ClientboundStartConfigurationPacket {});
wire_struct!(ClientboundSwingAnimationPacket { entity_id: i32 => var, hand: InteractionHand, animation: SwingAnimation });
wire_struct!(ClientboundTestInstanceBlockStatus { status: Component, size: Option<Vec3i> });
wire_struct!(ClientboundTickingStatePacket {
    tick_rate: f32,
    frozen: bool
});
wire_struct!(ClientboundTickingStepPacket { tick_steps: i32 => var });
wire_enum!(WaypointOperation { Track = 0, Untrack = 1, Update = 2 });

#[derive(Clone, Debug, PartialEq)]
pub enum WaypointId {
    Uuid([u8; 16]),
    Name(String),
}

impl WireCodec for WaypointId {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        if bool::read(input)? {
            Ok(Self::Uuid(WireCodec::read(input)?))
        } else {
            Ok(Self::Name(WireCodec::read(input)?))
        }
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        match self {
            Self::Uuid(uuid) => {
                true.write(output)?;
                uuid.write(output)
            }
            Self::Name(name) => {
                false.write(output)?;
                name.write(output)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WaypointLocation {
    Empty,
    Position(Vec3i),
    Chunk(ChunkPos),
    Azimuth(f32),
}

impl WireCodec for WaypointLocation {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(match input.var_int()? {
            0 => Self::Empty,
            1 => Self::Position(WireCodec::read(input)?),
            2 => Self::Chunk(ChunkPos::new(input.var_int()?, input.var_int()?)),
            3 => Self::Azimuth(WireCodec::read(input)?),
            _ => return Err(invalid("invalid waypoint location type")),
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        match self {
            Self::Empty => output.var_int(0),
            Self::Position(position) => {
                output.var_int(1)?;
                position.write(output)
            }
            Self::Chunk(chunk) => {
                output.var_int(2)?;
                output.var_int(chunk.x)?;
                output.var_int(chunk.z)
            }
            Self::Azimuth(angle) => {
                output.var_int(3)?;
                angle.write(output)
            }
        }
    }
}

wire_struct!(WaypointIcon { style: Identifier, color: Option<[u8; 3]> });
wire_struct!(TrackedWaypoint {
    id: WaypointId,
    icon: WaypointIcon,
    location: WaypointLocation
});
wire_struct!(ClientboundTrackedWaypointPacket {
    operation: WaypointOperation,
    waypoint: TrackedWaypoint
});
