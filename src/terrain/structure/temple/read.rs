use super::super::super::read::{decode_snapshot, int, list, read_snapshot};
use super::*;
use serde_json::Value;
use std::path::Path;

impl TempleCatalog {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        let root = decode_snapshot(bytes, b"RTMP")?;
        let mut chests = [0; 4];
        for (id, facing) in chests.iter_mut().zip(["north", "east", "south", "west"]) {
            *id = registry
                .block_state_id(
                    "minecraft:chest",
                    &[
                        ("type", "single"),
                        ("waterlogged", "false"),
                        ("facing", facing),
                    ],
                )
                .ok_or_else(|| invalid("missing chest state"))?;
        }
        let id = |key| {
            registry
                .default_block_state(key)
                .ok_or_else(|| invalid("missing temple block"))
        };
        Ok(Self {
            jungle: geometry(&root["jungle"], registry, TempleKind::Jungle)?,
            desert: geometry(&root["desert"], registry, TempleKind::Desert)?,
            palette: Palette {
                chests,
                moss: id("minecraft:mossy_cobblestone")?,
                sand: id("minecraft:sand")?,
                suspicious: id("minecraft:suspicious_sand")?,
            },
        })
    }
}

fn pos(data: &[Value], kind: TempleKind) -> io::Result<[i32; 3]> {
    let [x, y, z] = data else {
        return Err(invalid("invalid temple coordinates"));
    };
    let [x, y, z] = [int(x)?, int(y)?, int(z)?];
    let [w, h, d] = kind.dimensions();
    if !(0..w).contains(&x) || !(0..d).contains(&z) || !(-16..h).contains(&y) {
        return Err(invalid("temple cell outside piece"));
    }
    Ok([x, y, z])
}

fn geometry(v: &Value, registry: &RegistrySnapshot, kind: TempleKind) -> io::Result<Geometry> {
    let jungle = kind == TempleKind::Jungle;
    let mut palette = vec![];
    for row in list(&v["states"])? {
        let values = list(row)?;
        if values.len() != 5 || values[4] != false {
            return Err(invalid("unsupported temple shape update"));
        }
        let mut ids = [0; 4];
        for (id, raw) in ids.iter_mut().zip(values) {
            *id = int(raw)? as u32;
            if registry.block_metadata(*id).is_none() {
                return Err(invalid("unknown template block state"));
            }
        }
        palette.push(ids);
    }
    let resolve = |v: &Value| {
        palette
            .get(int(v)? as usize)
            .copied()
            .ok_or_else(|| invalid("unknown template palette entry"))
    };
    let rows = v["cells"]
        .as_array()
        .filter(|r| r.len() == if jungle { 2302 } else { 7080 })
        .ok_or_else(|| invalid("unsupported temple cell count"))?;
    let mut cells = Vec::with_capacity(rows.len());
    let (mut containers, mut variants, mut roof, mut moss, mut columns) = (0, 0, 0, 0, 0);
    for row in rows {
        let data = list(row)?;
        if !(5..=6).contains(&data.len()) {
            return Err(invalid("invalid temple cell"));
        }
        let local = pos(&data[1..4], kind)?;
        let states = resolve(&data[4])?;
        let other = data.get(5).map(resolve).transpose()?;
        let op = match (data[0].as_str(), other) {
            (Some("state"), None) => Op::State,
            (Some("solid"), None) if !jungle => Op::Solid,
            (Some("column"), None) if !jungle => {
                columns += 1;
                Op::Column
            }
            (Some("moss"), None) if jungle => {
                moss += 1;
                Op::Moss
            }
            (Some("variant"), Some(ids)) if !jungle => {
                variants += 1;
                Op::Variant(ids[0])
            }
            (Some("roof"), Some(ids)) if !jungle => {
                roof += 1;
                Op::Roof(ids[0])
            }
            (Some("dispenser"), None) if jungle && containers < 2 => {
                containers += 1;
                Op::Dispenser(containers - 1)
            }
            (Some("chest"), None) if containers < 4 && (!jungle || containers >= 2) => {
                let slot = if jungle {
                    containers
                } else {
                    (containers + 2) % 4
                };
                containers += 1;
                Op::Chest(slot)
            }
            _ => return Err(invalid("unknown temple operation")),
        };
        cells.push(Cell { local, states, op });
    }
    let mut sand = Vec::new();
    for p in list(&v["sand"])? {
        sand.push(pos(list(p)?, kind)?);
    }
    let expected = if jungle {
        (4, 0, 0, 1522, 0, 0)
    } else {
        (4, 2, 25, 0, 441, 83)
    };
    if (containers, variants, roof, moss, columns, sand.len()) != expected {
        return Err(invalid("unsupported dynamic temple geometry"));
    }
    Ok(Geometry { cells, sand })
}
