use std::{fmt, io, str::FromStr};

use crate::chat::ComponentSerialization;
use crate::nbt::{self, Limits, Tag};
use crate::protocol::{pack_position, unpack_position};
use crate::util_runtime::debug::DebugStreamCodec;

use super::wire::{STRING_LIMIT, invalid};
use super::{PacketReader, PacketWriter, WireCodec};

pub use super::wire::ByteArray;
pub use crate::chat::Component;
pub use crate::phys::{BlockPos, Vec3};
pub use crate::region::ChunkPos;
pub use crate::util_runtime::debug::{DebugEvent, DebugSubscription, DebugUpdate, DebugValue};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identifier(String);

impl Identifier {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Identifier {
    type Err = io::Error;

    fn from_str(text: &str) -> io::Result<Self> {
        let (namespace, path) = text.split_once(':').unwrap_or(("minecraft", text));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        let valid = |ch: u8| ch.is_ascii_lowercase() || ch.is_ascii_digit() || b"_.-".contains(&ch);
        if !namespace.bytes().all(valid) || !path.bytes().all(|ch| valid(ch) || ch == b'/') {
            return Err(invalid("invalid resource location"));
        }
        Ok(Self(format!("{namespace}:{path}")))
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl WireCodec for Identifier {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        input.string(STRING_LIMIT)?.parse()
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.string(self.as_str(), STRING_LIMIT)
    }
}

impl WireCodec for BlockPos {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(unpack_position(i64::read(input)?))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        let packed = pack_position(*self);
        if unpack_position(packed) != *self {
            return Err(invalid("block position outside packed coordinate range"));
        }
        packed.write(output)
    }
}

impl WireCodec for ChunkPos {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self::from_packed(i64::read(input)?))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        self.packed().write(output)
    }
}

wire_struct!(Vec3i { x: i32 => var, y: i32 => var, z: i32 => var });

impl WireCodec for Vec3 {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self::new(
            f64::read(input)?,
            f64::read(input)?,
            f64::read(input)?,
        ))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        for value in self.to_array() {
            value.write(output)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl SectionPos {
    pub const fn packed(self) -> i64 {
        ((self.x as i64 & 0x3f_ffff) << 42)
            | ((self.z as i64 & 0x3f_ffff) << 20)
            | (self.y as i64 & 0xf_ffff)
    }

    pub const fn from_packed(value: i64) -> Self {
        Self {
            x: (value >> 42) as i32,
            y: ((value << 44) >> 44) as i32,
            z: ((value << 22) >> 42) as i32,
        }
    }
}

impl WireCodec for SectionPos {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        Ok(Self::from_packed(i64::read(input)?))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        let packed = self.packed();
        if Self::from_packed(packed) != *self {
            return Err(invalid("section outside packed coordinate range"));
        }
        packed.write(output)
    }
}

impl WireCodec for Component {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        ComponentSerialization::read_network(&mut input.input, Limits::default())
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.put(&ComponentSerialization::write_network(self)?)
    }
}

pub(super) fn read_trusted_component(input: &mut PacketReader<'_, '_>) -> io::Result<Component> {
    ComponentSerialization::read_network(&mut input.input, Limits::uncompressed())
}

pub(super) fn read_trusted_optional_component(
    input: &mut PacketReader<'_, '_>,
) -> io::Result<Option<Component>> {
    bool::read(input)?
        .then(|| read_trusted_component(input))
        .transpose()
}

impl WireCodec for nbt::Compound {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        let (tag, bytes) = nbt::read_network_prefix(input.input, Limits::uncompressed())
            .map_err(io::Error::other)?;
        let Tag::Compound(compound) = tag else {
            return Err(invalid("expected a compound NBT tag"));
        };
        input.take(bytes)?;
        Ok(compound)
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        output.put(&nbt::write_network(&Tag::Compound(self.clone())).map_err(io::Error::other)?)
    }
}

macro_rules! debug_payload {
    ($($ty:ty => $value:ident),+ $(,)?) => {$(
        impl WireCodec for $ty {
            fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
                let payload: Self = DebugStreamCodec::decode(&mut input.input)?;
                $value(&payload)?;
                Ok(payload)
            }

            fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
                $value(self)?;
                let mut value = Vec::new();
                DebugStreamCodec::encode(self, &mut value)?;
                output.put(&value)
            }
        }
    )+};
}
use crate::util_runtime::debug::DebugSubscriptions;
debug_payload!(
    DebugEvent => validate_event,
    DebugUpdate => validate_update,
);

fn validate_event(event: &DebugEvent) -> io::Result<()> {
    validate_debug_value(&event.value)
}

fn validate_update(update: &DebugUpdate) -> io::Result<()> {
    update.value.as_ref().map_or(Ok(()), validate_debug_value)
}

impl WireCodec for DebugSubscription {
    fn read(input: &mut PacketReader<'_, '_>) -> io::Result<Self> {
        DebugSubscriptions::by_id(super::wire::read_id(input)?)
            .ok_or_else(|| invalid("unknown debug subscription"))
    }

    fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        super::wire::write_id(self.id(), output)
    }
}

fn validate_debug_value(value: &DebugValue) -> io::Result<()> {
    let finite = match value {
        DebugValue::Brains(info) => info.health.is_finite() && info.max_health.is_finite(),
        DebugValue::GameEvents(info) => info.pos.to_array().into_iter().all(f64::is_finite),
        DebugValue::EntityPaths(info) => {
            let data = &info.path.debug_data;
            info.max_node_distance.is_finite()
                && info
                    .path
                    .nodes
                    .iter()
                    .chain(&data.open_set)
                    .chain(&data.closed_set)
                    .chain(&data.target_nodes)
                    .all(|node| {
                        node.walked_distance.is_finite()
                            && node.cost_malus.is_finite()
                            && node.f.is_finite()
                    })
        }
        _ => true,
    };
    if !finite {
        return Err(invalid("non-finite debug subscription value"));
    }
    Ok(())
}

wire_enum!(InteractionHand { MainHand = 0, OffHand = 1 });
wire_enum!(SignTextSlot { Back = 0, Front = 1 });
wire_enum!(EntityAnchor { Feet = 0, Eyes = 1 });
wire_enum!(Direction { Down = 0, Up = 1, North = 2, South = 3, West = 4, East = 5 });
wire_enum!(GameMode { Survival = 0, Creative = 1, Adventure = 2, Spectator = 3 });
wire_enum!(Rotation { None = 0, Clockwise90 = 1, Clockwise180 = 2, Counterclockwise90 = 3 });
wire_enum!(SwingAnimationType { None = 0, Whack = 1, Stab = 2 });

wire_struct!(SwingAnimation { kind: SwingAnimationType, duration: i32 => var });
wire_struct!(GameRuleEntry {
    rule: Identifier,
    value: String
});

wire_struct!(
    /// The hit coordinates are relative to the block's lower corner.
    BlockHitResult {
        pos: BlockPos,
        face: Direction,
        click_x: f32,
        click_y: f32,
        click_z: f32,
        inside: bool,
        world_border_hit: bool,
    }
);

impl BlockHitResult {
    pub fn location(&self) -> Vec3 {
        Vec3::from(self.pos)
            + Vec3::new(
                self.click_x.into(),
                self.click_y.into(),
                self.click_z.into(),
            )
    }
}

wire_enum!(TestInstanceStatus { Cleared = 0, Running = 1, Finished = 2 });
wire_struct!(TestInstanceData {
    test: Option<Identifier>,
    size: Vec3i,
    rotation: Rotation,
    ignore_entities: bool,
    status: TestInstanceStatus,
    error_message: Option<Component>,
});
