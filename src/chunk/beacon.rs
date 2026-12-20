//! BeaconBlockEntity stores the selected powers even when its beam is obscured.
use super::ChunkData;
use crate::effects::Kind;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub(crate) const BEACON: &str = "minecraft:beacon";
type Pos = [i32; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beacon {
    pub levels: i32,
    pub primary: Option<Kind>,
    pub secondary: Option<Kind>,
    pub range: f64,
}

impl Beacon {
    fn read(fields: &Compound) -> io::Result<Self> {
        let power = |key: &str| match fields.get(key) {
            None => Ok(None),
            Some(Tag::String(id)) => Kind::lookup(&id.to_string_lossy())
                .map(Some)
                .ok_or_else(|| invalid("unknown beacon effect")),
            _ => Err(invalid("invalid beacon effect")),
        };
        let levels = match fields.get("Levels") {
            None => 0,
            Some(&Tag::Int(n @ 0..=4)) => n,
            _ => return Err(invalid("invalid beacon level")),
        };
        let range = match fields.get("Paper.Range") {
            None => -1.,
            Some(&Tag::Double(bits)) if f64::from_bits(bits).is_finite() => f64::from_bits(bits),
            _ => return Err(invalid("invalid beacon range")),
        };
        Ok(Self {
            levels,
            range,
            primary: power("primary_effect")?,
            secondary: power("secondary_effect")?,
        })
    }

    fn write(self, fields: &mut Compound) {
        fields.insert("Levels", Tag::Int(self.levels));
        fields.insert("Paper.Range", Tag::Double(self.range.to_bits()));
        for (key, effect) in [
            ("primary_effect", self.primary),
            ("secondary_effect", self.secondary),
        ] {
            if let Some(kind) = effect {
                fields.insert(key, Tag::String(kind.name().into()));
            } else {
                fields.remove(key);
            }
        }
    }

    pub(crate) fn accepts(self, primary: Option<Kind>, secondary: Option<Kind>) -> bool {
        let tier = match primary {
            None => 0,
            Some(Kind::Speed | Kind::Haste) => 1,
            Some(Kind::Resistance | Kind::JumpBoost) => 2,
            Some(Kind::Strength) => 3,
            _ => return false,
        };
        tier <= self.levels
            && (secondary.is_none()
                || self.levels == 4
                    && (secondary == primary || secondary == Some(Kind::Regeneration)))
    }
}

impl ChunkData {
    pub fn beacon(&self, pos: Pos) -> io::Result<Beacon> {
        let (_, fields) = self
            .find_block_entity(pos, BEACON)?
            .ok_or_else(|| invalid("missing beacon"))?;
        Beacon::read(fields)
    }

    pub(crate) fn beacon_menu(&self, pos: Pos) -> io::Result<Beacon> {
        let (_, fields) = self
            .find_block_entity(pos, BEACON)?
            .ok_or_else(|| invalid("missing beacon"))?;
        if fields.get("lock").is_some()
            || fields.get("Lock").is_some()
            || super::filled::label(fields).is_err()
            || fields
                .get("components")
                .is_some_and(|v| !matches!(v, Tag::Compound(c) if c.is_empty()))
        {
            return Err(invalid("unsupported custom beacon"));
        }
        Beacon::read(fields)
    }

    pub(crate) fn beacon_update(&self, pos: Pos) -> io::Result<Tag> {
        let mut fields = Compound::new();
        self.beacon(pos)?.write(&mut fields);
        Ok(Tag::Compound(fields))
    }

    pub(crate) fn set_beacon(&mut self, pos: Pos, beacon: Beacon) -> io::Result<()> {
        let (index, fields) = self
            .find_block_entity(pos, BEACON)?
            .ok_or_else(|| invalid("missing beacon"))?;
        Beacon::read(fields)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        beacon.write(fields);
        Ok(())
    }

    pub(crate) fn place_beacon(&mut self, pos: Pos) -> io::Result<()> {
        if !self.add_empty_entity(pos, BEACON)? {
            return Err(invalid("occupied beacon position"));
        }
        self.set_beacon(
            pos,
            Beacon {
                levels: 0,
                primary: None,
                secondary: None,
                range: -1.,
            },
        )
    }

    pub(crate) fn remove_beacon(&mut self, pos: Pos) -> io::Result<()> {
        self.beacon_menu(pos)?;
        let (index, fields) = self.find_block_entity(pos, BEACON)?.unwrap();
        if fields.iter().any(|(key, _)| {
            !matches!(
                key.to_string_lossy().as_str(),
                "id" | "x"
                    | "y"
                    | "z"
                    | "keepPacked"
                    | "components"
                    | "Levels"
                    | "Paper.Range"
                    | "primary_effect"
                    | "secondary_effect"
            )
        }) {
            return Err(invalid("unsupported beacon data"));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(())
    }
}
