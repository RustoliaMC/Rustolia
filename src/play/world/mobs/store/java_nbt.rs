use super::*;

/// Holds the original fields and their live projection. Opaque data within
/// an inventory entry is carried forward only while that entry still exists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::play::world::mobs) struct JavaNbt {
    source: Option<Arc<Source>>,
    pub(in crate::play::world::mobs) rider: Option<(i32, [u8; 16])>,
}

#[derive(Debug, PartialEq, Eq)]
struct Source {
    original: Compound,
    projection: Compound,
    hanging: bool,
}

impl JavaNbt {
    pub(in crate::play::world::mobs) fn retain(
        original: &Compound,
        projection: Compound,
        hanging: bool,
    ) -> Self {
        Self {
            source: Some(Arc::new(Source {
                original: original.clone(),
                projection,
                hanging,
            })),
            rider: None,
        }
    }

    pub(in crate::play::world::mobs) fn apply(&self, fields: &mut Compound) {
        let Some(source) = &self.source else { return };
        if source.hanging {
            // The packet pose derives from the anchor. Java saves the
            // independent base record for a hanging entity.
            for key in ["Pos", "Motion", "Rotation", "OnGround"] {
                if let Some(value) = source.original.get(key) {
                    fields.insert(key, value.clone());
                }
            }
        }
        Mob::apply_saved_extras(&source.original, &source.projection, fields);
    }

    pub(in crate::play::world::mobs) fn original(&self) -> Option<&Compound> {
        self.source.as_ref().map(|s| &s.original)
    }

    /// Java and the private checkpoint sometimes encode the same value
    /// differently (e.g. a block-state compound and its shorthand string).
    /// Keep the source encoding until that part of the live record changes.
    pub(in crate::play::world::mobs) fn apply_resident(&self, fields: &mut Compound) {
        let Some(source) = &self.source else { return };
        if *fields == source.projection {
            *fields = source.original.clone();
            return;
        }
        for (key, projected) in source.projection.iter() {
            if fields.get_utf16(key.as_utf16()) == Some(projected) {
                match source.original.get_utf16(key.as_utf16()) {
                    Some(original) => {
                        fields.insert(key.clone(), original.clone());
                    }
                    None => {
                        fields.remove_utf16(key.as_utf16());
                    }
                }
            }
        }
        self.apply(fields);
    }
}

// Extract the live container before the base equipment decoder validates
// the pillager's patrol gear or the zombie's generated gold weapon.
pub(super) enum Carried {
    Inventory(Vec<Tag>),
    Fungus(crate::player_data::Item),
}

impl Carried {
    pub(super) fn present(fields: &Compound) -> bool {
        match fields.get("id") {
            Some(Tag::String(id)) if *id == "minecraft:pillager" => {
                matches!(fields.get("Inventory"), Some(Tag::List(items)) if !items.is_empty())
            }
            Some(Tag::String(id)) if *id == "minecraft:zombified_piglin" => {
                matches!(fields.get("equipment"), Some(Tag::Compound(slots))
                    if matches!(slots.get("mainhand"), Some(Tag::Compound(item))
                        if matches!(item.get("id"), Some(Tag::String(name)) if *name == "minecraft:warped_fungus_on_a_stick")))
            }
            _ => false,
        }
    }

    fn extract(fields: &mut Compound) -> io::Result<Self> {
        if matches!(fields.get("id"), Some(Tag::String(id)) if *id == "minecraft:pillager")
            && let Some(Tag::List(items)) = fields.remove("Inventory")
        {
            return Ok(Self::Inventory(items));
        }
        let Some(Tag::Compound(slots)) = fields.get_mut("equipment") else {
            return Err(invalid("missing jockey equipment"));
        };
        let Some(Tag::Compound(stack)) = slots.remove("mainhand") else {
            return Err(invalid("missing jockey weapon"));
        };
        let item = crate::player_data::Item::parse(&stack)?;
        if item.count != 1 {
            return Err(invalid("invalid jockey weapon"));
        }
        if slots.is_empty() {
            fields.remove("equipment");
        }
        Ok(Self::Fungus(item))
    }

    fn apply(self, mob: &mut Mob) -> io::Result<()> {
        match self {
            Self::Inventory(entries) => mob.restore_inventory(&entries)?,
            Self::Fungus(item) => mob.nether.get_or_insert_default().weapon = Some(item),
        }
        Ok(())
    }
}

impl Mob {
    pub(in crate::play::world::mobs) fn load_resident(
        id: i32,
        fields: &Compound,
    ) -> io::Result<Self> {
        if !Carried::present(fields) {
            return Self::load(id, fields);
        }
        let mut base = fields.clone();
        let carried = Carried::extract(&mut base)?;
        let mut mob = Self::load(id, &base)?;
        carried.apply(&mut mob)?;
        Ok(mob)
    }

    pub(in crate::play::world::mobs) fn save_resident(&self) -> Compound {
        let mut fields = self.save();
        self.save_inventory(&mut fields);
        fields
    }
}
