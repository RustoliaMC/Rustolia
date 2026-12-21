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
