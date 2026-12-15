//! Only region identities that have hosted foreign values need a migration
//! record. Rust data migrate in-place. JVM callbacks run after the scheduler
//! lock has been released and before the resulting values can be used.
use crate::region::{RegionId, Regionizer};
use std::collections::HashSet;

pub enum RegionMigration {
    Destroy(RegionId),
    Merge {
        from: RegionId,
        into: RegionId,
        offset: i64,
    },
    Split {
        from: RegionId,
        shift: u32,
        sections: Vec<(i64, RegionId)>,
    },
}

#[derive(Default)]
pub(super) struct Migrations {
    tracked: HashSet<RegionId>,
    pending: Vec<RegionMigration>,
}

impl Migrations {
    pub(super) fn track(&mut self, region: RegionId) {
        self.tracked.insert(region);
    }

    pub(super) fn merge(&mut self, from: RegionId, into: RegionId, offset: i64) {
        if self.tracked.remove(&from) {
            self.tracked.insert(into);
            self.pending
                .push(RegionMigration::Merge { from, into, offset });
        }
    }

    pub(super) fn split(&mut self, from: RegionId, into: &[RegionId], regions: &Regionizer) {
        if self.tracked.remove(&from) {
            self.tracked.extend(into.iter().copied());
            let sections = into
                .iter()
                .flat_map(|&id| regions.section_keys(id).map(move |key| (key, id)))
                .collect();
            self.pending.push(RegionMigration::Split {
                from,
                shift: regions.section_shift(),
                sections,
            });
        }
    }

    pub(super) fn destroy(&mut self, id: RegionId) {
        if self.tracked.remove(&id) {
            self.pending.push(RegionMigration::Destroy(id));
        }
    }

    pub(super) fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn take(&mut self) -> Vec<RegionMigration> {
        std::mem::take(&mut self.pending)
    }
}
