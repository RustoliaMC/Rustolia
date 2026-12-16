use std::{collections::BTreeSet, io};

use super::wire::{STRING_LIMIT, invalid, read_list, write_list};
use super::*;

wire_struct!(ServerboundAcceptTeleportationPacket { id: i32 => var, position: Vec3, y_rot: f32, x_rot: f32 });
wire_struct!(ServerboundAttackPacket { entity_id: i32 => var });
wire_struct!(ServerboundChangeGameModePacket { mode: GameMode });
wire_struct!(ServerboundChunkBatchReceivedPacket {
    desired_chunks_per_tick: f32
});
wire_struct!(ServerboundClientTickEndPacket {});

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundCommandSuggestionPacket {
    pub id: i32,
    pub command: String,
}

impl ServerboundCommandSuggestionPacket {
    pub const COMMAND_LIMIT: usize = 32500;
    pub const CHAT_LIMIT: usize = 256;

    pub(super) fn read_chat_only(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Self::read_limited(input, Self::CHAT_LIMIT)
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))
    }

    fn read_limited(input: &mut PacketReader<'_, '_>, limit: usize) -> io::Result<Self> {
        Ok(Self {
            id: input.var_int()?,
            command: input.string(limit)?,
        })
    }
}

impl WireCodec for ServerboundCommandSuggestionPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Self::read_limited(input, Self::COMMAND_LIMIT)
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.var_int(self.id)?;
        output.string(&self.command, Self::COMMAND_LIMIT)
    }
}

wire_struct!(ServerboundConfigurationAcknowledgedPacket {});
wire_struct!(ServerboundPongPacket { id: i32 });
wire_struct!(ServerboundPingRequestPacket { time: i64 });

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundDebugSubscriptionRequestPacket {
    pub subscriptions: BTreeSet<DebugSubscription>,
}

impl WireCodec for ServerboundDebugSubscriptionRequestPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let subscriptions = read_list(input, 32, 1)?.into_iter().collect();
        Ok(Self { subscriptions })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.length(self.subscriptions.len(), 32)?;
        for subscription in &self.subscriptions {
            subscription.write(output)?;
        }
        Ok(())
    }
}

wire_struct!(ServerboundJigsawGeneratePacket { pos: BlockPos, levels: i32 => var, keep_jigsaws: bool });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerMoveFlags {
    pub on_ground: bool,
    pub horizontal_collision: bool,
}

impl PlayerMoveFlags {
    pub const FLAG_ON_GROUND: u8 = 1;
    pub const FLAG_HORIZONTAL_COLLISION: u8 = 2;
}

impl WireCodec for PlayerMoveFlags {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let flags = u8::read(input)?;
        Ok(Self {
            on_ground: flags & Self::FLAG_ON_GROUND != 0,
            horizontal_collision: flags & Self::FLAG_HORIZONTAL_COLLISION != 0,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        let flags = (u8::from(self.on_ground) * Self::FLAG_ON_GROUND)
            | (u8::from(self.horizontal_collision) * Self::FLAG_HORIZONTAL_COLLISION);
        flags.write(output)
    }
}

fn read_player_position(input: &mut PacketReader<'_, '_>) -> io::Result<Vec3> {
    // Canvas lets infinities reach the gameplay clamp but rejects NaN positions.
    fn axis(input: &mut PacketReader<'_, '_>) -> io::Result<f64> {
        let value = f64::from_bits(u64::read(input)?);
        if value.is_nan() {
            return Err(invalid("NaN player position"));
        }
        Ok(value)
    }
    Ok(Vec3::new(axis(input)?, axis(input)?, axis(input)?))
}

fn write_player_position(position: Vec3, output: &mut PacketWriter) -> io::Result<()> {
    for axis in position.to_array() {
        if axis.is_nan() {
            return Err(invalid("NaN player position"));
        }
        axis.to_bits().write(output)?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundMovePlayerPos {
    pub position: Vec3,
    pub flags: PlayerMoveFlags,
}

impl WireCodec for ServerboundMovePlayerPos {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            position: read_player_position(input)?,
            flags: WireCodec::read(input)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        write_player_position(self.position, output)?;
        self.flags.write(output)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundMovePlayerPosRot {
    pub position: Vec3,
    pub y_rot: f32,
    pub x_rot: f32,
    pub flags: PlayerMoveFlags,
}

impl WireCodec for ServerboundMovePlayerPosRot {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            position: read_player_position(input)?,
            y_rot: WireCodec::read(input)?,
            x_rot: WireCodec::read(input)?,
            flags: WireCodec::read(input)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        write_player_position(self.position, output)?;
        self.y_rot.write(output)?;
        self.x_rot.write(output)?;
        self.flags.write(output)
    }
}

wire_struct!(ServerboundMovePlayerRot {
    y_rot: f32,
    x_rot: f32,
    flags: PlayerMoveFlags
});
wire_struct!(ServerboundMovePlayerStatusOnly {
    flags: PlayerMoveFlags
});

#[derive(Clone, Debug, PartialEq)]
pub enum ServerboundMovePlayerPacket {
    Pos(ServerboundMovePlayerPos),
    PosRot(ServerboundMovePlayerPosRot),
    Rot(ServerboundMovePlayerRot),
    StatusOnly(ServerboundMovePlayerStatusOnly),
}

impl MovementPacket for ServerboundMovePlayerPacket {
    fn has_position(&self) -> bool {
        self.position().is_some()
    }

    fn has_rotation(&self) -> bool {
        self.rotation().is_some()
    }
}

impl ServerboundMovePlayerPacket {
    pub fn position(&self) -> Option<Vec3> {
        match self {
            Self::Pos(packet) => Some(packet.position),
            Self::PosRot(packet) => Some(packet.position),
            _ => None,
        }
    }

    pub fn clamped_position(&self) -> Option<Vec3> {
        self.position().map(|Vec3 { x, y, z }| {
            Vec3::new(clamp_horizontal(x), clamp_vertical(y), clamp_horizontal(z))
        })
    }

    pub fn rotation(&self) -> Option<[f32; 2]> {
        match self {
            Self::PosRot(packet) => Some([packet.y_rot, packet.x_rot]),
            Self::Rot(packet) => Some([packet.y_rot, packet.x_rot]),
            _ => None,
        }
    }

    pub fn flags(&self) -> PlayerMoveFlags {
        match self {
            Self::Pos(packet) => packet.flags,
            Self::PosRot(packet) => packet.flags,
            Self::Rot(packet) => packet.flags,
            Self::StatusOnly(packet) => packet.flags,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundPlayerAbilitiesPacket {
    pub flying: bool,
}

impl ServerboundPlayerAbilitiesPacket {
    pub const FLAG_FLYING: u8 = 2;
}

impl WireCodec for ServerboundPlayerAbilitiesPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            flying: u8::read(input)? & Self::FLAG_FLYING != 0,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        (u8::from(self.flying) * Self::FLAG_FLYING).write(output)
    }
}

wire_enum!(PlayerAction {
    StartDestroyBlock = 0,
    ChangeDestroyDirection = 1,
    AbortDestroyBlock = 2,
    StopDestroyBlock = 3,
    DropAllItems = 4,
    DropItem = 5,
    ReleaseUseItem = 6,
    SwapItemWithOffhand = 7,
    Stab = 8,
});

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundPlayerActionPacket {
    pub action: PlayerAction,
    pub pos: BlockPos,
    pub direction: Direction,
    pub sequence: i32,
}

impl WireCodec for ServerboundPlayerActionPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            action: WireCodec::read(input)?,
            pos: WireCodec::read(input)?,
            direction: Direction::from_id(i32::from(u8::read(input)?))?,
            sequence: input.var_int()?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.action.write(output)?;
        self.pos.write(output)?;
        (self.direction as u8).write(output)?;
        output.var_int(self.sequence)
    }
}

wire_struct!(ServerboundPlayerLoadedPacket {});
wire_struct!(ServerboundPunchPacket {});
wire_struct!(ServerboundRenameItemPacket { name: String });

#[derive(Clone, Debug, PartialEq)]
pub enum ServerboundSeenAdvancementsPacket {
    OpenedTab(Identifier),
    ClosedScreen,
}

impl WireCodec for ServerboundSeenAdvancementsPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(match input.var_int()? {
            0 => Self::OpenedTab(WireCodec::read(input)?),
            1 => Self::ClosedScreen,
            _ => return Err(invalid("invalid seen advancements action")),
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        match self {
            Self::OpenedTab(tab) => {
                output.var_int(0)?;
                tab.write(output)
            }
            Self::ClosedScreen => output.var_int(1),
        }
    }
}

wire_struct!(ServerboundSelectBundleItemPacket { slot_id: i32 => var, selected_item_index: i32 => var });
wire_enum!(CommandBlockMode { Sequence = 0, Auto = 1, Redstone = 2 });

macro_rules! bit_flags {
    ($name:ident { $($field:ident: $flag:ident = $bit:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name { $(pub $field: bool),+ }

        impl $name {
            $(pub const $flag: u8 = $bit;)+
        }

        impl WireCodec for $name {
            fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
                let flags = u8::read(input)?;
                Ok(Self { $($field: flags & Self::$flag != 0),+ })
            }

            fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
                ($( (u8::from(self.$field) * Self::$flag) )|+).write(output)
            }
        }
    };
}

bit_flags!(CommandBlockFlags {
    track_output: FLAG_TRACK_OUTPUT = 1,
    conditional: FLAG_CONDITIONAL = 2,
    automatic: FLAG_AUTOMATIC = 4,
});
wire_struct!(ServerboundSetCommandBlockPacket {
    pos: BlockPos,
    command: String,
    mode: CommandBlockMode,
    flags: CommandBlockFlags
});
wire_struct!(ServerboundSetCommandMinecartPacket { entity_id: i32 => var, command: String, track_output: bool });

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundSetCreativeModeSlotPacket {
    pub slot: i16,
    pub stack: ItemStack,
}

impl WireCodec for ServerboundSetCreativeModeSlotPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            slot: i16::read(input)?,
            stack: ItemStack::read_creative(input)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.slot.write(output)?;
        self.stack.write_creative(output)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundSetGameRulePacket {
    pub entries: Vec<GameRuleEntry>,
}

impl WireCodec for ServerboundSetGameRulePacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self {
            entries: read_list(input, 128, 2)?,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        write_list(&self.entries, output, 128)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JigsawJoint {
    Rollable,
    Aligned,
}

impl WireCodec for JigsawJoint {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(match input.string(STRING_LIMIT)?.as_str() {
            "rollable" => Self::Rollable,
            _ => Self::Aligned,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.string(
            match self {
                Self::Rollable => "rollable",
                Self::Aligned => "aligned",
            },
            STRING_LIMIT,
        )
    }
}

wire_struct!(ServerboundSetJigsawBlockPacket {
    pos: BlockPos,
    name: Identifier,
    target: Identifier,
    pool: Identifier,
    final_state: String,
    joint: JigsawJoint,
    selection_priority: i32 => var,
    placement_priority: i32 => var,
});

wire_enum!(StructureUpdateType { UpdateData = 0, SaveArea = 1, LoadArea = 2, ScanArea = 3 });
wire_enum!(StructureMode { Save = 0, Load = 1, Corner = 2, Data = 3 });
wire_enum!(Mirror { None = 0, LeftRight = 1, FrontBack = 2 });
bit_flags!(StructureFlags {
    ignore_entities: FLAG_IGNORE_ENTITIES = 1,
    show_air: FLAG_SHOW_AIR = 2,
    show_bounding_box: FLAG_SHOW_BOUNDING_BOX = 4,
    strict: FLAG_STRICT = 8,
});

#[derive(Clone, Debug, PartialEq)]
pub struct ServerboundSetStructureBlockPacket {
    pub pos: BlockPos,
    pub update_type: StructureUpdateType,
    pub mode: StructureMode,
    pub name: String,
    pub offset: [i8; 3],
    pub size: [i8; 3],
    pub mirror: Mirror,
    pub rotation: Rotation,
    pub data: String,
    pub integrity: f32,
    pub seed: i64,
    pub flags: StructureFlags,
}

impl WireCodec for ServerboundSetStructureBlockPacket {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let pos = WireCodec::read(input)?;
        let update_type = WireCodec::read(input)?;
        let mode = WireCodec::read(input)?;
        let name = WireCodec::read(input)?;
        let offset = <[u8; 3]>::read(input)?.map(|value| (value as i8).clamp(-48, 48));
        let size = <[u8; 3]>::read(input)?.map(|value| (value as i8).clamp(0, 48));
        let mirror = WireCodec::read(input)?;
        let rotation = WireCodec::read(input)?;
        let data = input.string(128)?;
        let integrity = f32::from_bits(u32::read(input)?).clamp(0.0, 1.0);
        let seed = input.var_long()?;
        let flags = WireCodec::read(input)?;
        Ok(Self {
            pos,
            update_type,
            mode,
            name,
            offset,
            size,
            mirror,
            rotation,
            data,
            integrity,
            seed,
            flags,
        })
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.pos.write(output)?;
        self.update_type.write(output)?;
        self.mode.write(output)?;
        self.name.write(output)?;
        self.offset.map(|value| value as u8).write(output)?;
        self.size.map(|value| value as u8).write(output)?;
        self.mirror.write(output)?;
        self.rotation.write(output)?;
        // Canvas applies the tighter metadata limit when decoding.
        self.data.write(output)?;
        self.integrity.to_bits().write(output)?;
        output.var_long(self.seed)?;
        self.flags.write(output)
    }
}

wire_enum!(TestBlockMode { Start = 0, Log = 1, Fail = 2, Accept = 3 });
wire_struct!(ServerboundSetTestBlockPacket {
    position: BlockPos,
    mode: TestBlockMode,
    message: String
});
wire_enum!(TestInstanceAction { Init = 0, Query = 1, Set = 2, Reset = 3, Save = 4, Export = 5, Run = 6 });
wire_struct!(ServerboundTestInstanceBlockActionPacket {
    pos: BlockPos,
    action: TestInstanceAction,
    data: TestInstanceData
});

// The Java timestamp is local receive metadata and has no bytes on the wire.
wire_struct!(ServerboundUseItemOnPacket { hand: InteractionHand, hit_result: BlockHitResult, sequence: i32 => var });
wire_struct!(ServerboundUseItemPacket { hand: InteractionHand, sequence: i32 => var, y_rot: f32, x_rot: f32 });
