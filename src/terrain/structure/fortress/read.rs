use super::*;
use crate::terrain::read::{decode_snapshot, int, list, read_snapshot};
use std::path::Path;

impl FortressCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry)
    }
    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let root = decode_snapshot(bytes, b"RFRT")?;
        let mut bastions = [[[0; 2]; 4]; 4];
        let entries = list(&root["bastions"])?;
        if entries.len() != 4 {
            return Err(invalid("unexpected bastion start pool"));
        }
        for (row, entry) in bastions.iter_mut().zip(entries) {
            let coords = list(entry)?;
            if coords.len() != 8 {
                return Err(invalid("missing bastion rotation"));
            }
            for (offset, raw) in row.iter_mut().flatten().zip(coords) {
                *offset = int(raw)?;
                if !(-64..=64).contains(offset) {
                    return Err(invalid("invalid bastion center"));
                }
            }
        }
        let mut palette = vec![];
        for raw in list(&root["states"])? {
            let values = list(raw)?;
            if values.len() != 4 {
                return Err(invalid("missing fortress rotation"));
            }
            let mut states = [0; 4];
            let mut name = None;
            for (state, v) in states.iter_mut().zip(values) {
                *state = int(v)? as u32;
                let block = registry
                    .block_state(*state)
                    .ok_or_else(|| invalid("unknown fortress state"))?;
                let key = block.name.as_str();
                if !matches!(
                    key,
                    "minecraft:air"
                        | "minecraft:nether_bricks"
                        | "minecraft:nether_brick_fence"
                        | "minecraft:nether_brick_stairs"
                        | "minecraft:soul_sand"
                        | "minecraft:nether_wart"
                        | "minecraft:lava"
                ) || name.is_some_and(|n| n != key)
                {
                    return Err(invalid("unsupported fortress block"));
                }
                name = Some(key);
            }
            palette.push((
                states,
                name == Some("minecraft:nether_brick_fence"),
                name == Some("minecraft:lava"),
            ));
        }
        if palette.len() != 20 || root["pieces"].as_object().is_none_or(|v| v.len() != 13) {
            return Err(invalid("invalid fortress catalog dimensions"));
        }
        let mut geometry = std::array::from_fn(|_| Vec::new());
        let counts = [
            593, 1126, 545, 800, 621, 3157, 248, 216, 248, 248, 616, 716, 3361,
        ];
        for kind in Kind::FIXED {
            let [_, _, w, h, d] = kind.dimensions();
            let rows = root["pieces"][kind.id()]
                .as_array()
                .ok_or_else(|| invalid("missing fortress geometry"))?;
            if rows.len() != counts[kind as usize] {
                return Err(invalid("unexpected fortress geometry size"));
            }
            let cells = &mut geometry[kind as usize];
            cells.reserve(rows.len());
            // The throne fence and stalk room roof extend above their piece boxes.
            let height = match kind {
                Kind::Throne => h + 1,
                Kind::Stalk => h + 2,
                _ => h,
            };
            for row in rows {
                let [x, y, z, index] = list(row)? else {
                    return Err(invalid("malformed fortress cell"));
                };
                let [x, y, z, index] = [int(x)?, int(y)?, int(z)?, int(index)?];
                if !(0..w).contains(&x)
                    || !(0..d).contains(&z)
                    || !(-1..height).contains(&y)
                    || (index == -1) != (y == -1)
                {
                    return Err(invalid("invalid fortress local coordinates"));
                }
                let op = if index == -1 {
                    Op::Column
                } else {
                    let &(states, fence, lava) = palette
                        .get(index as usize)
                        .ok_or_else(|| invalid("invalid fortress palette index"))?;
                    Op::Block {
                        states,
                        fence,
                        lava,
                    }
                };
                cells.push(Cell { pos: [x, y, z], op });
            }
        }
        let chests = treasure::chest_states(registry)?;
        let id = |name| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing fortress block"))
        };
        Ok(Self {
            bastions,
            geometry,
            chests,
            bricks: id("minecraft:nether_bricks")?,
            spawner: id("minecraft:spawner")?,
        })
    }
}
