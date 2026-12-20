//! A copper golem statue keeps its pose in the block state, not the
//! block entity. Oxidation and waxing retain the same block entity.
use super::{BlockState, ChunkData, Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub(crate) const ID: &str = "minecraft:copper_golem_statue";
pub(crate) const OXIDIZED: &str = "minecraft:oxidized_copper_golem_statue";
pub(crate) const POSE: &str = "copper_golem_pose";
pub(crate) const POSES: [&str; 4] = ["standing", "sitting", "running", "star"];

pub(crate) fn named(name: &str) -> bool {
    matches!(
        name,
        ID | OXIDIZED
            | "minecraft:exposed_copper_golem_statue"
            | "minecraft:weathered_copper_golem_statue"
            | "minecraft:waxed_copper_golem_statue"
            | "minecraft:waxed_exposed_copper_golem_statue"
            | "minecraft:waxed_weathered_copper_golem_statue"
            | "minecraft:waxed_oxidized_copper_golem_statue"
    )
}

pub(crate) fn pose(state: &BlockState) -> io::Result<usize> {
    let Some(value) = state.property(POSE) else {
        return Ok(0);
    };
    POSES
        .iter()
        .position(|&p| *value == p)
        .ok_or_else(|| invalid("unknown copper golem pose"))
}

impl ChunkData {
    pub(crate) fn place_statue(
        &mut self,
        pos @ [x, y, z]: [i32; 3],
        name: Option<&str>,
    ) -> io::Result<()> {
        if self
            .block(x, y, z)
            .is_none_or(|s| !named(&s.name().to_string_lossy()))
        {
            return Err(invalid("not a copper golem statue"));
        }
        let mut components = Compound::new();
        if let Some(name) = name {
            let text = name.into();
            if !crate::anvil::valid_name(&text) {
                return Err(invalid("unsupported statue name"));
            }
            components.insert(crate::anvil::CUSTOM_NAME, Tag::String(text));
        }
        self.install_template_record(
            pos,
            [
                ("components", Tag::Compound(components)),
                ("id", Tag::String(ID.into())),
                ("keepPacked", Tag::Byte(0)),
            ]
            .into_iter()
            .collect(),
        )
    }

    fn statue_data(&self, pos @ [x, y, z]: [i32; 3]) -> io::Result<(usize, Item)> {
        let state = self
            .block(x, y, z)
            .filter(|s| named(&s.name().to_string_lossy()))
            .ok_or_else(|| invalid("missing statue block"))?;
        let (index, data) = self
            .find_block_entity_id(pos, ID)?
            .ok_or_else(|| invalid("missing statue block entity"))?;
        let mut item = Item::new(&state.name().to_string_lossy(), 1)?;
        item.set_statue_pose(POSES[pose(state)?])?;
        for (key, value) in data.iter() {
            if *key == "components" {
                let Tag::Compound(components) = value else {
                    return Err(invalid("invalid statue components"));
                };
                for (key, value) in components.iter() {
                    if *key == crate::anvil::CUSTOM_NAME
                        && let Tag::String(text) = value
                        && crate::anvil::valid_name(text)
                    {
                        item.set_custom_name(Some(&text.to_string_lossy()))?;
                    } else {
                        return Err(invalid("unsupported statue component"));
                    }
                }
            } else if *key == "keepPacked" || *key == "allow_op_features" {
                if !matches!(value, Tag::Byte(0)) {
                    return Err(invalid("protected statue tag"));
                }
            } else if !(*key == "id" || *key == "x" || *key == "y" || *key == "z") {
                return Err(invalid("unsupported statue tag"));
            }
        }
        Ok((index, item))
    }

    pub(crate) fn statue_item(&self, pos: [i32; 3]) -> io::Result<Item> {
        self.statue_data(pos).map(|(_, item)| item)
    }

    pub(crate) fn remove_statue(&mut self, pos: [i32; 3]) -> io::Result<Item> {
        let (index, item) = self.statue_data(pos)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.remove(index);
        Ok(item)
    }
}
