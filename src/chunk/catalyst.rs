//! SculkSpreader.ChargeCursor and the native block entity checkpoint.
use super::ChunkData;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::sculk::Cursor;
use std::io;
use std::sync::Arc;

pub(crate) const ID: &str = "minecraft:sculk_catalyst";
pub(crate) const LIMIT: usize = 32;
const DIRECTIONS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
// The mob checkpoint can finish before the owner can dispatch SculkBloomEvent.
// Persist the proposals separately. Vanilla cursors never repeat that event.
const PENDING: &str = "rustolia:pending_blooms";
const MAX_PENDING: usize = 256;
type Pos = [i32; 3];

#[derive(Default, Clone, Eq, PartialEq)]
pub(crate) struct Catalyst {
    pub cursors: Vec<Cursor>,
    pub pending: Vec<Cursor>,
}

impl Catalyst {
    pub(crate) fn enqueue(&mut self, pos: Pos, mut reward: i32) {
        // Even a death without XP causes a bloom and sound.
        while self.pending.len() < MAX_PENDING {
            let charge = reward.clamp(0, 1000);
            self.pending.push(Cursor::new(pos, charge));
            if reward <= charge {
                break;
            }
            reward -= charge;
        }
    }

    fn list(tag: Option<&Tag>, limit: usize) -> io::Result<Vec<Cursor>> {
        match tag {
            None => Ok(Vec::new()),
            Some(Tag::List(entries)) if entries.len() <= limit => entries
                .iter()
                .map(|row| match row {
                    Tag::Compound(fields) => Cursor::load(fields),
                    _ => Err(invalid("invalid sculk cursor")),
                })
                .collect(),
            _ => Err(invalid("invalid sculk cursor list")),
        }
    }
}

impl Cursor {
    pub(crate) fn load(fields: &Compound) -> io::Result<Self> {
        let Some(Tag::IntArray(pos)) = fields.get("pos") else {
            return Err(invalid("missing sculk cursor position"));
        };
        let &[x, y, z] = pos.as_slice() else {
            return Err(invalid("invalid sculk cursor position"));
        };
        let counter = |key, default, max| match fields.get(key) {
            Some(&Tag::Int(n)) if (0..=max).contains(&n) => Ok(n),
            None => Ok(default),
            _ => Err(invalid("invalid sculk cursor counter")),
        };
        let facings = match fields.get("facings") {
            None => None,
            Some(Tag::List(tags)) => {
                let mut faces = 0;
                for tag in tags {
                    let Tag::String(name) = tag else {
                        return Err(invalid("invalid sculk cursor face"));
                    };
                    let i = DIRECTIONS
                        .iter()
                        .position(|s| *name == *s)
                        .ok_or_else(|| invalid("unknown sculk cursor face"))?;
                    if faces & (1 << i) != 0 {
                        return Err(invalid("duplicate sculk cursor face"));
                    }
                    faces |= 1 << i;
                }
                Some(faces)
            }
            _ => return Err(invalid("invalid sculk cursor faces")),
        };
        if fields.iter().any(|(key, _)| {
            !matches!(
                key.to_string_lossy().as_str(),
                "pos" | "facings" | "charge" | "decay_delay" | "update_delay"
            )
        }) {
            return Err(invalid("unsupported sculk cursor fields"));
        }
        Ok(Self {
            pos: [x, y, z],
            charge: counter("charge", 0, 1000)?,
            decay_delay: counter("decay_delay", 1, 1)?,
            update_delay: counter("update_delay", 0, i32::MAX)?,
            facings,
        })
    }

    pub(crate) fn save(self) -> Compound {
        let mut fields = Compound::new();
        fields.insert("pos", Tag::IntArray(self.pos.into()));
        for (key, n, default) in [
            ("charge", self.charge, 0),
            ("decay_delay", self.decay_delay, 1),
            ("update_delay", self.update_delay, 0),
        ] {
            if n != default {
                fields.insert(key, Tag::Int(n));
            }
        }
        if let Some(faces) = self.facings {
            let dirs = DIRECTIONS
                .into_iter()
                .enumerate()
                .filter(|(i, _)| faces & (1 << i) != 0)
                .map(|(_, s)| Tag::String(s.into()))
                .collect();
            fields.insert("facings", Tag::List(dirs));
        }
        fields
    }
}

impl ChunkData {
    pub(crate) fn catalyst_positions(&self) -> impl Iterator<Item = Pos> + '_ {
        self.block_entities()
            .unwrap_or_default()
            .iter()
            .filter_map(|tag| {
                let Tag::Compound(fields) = tag else {
                    return None;
                };
                if !matches!(fields.get("id"),Some(Tag::String(name)) if *name==ID) {
                    return None;
                }
                let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                else {
                    return None;
                };
                Some([x, y, z])
            })
    }

    pub(crate) fn catalyst(&self, pos: Pos) -> io::Result<Catalyst> {
        let (_, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing sculk catalyst"))?;
        Ok(Catalyst {
            cursors: Catalyst::list(fields.get("cursors"), LIMIT)?,
            pending: Catalyst::list(fields.get(PENDING), MAX_PENDING)?,
        })
    }

    pub(crate) fn add_catalyst(&mut self, pos: Pos) -> io::Result<bool> {
        if !self.add_empty_entity(pos, ID)? {
            return Ok(false);
        }
        self.save_catalyst(pos, &Catalyst::default())?;
        Ok(true)
    }

    pub(crate) fn save_catalyst(&mut self, pos: Pos, value: &Catalyst) -> io::Result<()> {
        let (index, _) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing sculk catalyst"))?;
        let Some(Tag::List(rows)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut rows[index] else {
            unreachable!()
        };
        for (key, cursors) in [("cursors", &value.cursors), (PENDING, &value.pending)] {
            if key == PENDING && cursors.is_empty() {
                fields.remove(key);
            } else {
                fields.insert(
                    key,
                    Tag::List(
                        cursors
                            .iter()
                            .map(|cursor| Tag::Compound(cursor.save()))
                            .collect(),
                    ),
                );
            }
        }
        Ok(())
    }

    pub(crate) fn remove_catalyst(&mut self, pos: Pos) -> io::Result<()> {
        let Some((index, fields)) = self.find_block_entity(pos, ID)? else {
            return Ok(());
        };
        if fields
            .iter()
            .any(|(key, tag)| match key.to_string_lossy().as_str() {
                "x" | "y" | "z" | "id" | "keepPacked" | "cursors" | PENDING => false,
                "components" => !matches!(tag,Tag::Compound(entries) if entries.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("removing catalyst would lose custom data"));
        }
        self.catalyst(pos)?;
        let Some(Tag::List(rows)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        rows.remove(index);
        Ok(())
    }
}
