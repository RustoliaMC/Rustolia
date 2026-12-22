use super::{BlockState, ChunkData};
use crate::nbt::{Compound, Tag};
#[cfg(test)]
use crate::protocol_game::{CommandBlockMode, ServerboundSetCommandBlockPacket};
use crate::protocol_game::{
    JigsawJoint, Mirror, Rotation, ServerboundSetJigsawBlockPacket,
    ServerboundSetStructureBlockPacket, ServerboundSetTestBlockPacket,
    ServerboundTestInstanceBlockActionPacket, StructureMode, TestBlockMode, TestInstanceAction,
    TestInstanceStatus,
};
use std::io;
use std::sync::Arc;

const COMMAND_BLOCK: &str = "minecraft:command_block";
const REPEATING_COMMAND_BLOCK: &str = "minecraft:repeating_command_block";
const CHAIN_COMMAND_BLOCK: &str = "minecraft:chain_command_block";
const JIGSAW: &str = "minecraft:jigsaw";
pub(crate) const STRUCTURE: &str = "minecraft:structure_block";
const TEST: &str = "minecraft:test_block";
pub(crate) const TEST_INSTANCE: &str = "minecraft:test_instance_block";

pub(crate) type StructureArea = ([i32; 3], [i32; 3]);

#[cfg(test)]
fn is_command_block(name: &str) -> bool {
    matches!(
        name,
        COMMAND_BLOCK | REPEATING_COMMAND_BLOCK | CHAIN_COMMAND_BLOCK
    )
}

pub(crate) enum Edit {
    #[cfg(test)]
    CommandBlock(ServerboundSetCommandBlockPacket),
    Jigsaw(ServerboundSetJigsawBlockPacket),
    Structure(ServerboundSetStructureBlockPacket),
    Test(ServerboundSetTestBlockPacket),
    TestInstance(Box<ServerboundTestInstanceBlockActionPacket>),
}

impl Edit {
    pub(crate) fn pos(&self) -> [i32; 3] {
        match self {
            #[cfg(test)]
            Self::CommandBlock(packet) => packet.pos,
            Self::Jigsaw(packet) => packet.pos,
            Self::Structure(packet) => packet.pos,
            Self::Test(packet) => packet.position,
            Self::TestInstance(packet) => packet.pos,
        }
    }

    fn entity(&self, state: &BlockState) -> Option<&'static str> {
        let kind = match self {
            #[cfg(test)]
            Self::CommandBlock(_) => {
                return is_command_block(&state.name().to_string_lossy()).then_some(COMMAND_BLOCK);
            }
            Self::Jigsaw(_) => JIGSAW,
            Self::Structure(_) => STRUCTURE,
            Self::Test(_) => TEST,
            Self::TestInstance(_) => TEST_INSTANCE,
        };
        (*state.name() == kind).then_some(kind)
    }

    fn apply(
        self,
        state: &BlockState,
        fields: &mut Compound,
        area: Option<StructureArea>,
    ) -> io::Result<BlockState> {
        Ok(match self {
            #[cfg(test)]
            Self::CommandBlock(packet) => {
                fields.insert("Command", string(packet.command));
                fields.insert("TrackOutput", flag(packet.flags.track_output));
                fields.insert("auto", flag(packet.flags.automatic));
                if !packet.flags.track_output {
                    fields.remove("LastOutput");
                }
                for key in ["conditionMet", "powered"] {
                    if fields.get(key).is_none() {
                        fields.insert(key, flag(false));
                    }
                }
                if fields.get("SuccessCount").is_none() {
                    fields.insert("SuccessCount", Tag::Int(0));
                }
                if fields.get("UpdateLastExecution").is_none() {
                    fields.insert("UpdateLastExecution", flag(true));
                }
                let name = match packet.mode {
                    CommandBlockMode::Sequence => CHAIN_COMMAND_BLOCK,
                    CommandBlockMode::Auto => REPEATING_COMMAND_BLOCK,
                    CommandBlockMode::Redstone => COMMAND_BLOCK,
                };
                state
                    .clone()
                    .with_name(name)
                    .with_property("conditional", packet.flags.conditional.to_string())
            }
            Self::Jigsaw(packet) => {
                fields.insert("name", string(packet.name.as_str()));
                fields.insert("target", string(packet.target.as_str()));
                fields.insert("pool", string(packet.pool.as_str()));
                fields.insert("final_state", string(packet.final_state));
                fields.insert(
                    "joint",
                    string(match packet.joint {
                        JigsawJoint::Rollable => "rollable",
                        JigsawJoint::Aligned => "aligned",
                    }),
                );
                fields.insert("placement_priority", Tag::Int(packet.placement_priority));
                fields.insert("selection_priority", Tag::Int(packet.selection_priority));
                state.clone()
            }
            Self::Structure(packet) => {
                fields.insert("name", string(packet.name));
                fields.insert("metadata", string(packet.data));
                let (offset, size) = area
                    .unwrap_or_else(|| (packet.offset.map(i32::from), packet.size.map(i32::from)));
                for (key, value) in ["posX", "posY", "posZ"].into_iter().zip(offset) {
                    fields.insert(key, Tag::Int(value));
                }
                for (key, value) in ["sizeX", "sizeY", "sizeZ"].into_iter().zip(size) {
                    fields.insert(key, Tag::Int(value));
                }
                fields.insert(
                    "rotation",
                    string(match packet.rotation {
                        Rotation::None => "NONE",
                        Rotation::Clockwise90 => "CLOCKWISE_90",
                        Rotation::Clockwise180 => "CLOCKWISE_180",
                        Rotation::Counterclockwise90 => "COUNTERCLOCKWISE_90",
                    }),
                );
                fields.insert(
                    "mirror",
                    string(match packet.mirror {
                        Mirror::None => "NONE",
                        Mirror::LeftRight => "LEFT_RIGHT",
                        Mirror::FrontBack => "FRONT_BACK",
                    }),
                );
                let mode = match packet.mode {
                    StructureMode::Save => "SAVE",
                    StructureMode::Load => "LOAD",
                    StructureMode::Corner => "CORNER",
                    StructureMode::Data => "DATA",
                };
                fields.insert("mode", string(mode));
                fields.insert("ignoreEntities", flag(packet.flags.ignore_entities));
                fields.insert("strict", flag(packet.flags.strict));
                fields.insert("showair", flag(packet.flags.show_air));
                fields.insert("showboundingbox", flag(packet.flags.show_bounding_box));
                fields.insert("integrity", Tag::Float(packet.integrity.to_bits()));
                fields.insert("seed", Tag::Long(packet.seed));
                state
                    .clone()
                    .with_property("mode", mode.to_ascii_lowercase())
            }
            Self::Test(packet) => {
                let mode = match packet.mode {
                    TestBlockMode::Start => "start",
                    TestBlockMode::Log => "log",
                    TestBlockMode::Fail => "fail",
                    TestBlockMode::Accept => "accept",
                };
                fields.insert("mode", string(mode));
                fields.insert("message", string(packet.message));
                state.clone().with_property("mode", mode)
            }
            Self::TestInstance(packet) => {
                let mut data = packet.data;
                if packet.action == TestInstanceAction::Reset {
                    data.status = TestInstanceStatus::Cleared;
                    data.error_message = None;
                    fields.remove("errors");
                }
                let [x, y, z] = [data.size.x, data.size.y, data.size.z];
                let mut tag: Compound = [
                    ("size", Tag::IntArray(vec![x, y, z])),
                    (
                        "rotation",
                        string(
                            crate::blocks_extra::transform::Rotation::from_id(data.rotation as i32)
                                .serialized_name(),
                        ),
                    ),
                    ("ignore_entities", flag(data.ignore_entities)),
                    (
                        "status",
                        string(match data.status {
                            TestInstanceStatus::Cleared => "cleared",
                            TestInstanceStatus::Running => "running",
                            TestInstanceStatus::Finished => "finished",
                        }),
                    ),
                ]
                .into_iter()
                .collect();
                if let Some(test) = data.test {
                    tag.insert("test", string(test.as_str()));
                }
                if let Some(message) = data.error_message {
                    tag.insert(
                        "error_message",
                        crate::chat::ComponentSerialization::to_nbt(&message)
                            .map_err(io::Error::other)?,
                    );
                }
                fields.insert("data", Tag::Compound(tag));
                state.clone()
            }
        })
    }
}

fn string(value: impl Into<crate::nbt::NbtString>) -> Tag {
    Tag::String(value.into())
}

fn flag(value: bool) -> Tag {
    Tag::Byte(i8::from(value))
}

impl ChunkData {
    pub(crate) fn edit_operator_block(
        &mut self,
        edit: Edit,
        area: Option<StructureArea>,
    ) -> io::Result<Option<(BlockState, BlockState)>> {
        let pos @ [x, y, z] = edit.pos();
        let Some(old) = self.block(x, y, z).cloned() else {
            return Ok(None);
        };
        let Some(kind) = edit.entity(&old) else {
            return Ok(None);
        };
        // Flat worlds and earlier saves can have the palette entry without its entity.
        self.add_empty_entity_id(pos, kind)?;
        let (index, existing) = self
            .find_block_entity_id(pos, kind)?
            .ok_or_else(|| crate::protocol::invalid("missing operator block entity"))?;
        let mut fields = existing.clone();
        let state = edit.apply(&old, &mut fields, area)?;
        // Packet UTF limits count UTF-16 units, but saved NBT has a 16-bit
        // modified UTF-8 byte length. Avoid publishing an unsavable chunk.
        let record = Tag::Compound(fields);
        if crate::nbt::write_network(&record).is_err() {
            return Ok(None);
        }
        self.set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(crate::protocol::invalid("missing block entity list"));
        };
        entities[index] = record;
        if old == state {
            // Viewers drop updates no newer than the chunk they already received.
            self.block_revision = self.block_revision.wrapping_add(1);
        }
        Ok(Some((old, state)))
    }
}

pub(crate) fn update_tag(state: &BlockState, fields: &Compound) -> Option<(&'static str, Tag)> {
    let (kind, keys): (_, &[&str]) = match state.name().to_string_lossy().as_str() {
        COMMAND_BLOCK | REPEATING_COMMAND_BLOCK | CHAIN_COMMAND_BLOCK => (
            COMMAND_BLOCK,
            &[
                "Command",
                "SuccessCount",
                "LastOutput",
                "TrackOutput",
                "UpdateLastExecution",
                "auto",
                "conditionMet",
                "powered",
            ],
        ),
        JIGSAW => (
            JIGSAW,
            &[
                "name",
                "target",
                "pool",
                "final_state",
                "joint",
                "placement_priority",
                "selection_priority",
            ],
        ),
        STRUCTURE => (
            STRUCTURE,
            &[
                "name",
                "author",
                "metadata",
                "posX",
                "posY",
                "posZ",
                "sizeX",
                "sizeY",
                "sizeZ",
                "rotation",
                "mirror",
                "mode",
                "ignoreEntities",
                "strict",
                "powered",
                "showair",
                "showboundingbox",
                "integrity",
                "seed",
            ],
        ),
        TEST => (TEST, &["mode", "message", "powered"]),
        TEST_INSTANCE => (TEST_INSTANCE, &["data", "errors"]),
        _ => return None,
    };
    if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == kind) {
        return None;
    }
    let tag: Compound = keys
        .iter()
        .filter_map(|&key| Some((key, fields.get(key)?.clone())))
        .collect();
    Some((kind, Tag::Compound(tag)))
}

impl ChunkData {
    pub(crate) fn operator_update(
        &self,
        pos: [i32; 3],
        state: &BlockState,
    ) -> Option<(&'static str, Tag)> {
        let kind = match state.name().to_string_lossy().as_str() {
            COMMAND_BLOCK | REPEATING_COMMAND_BLOCK | CHAIN_COMMAND_BLOCK => COMMAND_BLOCK,
            JIGSAW => JIGSAW,
            STRUCTURE => STRUCTURE,
            TEST => TEST,
            TEST_INSTANCE => TEST_INSTANCE,
            _ => return None,
        };
        let (_, fields) = self.find_block_entity_id(pos, kind).ok()??;
        update_tag(state, fields)
    }
}

impl ChunkData {
    pub(crate) fn place_structure_block(
        &mut self,
        pos @ [x, y, z]: [i32; 3],
        state: BlockState,
        entity: Option<Compound>,
    ) -> io::Result<BlockState> {
        let mut removed = false;
        if let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        {
            let before = entities.len();
            entities.retain(|tag| {
                let Tag::Compound(fields) = tag else {
                    return true;
                };
                ["x", "y", "z"]
                    .into_iter()
                    .zip(pos)
                    .any(|(axis, value)| fields.get(axis) != Some(&Tag::Int(value)))
            });
            removed = before != entities.len();
        }
        let replaced_entity = removed || entity.is_some();
        if let Some(entity) = entity {
            self.install_template_record(pos, entity)?;
        }
        let old = self
            .set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        if old == state && replaced_entity {
            self.block_revision = self.block_revision.wrapping_add(1);
        }
        Ok(old)
    }
}
