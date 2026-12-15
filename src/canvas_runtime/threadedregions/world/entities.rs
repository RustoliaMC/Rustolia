use std::fmt;

/// Carries the entity and the pending movement for a region transfer.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityMoveOutOfRegionException<E, V = [f64; 3]> {
    pub entity: E,
    pub movement: V,
}

impl<E, V> fmt::Display for EntityMoveOutOfRegionException<E, V> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("entity movement leaves its owning region")
    }
}

impl<E: fmt::Debug, V: fmt::Debug> std::error::Error for EntityMoveOutOfRegionException<E, V> {}
