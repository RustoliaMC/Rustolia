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
}
