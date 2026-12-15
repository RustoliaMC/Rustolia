use super::*;
use crate::{
    phys::{BlockPos, Vec3},
    protocol::{pack_position, put_string, put_varint, read_string, unpack_position, varint},
};
use std::{
    collections::BTreeSet,
    io::{self, Read},
    sync::Arc,
};

/// Payload codec using protocol 777 registry IDs supplied by the caller.
pub trait DebugStreamCodec: Sized {
    fn decode(input: &mut &[u8]) -> io::Result<Self>;
    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()>;
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_array<const N: usize>(input: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

macro_rules! fixed {
    ($($kind:ty),+ $(,)?) => {$(
        impl DebugStreamCodec for $kind {
            fn decode(input: &mut &[u8]) -> io::Result<Self> {
                Ok(Self::from_be_bytes(read_array(input)?))
            }

            fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
                output.extend(self.to_be_bytes());
                Ok(())
            }
        }
    )+};
}

fixed!(i32, i64, f32, f64);

impl DebugStreamCodec for bool {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        Ok(read_array::<1>(input)?[0] != 0)
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(u8::from(*self));
        Ok(())
    }
}

impl DebugStreamCodec for BlockPos {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        Ok(unpack_position(i64::decode(input)?))
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        pack_position(*self).encode(output)
    }
}

impl DebugStreamCodec for Vec3 {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        Ok(Self::new(
            f64::decode(input)?,
            f64::decode(input)?,
            f64::decode(input)?,
        ))
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        for value in self.to_array() {
            value.encode(output)?;
        }
        Ok(())
    }
}

fn decode_varint(input: &mut &[u8]) -> io::Result<i32> {
    Ok(varint(input, 5)? as i32)
}

fn encode_varint(value: &i32, output: &mut Vec<u8>) -> io::Result<()> {
    put_varint(output, *value as u32 as usize);
    Ok(())
}

fn decode_registry_id(input: &mut &[u8]) -> io::Result<u32> {
    u32::try_from(decode_varint(input)?).map_err(|_| invalid("Negative debug registry ID"))
}

fn encode_registry_id(value: &u32, output: &mut Vec<u8>) -> io::Result<()> {
    let value = i32::try_from(*value).map_err(|_| invalid("Debug registry ID out of range"))?;
    encode_varint(&value, output)
}

fn decode_path_type(input: &mut &[u8]) -> io::Result<u32> {
    let value = decode_varint(input)? as u32;
    Ok(if value <= 26 { value } else { 0 })
}

fn encode_path_type(value: &u32, output: &mut Vec<u8>) -> io::Result<()> {
    if *value > 26 {
        return Err(invalid("Unknown debug path type ID"));
    }
    encode_registry_id(value, output)
}

fn decode_coordinates(input: &mut &[u8]) -> io::Result<BlockPos> {
    Ok([
        i32::decode(input)?,
        i32::decode(input)?,
        i32::decode(input)?,
    ])
}

fn encode_coordinates(pos: &BlockPos, output: &mut Vec<u8>) -> io::Result<()> {
    for component in pos {
        component.encode(output)?;
    }
    Ok(())
}

impl<T: DebugStreamCodec> DebugStreamCodec for Option<T> {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        decode_optional(input, T::decode)
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        encode_optional(self, output, T::encode)
    }
}

fn decode_optional<T>(
    input: &mut &[u8],
    decode: impl FnOnce(&mut &[u8]) -> io::Result<T>,
) -> io::Result<Option<T>> {
    if bool::decode(input)? {
        decode(input).map(Some)
    } else {
        Ok(None)
    }
}

fn encode_optional<T>(
    value: &Option<T>,
    output: &mut Vec<u8>,
    encode: impl FnOnce(&T, &mut Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    value.is_some().encode(output)?;
    if let Some(value) = value {
        encode(value, output)?;
    }
    Ok(())
}

fn decode_optional_varint(input: &mut &[u8]) -> io::Result<Option<i32>> {
    decode_optional(input, decode_varint)
}

fn encode_optional_varint(value: &Option<i32>, output: &mut Vec<u8>) -> io::Result<()> {
    encode_optional(value, output, encode_varint)
}

fn decode_collection<T: DebugStreamCodec, C: FromIterator<T>>(input: &mut &[u8]) -> io::Result<C> {
    let count = decode_registry_id(input)? as usize;
    (0..count).map(|_| T::decode(input)).collect()
}

fn encode_collection<'a, T: DebugStreamCodec + 'a>(
    values: impl ExactSizeIterator<Item = &'a T>,
    output: &mut Vec<u8>,
) -> io::Result<()> {
    let count = i32::try_from(values.len()).map_err(|_| invalid("Debug collection too large"))?;
    encode_varint(&count, output)?;
    for value in values {
        value.encode(output)?;
    }
    Ok(())
}

impl<T: DebugStreamCodec> DebugStreamCodec for Vec<T> {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        decode_collection(input)
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        encode_collection(self.iter(), output)
    }
}

impl<T: DebugStreamCodec + Ord> DebugStreamCodec for BTreeSet<T> {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        decode_collection(input)
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        encode_collection(self.iter(), output)
    }
}

fn decode_short_string(input: &mut &[u8]) -> io::Result<String> {
    read_string(input, 255).map(str::to_owned)
}

fn encode_limited_string(value: &str, limit: usize, output: &mut Vec<u8>) -> io::Result<()> {
    if value.encode_utf16().count() > limit {
        return Err(invalid("Debug string exceeds UTF-16 limit"));
    }
    put_string(output, value);
    Ok(())
}

fn encode_short_string(value: &String, output: &mut Vec<u8>) -> io::Result<()> {
    encode_limited_string(value, 255, output)
}

impl DebugStreamCodec for String {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        read_string(input, 32_767).map(str::to_owned)
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        encode_limited_string(self, 32_767, output)
    }
}

macro_rules! composite {
    ($kind:ty { $($field:ident $(=> ($decode:path, $encode:path))?),* $(,)? }) => {
        impl DebugStreamCodec for $kind {
            fn decode(input: &mut &[u8]) -> io::Result<Self> {
                Ok(Self { $($field: composite!(@decode input $(, $decode)?)?),* })
            }

            fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
                $(composite!(@encode &self.$field, output $(, $encode)?)?;)*
                Ok(())
            }
        }
    };
    (@decode $input:ident) => { DebugStreamCodec::decode($input) };
    (@decode $input:ident, $decode:path) => { $decode($input) };
    (@encode $value:expr, $output:ident) => { DebugStreamCodec::encode($value, $output) };
    (@encode $value:expr, $output:ident, $encode:path) => { $encode($value, $output) };
}

composite!(DebugBeeInfo {
    hive_pos, flower_pos, travel_ticks => (decode_varint, encode_varint), blacklisted_hives,
});
composite!(DebugBrainDump {
    name,
    profession,
    xp,
    health,
    max_health,
    inventory,
    wants_golem,
    anger_level,
    activities,
    behaviors,
    memories,
    gossips,
    pois,
    potential_pois,
});
composite!(DebugBreezeInfo { attack_target => (decode_optional_varint, encode_optional_varint), jump_target });
composite!(DebugGameEventInfo { event => (decode_registry_id, encode_registry_id), pos });
composite!(DebugGameEventListenerInfo { listener_radius => (decode_varint, encode_varint) });
composite!(DebugGoalInfo { goals });
composite!(DebugGoal {
    priority => (decode_varint, encode_varint), is_running,
    name => (decode_short_string, encode_short_string),
});
composite!(DebugHiveInfo {
    block_type => (decode_registry_id, encode_registry_id),
    occupant_count => (decode_varint, encode_varint),
    honey_level => (decode_varint, encode_varint), sedated,
});
composite!(DebugPoiInfo {
    pos, poi_type => (decode_registry_id, encode_registry_id),
    free_ticket_count => (decode_varint, encode_varint),
});
composite!(DebugStructureInfo {
    bounding_box,
    pieces
});
composite!(DebugStructurePiece {
    bounding_box,
    is_start
});
composite!(DebugPathInfo {
    path,
    max_node_distance
});
composite!(DebugPathNode {
    pos => (decode_coordinates, encode_coordinates),
    walked_distance, cost_malus, closed, path_type => (decode_path_type, encode_path_type), f,
});

impl DebugStreamCodec for DebugBoundingBox {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let a = BlockPos::decode(input)?;
        let b = BlockPos::decode(input)?;
        Ok(Self {
            min: std::array::from_fn(|axis| a[axis].min(b[axis])),
            max: std::array::from_fn(|axis| a[axis].max(b[axis])),
        })
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        self.min.encode(output)?;
        self.max.encode(output)
    }
}

impl DebugStreamCodec for DebugEntityBlockIntersection {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        Ok(Self::from_id(decode_varint(input)?))
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        encode_varint(&(*self as i32), output)
    }
}

impl DebugStreamCodec for DebugPath {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let reached = bool::decode(input)?;
        let next_node_index = i32::decode(input)?;
        let target = BlockPos::decode(input)?;
        let nodes = Vec::decode(input)?;
        let open_set = Vec::decode(input)?;
        let closed_set = Vec::decode(input)?;
        let mut seen = BTreeSet::new();
        let target_nodes = Vec::<DebugPathNode>::decode(input)?
            .into_iter()
            .filter(|node| seen.insert(node.pos))
            .collect();
        Ok(Self {
            reached,
            next_node_index,
            target,
            nodes,
            debug_data: Arc::new(DebugPathData {
                open_set,
                closed_set,
                target_nodes,
            }),
        })
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        if self.debug_data.target_nodes.is_empty() {
            return Err(invalid("Missing path debug targets"));
        }
        self.reached.encode(output)?;
        self.next_node_index.encode(output)?;
        self.target.encode(output)?;
        self.nodes.encode(output)?;
        self.debug_data.open_set.encode(output)?;
        self.debug_data.closed_set.encode(output)?;
        let mut seen = BTreeSet::new();
        let targets: Vec<_> = self
            .debug_data
            .target_nodes
            .iter()
            .filter(|node| seen.insert(node.pos))
            .collect();
        encode_collection(targets.into_iter(), output)
    }
}

impl DebugStreamCodec for DebugSubscription {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        DebugSubscriptions::by_id(decode_registry_id(input)?)
            .ok_or_else(|| invalid("Unknown debug subscription"))
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        encode_registry_id(&self.id(), output)
    }
}

impl DebugValue {
    fn decode_value(subscription: DebugSubscription, input: &mut &[u8]) -> io::Result<Self> {
        use DebugSubscription as Subscription;
        Ok(match subscription {
            Subscription::DedicatedServerTickTime => {
                return Err(invalid("Subscription has no value codec"));
            }
            Subscription::Bees => Self::Bees(DebugBeeInfo::decode(input)?),
            Subscription::Brains => Self::Brains(Box::new(DebugBrainDump::decode(input)?)),
            Subscription::Breezes => Self::Breezes(DebugBreezeInfo::decode(input)?),
            Subscription::GoalSelectors => Self::GoalSelectors(DebugGoalInfo::decode(input)?),
            Subscription::EntityPaths => Self::EntityPaths(DebugPathInfo::decode(input)?),
            Subscription::EntityBlockIntersections => {
                Self::EntityBlockIntersections(DebugEntityBlockIntersection::decode(input)?)
            }
            Subscription::BeeHives => Self::BeeHives(DebugHiveInfo::decode(input)?),
            Subscription::Pois => Self::Pois(DebugPoiInfo::decode(input)?),
            Subscription::RedstoneWireOrientations => {
                let index = decode_registry_id(input)?;
                if index >= 48 {
                    return Err(invalid("Unknown redstone orientation"));
                }
                Self::RedstoneWireOrientations(index as u8)
            }
            Subscription::VillageSections => Self::VillageSections,
            Subscription::Raids => Self::Raids(Vec::decode(input)?),
            Subscription::Structures => Self::Structures(Vec::decode(input)?),
            Subscription::GameEventListeners => {
                Self::GameEventListeners(DebugGameEventListenerInfo::decode(input)?)
            }
            Subscription::NeighborUpdates => Self::NeighborUpdates(BlockPos::decode(input)?),
            Subscription::GameEvents => Self::GameEvents(DebugGameEventInfo::decode(input)?),
        })
    }

    fn encode_value(&self, output: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Self::Bees(value) => value.encode(output),
            Self::Brains(value) => value.encode(output),
            Self::Breezes(value) => value.encode(output),
            Self::GoalSelectors(value) => value.encode(output),
            Self::EntityPaths(value) => value.encode(output),
            Self::EntityBlockIntersections(value) => value.encode(output),
            Self::BeeHives(value) => value.encode(output),
            Self::Pois(value) => value.encode(output),
            Self::RedstoneWireOrientations(index) if *index < 48 => {
                encode_registry_id(&u32::from(*index), output)
            }
            Self::RedstoneWireOrientations(_) => Err(invalid("Unknown redstone orientation")),
            Self::VillageSections => Ok(()),
            Self::Raids(value) => value.encode(output),
            Self::Structures(value) => value.encode(output),
            Self::GameEventListeners(value) => value.encode(output),
            Self::NeighborUpdates(value) => value.encode(output),
            Self::GameEvents(value) => value.encode(output),
        }
    }
}

impl DebugStreamCodec for DebugUpdate {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let subscription = DebugSubscription::decode(input)?;
        if !subscription.has_value_codec() {
            return Err(invalid("Subscription has no value codec"));
        }
        let value = decode_optional(input, |input| DebugValue::decode_value(subscription, input))?;
        Ok(Self {
            subscription,
            value,
        })
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        if !self.subscription.has_value_codec()
            || self
                .value
                .as_ref()
                .is_some_and(|v| v.subscription() != self.subscription)
        {
            return Err(invalid("Invalid value for debug subscription"));
        }
        self.subscription.encode(output)?;
        encode_optional(&self.value, output, DebugValue::encode_value)
    }
}

impl DebugStreamCodec for DebugEvent {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let subscription = DebugSubscription::decode(input)?;
        let value = DebugValue::decode_value(subscription, input)?;
        Ok(Self { value })
    }

    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        self.value.subscription().encode(output)?;
        self.value.encode_value(output)
    }
}

impl DebugPacket {
    /// Write the payload for this packet variant. The play connection supplies the packet ID.
    pub fn encode_payload(&self, output: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Self::Chunk(pos, update) => {
                pos.packed().encode(output)?;
                update.encode(output)
            }
            Self::Block(pos, update) => {
                pos.encode(output)?;
                update.encode(output)
            }
            Self::Entity(id, update) => {
                encode_varint(id, output)?;
                update.encode(output)
            }
            Self::Event(event) => event.encode(output),
        }
    }
}
