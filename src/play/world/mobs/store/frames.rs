//! Ship markers are immutable. Save a live frame or its cleared position
//! in the resident checkpoint so reloading a city cannot award wings twice.
use super::super::frames::{Frame, Frames};
use super::*;
use crate::auxiliary::EntityRecord;
use crate::level::BuiltinDimension;
use crate::player_data::Item;
use crate::registry::RegistrySnapshot;

const KIND: &str = "minecraft:item_frame";
const GLOW: &str = "minecraft:glow_item_frame";

fn record(frame: &Frame, legacy: bool) -> io::Result<Compound> {
    let mut tag = EntityRecord::create(frame.kind(), frame.uuid, frame.pose())?;
    if !legacy {
        tag.insert("block_pos", Tag::IntArray(frame.pos.to_vec()));
        tag.insert("ItemDropChance", Tag::Float(frame.drop_chance().to_bits()));
        tag.insert("Invisible", Tag::Byte(frame.invisible().into()));
        tag.insert("Fixed", Tag::Byte(frame.fixed().into()));
    }
    tag.insert("Facing", Tag::Byte(frame.face as i8));
    tag.insert("ItemRotation", Tag::Byte(frame.rotation as i8));
    if let Some(name) = &frame.name {
        tag.insert("CustomName", Tag::String(name.as_str().into()));
    }
    if let Some(item) = &frame.item {
        tag.insert("Item", item.compound(None));
    }
    Ok(tag)
}

pub(super) fn write(root: &mut Compound, frames: Frames) -> io::Result<()> {
    if frames.is_empty() {
        return Ok(());
    }
    let mut entries = Vec::with_capacity(frames.len());
    for ((pos, face), frame) in frames {
        let mut entry = Compound::new();
        entry.insert("block", Tag::IntArray(pos.to_vec()));
        entry.insert("face", Tag::Byte(face as i8));
        if frame.as_ref().is_none_or(|f| f.ship) {
            entry.insert("generated", Tag::Byte(1));
        }
        if let Some(frame) = frame {
            entry.insert("entity", Tag::Compound(record(&frame, false)?));
        }
        entries.push(Tag::Compound(entry));
    }
    root.insert("ItemFrames", Tag::List(entries));
    Ok(())
}

pub(super) fn read(
    saved: Option<&Tag>,
    uuids: &mut HashSet<[u8; 16]>,
    allocate: &mut impl FnMut() -> io::Result<i32>,
) -> io::Result<Frames> {
    let mut out = Frames::new();
    let Some(saved) = saved else {
        return Ok(out);
    };
    let malformed = || invalid("invalid ship frame checkpoint");
    let Tag::List(entries) = saved else {
        return Err(malformed());
    };
    for entry in entries {
        let Tag::Compound(tag) = entry else {
            return Err(malformed());
        };
        let Some(Tag::IntArray(arr)) = tag.get("block") else {
            return Err(malformed());
        };
        let pos @ [x, y, z] = <[i32; 3]>::try_from(arr.as_slice()).map_err(|_| malformed())?;
        let Some(&Tag::Byte(face @ 0..=5)) = tag.get("face") else {
            return Err(malformed());
        };
        let face = face as u8;
        let ship = matches!(tag.get("generated"), Some(Tag::Byte(1)));
        if x.unsigned_abs() > 30_000_000
            || z.unsigned_abs() > 30_000_000
            || !(-64..320).contains(&y)
            || tag.len() != 2 + usize::from(ship) + usize::from(tag.get("entity").is_some())
            || out.contains_key(&(pos, face))
        {
            return Err(malformed());
        }
        let Some(entity) = tag.get("entity") else {
            if !ship {
                return Err(malformed());
            }
            out.insert((pos, face), None);
            continue;
        };
        let Tag::Compound(entity) = entity else {
            return Err(malformed());
        };
        let frame = Frame::from_record(allocate()?, entity, pos, face, ship)?;
        if !uuids.insert(frame.uuid) {
            return Err(malformed());
        }
        // Pre-attachment checkpoints store the anchor only on the wrapper.
        // Require all new fields together.
        let legacy = entity.get("block_pos").is_none();
        if frame.stack().is_err() || &record(&frame, legacy)? != entity {
            return Err(malformed());
        }
        out.insert((pos, face), Some(frame));
    }
    Ok(out)
}

impl Frame {
    fn setting(&self, key: &str) -> Option<&Tag> {
        self.java_nbt.original()?.get(key)
    }

    pub(in crate::play) fn invisible(&self) -> bool {
        self.setting("Invisible") == Some(&Tag::Byte(1))
    }

    pub(in crate::play::world::mobs) fn fixed(&self) -> bool {
        self.setting("Fixed") == Some(&Tag::Byte(1))
    }

    pub(in crate::play::world::mobs) fn drop_chance(&self) -> f32 {
        self.setting("ItemDropChance")
            .and_then(|tag| super::super::summon::number(tag).ok())
            .unwrap_or(1.) as f32
    }

    fn from_record(
        id: i32,
        entity: &Compound,
        pos: [i32; 3],
        face: u8,
        ship: bool,
    ) -> io::Result<Self> {
        let malformed = || invalid("invalid item frame record");
        let info = EntityRecord::read(entity)?;
        let Some(&Tag::Byte(rotation @ 0..=7)) = entity.get("ItemRotation") else {
            return Err(malformed());
        };
        let item = match entity.get("Item") {
            None => None,
            Some(Tag::Compound(data)) => Some(Item::parse(data)?),
            _ => return Err(malformed()),
        };
        if (info.id != KIND && info.id != GLOW) || item.as_ref().is_some_and(|i| i.count != 1) {
            return Err(malformed());
        }
        let mut flags = Compound::new();
        for key in ["Invisible", "Fixed"] {
            if let Some(value) = entity.get(key) {
                if !matches!(value, Tag::Byte(0 | 1)) {
                    return Err(malformed());
                }
                flags.insert(key, value.clone());
            }
        }
        if let Some(value) = entity.get("ItemDropChance") {
            let chance = super::super::summon::number(value)?;
            if !(0.0..=1.0).contains(&chance) {
                return Err(malformed());
            }
            flags.insert("ItemDropChance", Tag::Float((chance as f32).to_bits()));
        }
        let frame = Frame {
            id,
            uuid: info.uuid,
            pos,
            face,
            ship,
            glow: info.id == GLOW,
            name: match entity.get("CustomName") {
                Some(Tag::String(name)) => Some(name.to_string_lossy()),
                None => None,
                _ => return Err(malformed()),
            },
            rotation: rotation as u8,
            checks: None,
            java_nbt: JavaNbt::retain(&flags, flags.clone(), false),
            item,
        };
        Ok(frame)
    }

    pub(in crate::play::world::mobs) fn load_java(
        id: i32,
        fields: &Compound,
        registry: &RegistrySnapshot,
        dimension: BuiltinDimension,
    ) -> io::Result<Self> {
        let malformed = || invalid("invalid Java item frame attachment");
        let (Some(Tag::IntArray(anchor)), Some(&Tag::Byte(face @ 0..=5))) =
            (fields.get("block_pos"), fields.get("Facing"))
        else {
            return Err(malformed());
        };
        let pos: [i32; 3] = anchor.as_slice().try_into().map_err(|_| malformed())?;
        if pos[0].unsigned_abs() > 30_000_000
            || pos[2].unsigned_abs() > 30_000_000
            || !dimension.build_range().contains(&pos[1])
        {
            return Err(malformed());
        }
        let mut input = fields.clone();
        if input.get("ItemRotation").is_none() {
            input.insert("ItemRotation", Tag::Byte(0));
        }
        let mut frame = Self::from_record(id, &input, pos, face as u8, false)?;
        crate::menu::metadata(registry, &frame.stack()?)?;
        if let Some(item) = &frame.item {
            crate::menu::metadata(registry, item)?;
        }
        frame.java_nbt = JavaNbt::retain(fields, frame.saved_frame()?, true);
        Ok(frame)
    }

    pub(in crate::play::world::mobs) fn saved_frame(&self) -> io::Result<Compound> {
        let mut fields = record(self, false)?;
        self.java_nbt.apply(&mut fields);
        Ok(fields)
    }
}
