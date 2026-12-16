use super::{BlockState, ChunkData};
use crate::nbt::{Compound, Tag};
use crate::protocol_game::{
    CommandBlockMode, JigsawJoint, Mirror, Rotation, ServerboundSetCommandBlockPacket,
    ServerboundSetJigsawBlockPacket, ServerboundSetStructureBlockPacket,
    ServerboundSetTestBlockPacket, StructureMode, TestBlockMode,
};
use std::io;

const COMMAND: &str = "minecraft:command_block";
const REPEATING: &str = "minecraft:repeating_command_block";
const CHAIN: &str = "minecraft:chain_command_block";
const JIGSAW: &str = "minecraft:jigsaw";
pub(crate) const STRUCTURE: &str = "minecraft:structure_block";
const TEST: &str = "minecraft:test_block";

pub(crate) type StructureArea = ([i32; 3], [i32; 3]);

pub(crate) enum Edit {
    Command(ServerboundSetCommandBlockPacket),
    Jigsaw(ServerboundSetJigsawBlockPacket),
    Structure(ServerboundSetStructureBlockPacket),
    Test(ServerboundSetTestBlockPacket),
}

impl Edit {
    pub(crate) fn pos(&self) -> [i32; 3] {
        match self {
            Self::Command(packet) => packet.pos,
            Self::Jigsaw(packet) => packet.pos,
            Self::Structure(packet) => packet.pos,
            Self::Test(packet) => packet.position,
        }
    }

    fn entity(&self, state: &BlockState) -> Option<&'static str> {
        let kind = match self {
            Self::Command(_)
                if [COMMAND, REPEATING, CHAIN]
                    .iter()
                    .any(|&id| *state.name() == id) =>
            {
                return Some(COMMAND);
            }
            Self::Command(_) => return None,
            Self::Jigsaw(_) => JIGSAW,
            Self::Structure(_) => STRUCTURE,
            Self::Test(_) => TEST,
        };
        (*state.name() == kind).then_some(kind)
    }

    fn apply(
        self,
        state: &BlockState,
        fields: &mut Compound,
        scanned: Option<StructureArea>,
    ) -> BlockState {
        match self {
            Self::Command(packet) => {
                fields.insert("Command", string(packet.command));
                fields.insert("SuccessCount", Tag::Int(0));
                fields.insert("TrackOutput", flag(packet.flags.track_output));
                fields.insert("auto", flag(packet.flags.automatic));
                if !packet.flags.track_output {
                    fields.remove("LastOutput");
                }
                let name = match packet.mode {
                    CommandBlockMode::Sequence => CHAIN,
                    CommandBlockMode::Auto => REPEATING,
                    CommandBlockMode::Redstone => COMMAND,
                };
                state
                    .clone()
                    .with_name(name)
                    .with_property(
                        "facing",
                        state
                            .property("facing")
                            .cloned()
                            .unwrap_or_else(|| "north".into()),
                    )
                    .with_property(
                        "conditional",
                        if packet.flags.conditional {
                            "true"
                        } else {
                            "false"
                        },
                    )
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
                let (offset, size) = scanned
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
        }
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
        scanned: Option<StructureArea>,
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
        let state = edit.apply(&old, &mut fields, scanned);
        // Packet UTF limits count UTF-16 units, but saved NBT has a 16-bit
        // modified UTF-8 byte length. Avoid publishing an unsavable chunk.
        let record = Tag::Compound(fields);
        if crate::nbt::write_network(&record).is_err() {
            return Ok(None);
        }
        self.set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        let Some(Tag::List(entities)) = self.fields.get_mut("block_entities") else {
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
            JIGSAW => JIGSAW,
            STRUCTURE => STRUCTURE,
            TEST => TEST,
            _ => return None,
        };
        let (_, fields) = self.find_block_entity_id(pos, kind).ok()??;
        update_tag(state, fields)
    }
}
