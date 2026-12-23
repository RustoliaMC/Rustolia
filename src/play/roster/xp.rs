//! Owner callbacks can inspect their own writes immediately. Replay the
//! operations against the connection's current XP, not an old copy of it:
//! orb collection and other gameplay may have run in the meantime.
use super::{PlayerDetails, PlayerEntities, Slot};
use crate::experience::Experience;
use crate::menu::Inventory;
use crate::player_data::Item;
use crate::registry::RegistrySnapshot;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub enum ExperienceEdit {
    Progress(f32),
    Level(i32),
    Total(i32),
    Points(i32),
    Give(i32),
    Levels(i32),
    Cooldown(i32),
}

impl ExperienceEdit {
    fn apply(self, xp: &mut Experience, delay: &mut i32) -> bool {
        match self {
            Self::Progress(fraction) if (0.0..=1.0).contains(&fraction) => xp.progress = fraction,
            Self::Level(n) if n >= 0 => xp.level = n,
            Self::Total(n) if n >= 0 => xp.total = n,
            Self::Points(n) if n >= 0 => {
                // CraftPlayer.setExperienceLevelAndProgress does not change
                // the earned total or score.
                let points = f64::from(n);
                let level = match n {
                    ..=352 => (points + 9.).sqrt() - 3.,
                    353..=1507 => 8.1 + (0.4 * (points - 7839. / 40.)).sqrt(),
                    _ => 325. / 18. + (2. / 9. * (points - 54215. / 72.)).sqrt(),
                }
                .floor();
                let spent = match level as i32 {
                    ..=16 => level * level + 6. * level,
                    17..=31 => 2.5 * level * level - 40.5 * level + 360.,
                    _ => 4.5 * level * level - 162.5 * level + 2220.,
                };
                xp.level = level as i32;
                xp.progress = (points - spent) as f32 / xp.needed() as f32;
            }
            Self::Give(points) => {
                // Do not enter the level loop with a wrapped cost from an
                // extreme level set separately by a plugin.
                if xp.level > (i32::MAX - 112) / 9 + 28 {
                    return false;
                }
                xp.give(points);
            }
            Self::Levels(levels) => xp.give_levels(levels),
            Self::Cooldown(ticks) => *delay = ticks,
            _ => return false,
        }
        true
    }
}

pub(super) struct Mend {
    slot: usize,
    before: Item,
    after: Option<Item>,
}

impl Mend {
    fn apply(&self, inventory: &mut Inventory) -> bool {
        let slot = &mut inventory[self.slot];
        if slot.as_ref() != Some(&self.before) {
            return false;
        }
        *slot = self.after.clone();
        true
    }
}

pub(super) fn project(edits: &[ExperienceEdit], mends: &[Mend], view: &mut PlayerDetails) {
    for mend in mends {
        mend.apply(Arc::make_mut(&mut view.inventory));
    }
    for edit in edits {
        edit.apply(&mut view.experience, &mut view.xp_delay);
    }
}

impl PlayerEntities {
    /// CraftPlayer.applyMending selects one equipped stack, unlike normal
    /// orb pickup which repeats while experience and eligible items remain.
    pub fn mending_slot(&self, id: i32, roll: u32) -> Option<usize> {
        if !self.owns_entity(id) {
            return None;
        }
        let view = self.details(id)?;
        let candidates: Vec<_> = [view.selected, 40, 36, 37, 38, 39]
            .into_iter()
            .filter(|&index| {
                view.inventory[index].as_ref().is_some_and(|item| {
                    item.count == 1
                        && !item.unbreakable()
                        && item.damage() > 0
                        && item.enchantment("minecraft:mending") > 0
                })
            })
            .collect();
        candidates
            .get((roll as usize).checked_rem(candidates.len())?)
            .copied()
    }

    pub fn apply_mending(
        &self,
        id: i32,
        index: usize,
        expected: &Item,
        repair: i32,
        replacement: Option<Option<Item>>,
        registry: &RegistrySnapshot,
    ) -> bool {
        if !self.owns_entity(id)
            || expected.unbreakable()
            || expected.damage() == 0
            || expected.enchantment("minecraft:mending") == 0
        {
            return false;
        }
        let Some(meta) = expected.metadata(registry) else {
            return false;
        };
        if !meta.enabled || expected.count != 1 || expected.damage() > meta.max_damage {
            return false;
        }
        let mut updated = replacement.unwrap_or_else(|| Some(expected.clone()));
        if let Some(item) = &mut updated
            && crate::enchantments::repair_stack(item, repair, registry).is_err()
        {
            return false;
        }
        let Some(staged) = self.staged(id) else {
            return false;
        };
        let mut staged = staged.lock().unwrap();
        let Some(current) = staged.as_mut() else {
            return false;
        };
        if current.in_view(self).is_none() || current.mends.len() >= 128 {
            return false;
        }
        let Some(view) = current.details.as_deref_mut() else {
            return false;
        };
        if index != view.selected && !(36..=40).contains(&index) {
            return false;
        }
        let mend = Mend {
            slot: index,
            before: expected.clone(),
            after: updated,
        };
        if !mend.apply(Arc::make_mut(&mut view.inventory)) {
            return false;
        }
        current.mends.push(mend);
        true
    }

    pub fn edit_experience(&self, id: i32, edit: ExperienceEdit) -> bool {
        if !self.owns_entity(id) {
            return false;
        }
        let Some(staged) = self.staged(id) else {
            return false;
        };
        let mut staged = staged.lock().unwrap();
        let Some(current) = staged.as_mut() else {
            return false;
        };
        if current.in_view(self).is_none() || current.xp_edits.len() >= 4096 {
            return false;
        }
        let Some(view) = current.details.as_deref_mut() else {
            return false;
        };
        if !edit.apply(&mut view.experience, &mut view.xp_delay) {
            return false;
        }
        current.xp_edits.push(edit);
        true
    }
}

impl Slot {
    pub(in crate::play) fn receive_mending(&self, inventory: &mut Inventory) -> Vec<usize> {
        let mut staged = self.staged.lock().unwrap();
        let mut changed = Vec::new();
        if let Some(current) = staged.as_mut() {
            for mend in current.mends.drain(..) {
                if mend.apply(inventory) && !changed.contains(&mend.slot) {
                    changed.push(mend.slot);
                }
            }
        }
        changed
    }

    pub(in crate::play) fn receive_experience(&self, xp: &mut Experience, delay: &mut i32) -> bool {
        let mut staged = self.staged.lock().unwrap();
        let Some(current) = staged.as_mut() else {
            return false;
        };
        if current.xp_edits.is_empty() {
            return false;
        }
        let mut update = false;
        for edit in current.xp_edits.drain(..) {
            if edit.apply(xp, delay) && !matches!(edit, ExperienceEdit::Cooldown(_)) {
                update = true;
            }
        }
        if let Some(view) = current.details.as_deref_mut() {
            view.experience = *xp;
            view.xp_delay = *delay;
        }
        update
    }
}
