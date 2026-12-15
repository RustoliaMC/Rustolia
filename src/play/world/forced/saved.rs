//! TicketStorage.TYPE and Ticket.CODEC. Keep unrelated persistent ticket
//! records (such as portal tickets) and any extra SavedData fields intact.
use super::*;
use crate::chunk::DATA_VERSION;
use crate::level::saved::{SavedLevel, data};
use crate::nbt::{Compound, Tag};

const FILE: &str = "chunk_tickets.dat";

pub(super) struct Disk {
    level: SavedLevel,
    previous: Option<Compound>,
    revision: u64,
}

fn forced(row: &Tag) -> io::Result<Option<ChunkPos>> {
    let Tag::Compound(entry) = row else {
        return Err(invalid("invalid chunk ticket record"));
    };
    let Some(Tag::String(kind)) = entry.get("type") else {
        return Err(invalid("invalid chunk ticket type"));
    };
    if *kind != "minecraft:forced" && *kind != "forced" {
        return Ok(None);
    }
    let Some(Tag::IntArray(coords)) = entry.get("chunk_pos") else {
        return Err(invalid("missing forced chunk position"));
    };
    let &[x, z] = coords.as_slice() else {
        return Err(invalid("invalid forced chunk position"));
    };
    if entry.get("level") != Some(&Tag::Int(i32::from(ENTITY_TICKING_LEVEL)))
        || !matches!(entry.get("ticks_left"), None | Some(Tag::Long(0)))
        || ![x, z]
            .into_iter()
            .all(|n| (-1_875_000..1_875_000).contains(&n))
    {
        return Err(invalid("unsupported forced chunk ticket"));
    }
    Ok(Some(ChunkPos::new(x, z)))
}

fn record(pos: ChunkPos) -> Tag {
    let mut entry = Compound::new();
    entry.insert("chunk_pos", Tag::IntArray(vec![pos.x, pos.z]));
    entry.insert("type", Tag::String("minecraft:forced".into()));
    entry.insert("level", Tag::Int(i32::from(ENTITY_TICKING_LEVEL)));
    Tag::Compound(entry)
}

impl Disk {
    pub(super) fn open(save: &Save) -> io::Result<(Self, BTreeSet<ChunkPos>)> {
        let level = SavedLevel::open(save.root(), save.dimension())?;
        let previous = level.read(FILE)?;
        let mut positions = BTreeSet::new();
        if let Some(root) = previous.as_ref()
            && let Some(tickets) = data(root)?.get("tickets")
        {
            let Tag::List(rows) = tickets else {
                return Err(invalid("invalid saved chunk ticket list"));
            };
            for row in rows {
                if let Some(pos) = forced(row)? {
                    positions.insert(pos);
                }
            }
        }
        Ok((
            Self {
                level,
                previous,
                revision: 0,
            },
            positions,
        ))
    }

    pub(super) fn save(&mut self, state: &Mutex<Desired>) -> io::Result<()> {
        let (revision, mut positions) = {
            let state = state.lock().unwrap();
            if state.revision == self.revision {
                return Ok(());
            }
            (state.revision, state.positions.clone())
        };
        let mut root = self.previous.clone().unwrap_or_else(|| {
            let mut root = Compound::new();
            root.insert("DataVersion", Tag::Int(DATA_VERSION));
            root.insert("data", Tag::Compound(Compound::new()));
            root
        });
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            return Err(invalid("invalid ticket storage"));
        };
        let mut records = Vec::new();
        if let Some(Tag::List(rows)) = fields.remove("tickets") {
            for row in rows {
                if forced(&row)?.is_none_or(|pos| positions.remove(&pos)) {
                    records.push(row);
                }
            }
        }
        records.extend(positions.into_iter().map(record));
        if !records.is_empty() {
            fields.insert("tickets", Tag::List(records));
        }
        let current = self.level.read(FILE)?;
        if current != self.previous && current.as_ref() != Some(&root) {
            return Err(invalid("chunk tickets changed on disk during play"));
        }
        self.level.write(FILE, &root)?;
        self.previous = Some(root);
        self.revision = revision;
        Ok(())
    }
}
