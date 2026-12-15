//! PlayerAdvancements. Changes are committed on the player's connection loop
//! before executing completion rewards or publishing messages to other peers.
use super::*;
use crate::advancements::{Advancements, Definition, Target};
use crate::nbt::Tag;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

mod events;
mod location;
mod storage;
mod wire;
pub(super) use wire::SEEN;

pub(super) struct Progress {
    tree: Arc<Advancements>,
    obtained: HashMap<usize, Vec<Option<i64>>>,
    completed: HashSet<usize>,
    visible: HashSet<usize>,
    pending: HashSet<usize>,
    layout_changed: bool,
    first: bool,
    selected: Option<usize>,
    entered_nether: Option<[f64; 3]>,
    structure: Option<location::Start>,
    original: Value,
    source: Cell<Option<[u8; 32]>>,
    writable: bool,
    dirty: Cell<bool>,
}

impl Progress {
    pub(super) fn done(&self, id: &str) -> bool {
        self.tree
            .index
            .get(id)
            .is_some_and(|i| self.completed.contains(i))
    }
    fn granted(&self, (i, at): Target) -> bool {
        self.obtained
            .get(&i)
            .is_some_and(|times| times[at].is_some())
    }

    // Keep empty progress in memory for revocations until the next save.
    fn record(&mut self, (i, at): Target, grant: bool) -> bool {
        let node = &self.tree.nodes[i];
        let progress = self
            .obtained
            .entry(i)
            .or_insert_with(|| vec![None; node.criteria.len()]);
        progress[at] = grant.then(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64
        });
        self.dirty.set(true);
        self.pending.insert(i);
        let now_done = node.complete(progress);
        let changed = if now_done {
            self.completed.insert(i)
        } else {
            self.completed.remove(&i)
        };
        self.layout_changed |= changed;
        changed && now_done
    }
}

impl Player {
    pub(super) fn change_advancement(
        &mut self,
        session: &mut Session<'_>,
        id: &str,
        criterion: Option<&str>,
        grant: bool,
    ) -> io::Result<bool> {
        let Some(progress) = &self.advancements else {
            return Ok(false);
        };
        let Some(&i) = progress.tree.index.get(id) else {
            return Ok(false);
        };
        let node = &progress.tree.nodes[i];
        if let Some(key) = criterion {
            let Some(at) = node.criteria.iter().position(|name| name == key) else {
                return Ok(false);
            };
            return self.change_criterion(session, (i, at), grant);
        }
        if grant && progress.completed.contains(&i) {
            return Ok(false);
        }
        let mut changed = false;
        for at in 0..node.criteria.len() {
            changed |= self.change_criterion(session, (i, at), grant)?;
        }
        Ok(changed)
    }

    fn change_criterion(
        &mut self,
        session: &mut Session<'_>,
        target: Target,
        grant: bool,
    ) -> io::Result<bool> {
        let Some(progress) = &self.advancements else {
            return Ok(false);
        };
        if progress.granted(target) == grant {
            return Ok(false);
        }
        let tree = progress.tree.clone();
        let node = &tree.nodes[target.0];
        if !tree.index.contains_key(&node.id) {
            return Ok(false);
        }
        if grant && !self.advancement_criterion(session, &node.id, &node.criteria[target.1])? {
            return Ok(false);
        }
        if self.advancements.as_mut().unwrap().record(target, grant) {
            self.complete_advancement(session, node)?;
        }
        Ok(true)
    }

    fn complete_advancement(
        &mut self,
        session: &mut Session<'_>,
        node: &Definition,
    ) -> io::Result<()> {
        let announce = self.advancement_done(session, &node.id, node.announcement.is_some())?;
        // A reward may grant a recipe, triggering a second completion.
        let customized = self.take_advancement_message();
        if node.experience != 0 {
            if let Some(level) = self.experience.award(node.experience) {
                self.level_up_sound(session, level)?;
            }
            session
                .conn
                .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        }
        if !node.recipes.is_empty() {
            self.award_recipes(session, node.recipes.iter().map(String::as_str))?;
        }
        if announce && node.hidden.is_some() && session.level_time.rules().show_advancement_messages
        {
            let mut body = if let Some(bytes) = customized {
                bytes
            } else if let Some(kind) = &node.announcement {
                let name = &session.slot.name;
                let (player, _) =
                    command::team::player_label(name, session.time.teams().by_member(name));
                let text = command::team::translation(
                    &format!("chat.type.advancement.{kind}"),
                    vec![player, node.name.clone()],
                );
                crate::nbt::write_network(&Tag::Compound(text)).map_err(io::Error::other)?
            } else {
                return Ok(());
            };
            body.push(0);
            session.slot.announce_advancement(body);
        }
        Ok(())
    }

    fn trigger_advancements(
        &mut self,
        session: &mut Session<'_>,
        targets: impl IntoIterator<Item = Target>,
    ) -> io::Result<()> {
        for target in targets {
            if self
                .advancements
                .as_ref()
                .is_some_and(|progress| !progress.completed.contains(&target.0))
            {
                self.change_criterion(session, target, true)?;
            }
        }
        Ok(())
    }

    pub(super) fn advance_recipe(
        &mut self,
        session: &mut Session<'_>,
        key: &str,
    ) -> io::Result<()> {
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        if session.triggers_disabled() {
            return Ok(());
        }
        let tree = progress.tree.clone();
        if let Some(targets) = tree.recipes.get(key) {
            self.trigger_advancements(session, targets.iter().copied())?;
        }
        Ok(())
    }

    pub(super) fn advance_inventory(
        &mut self,
        session: &mut Session<'_>,
        index: usize,
        occupied: usize,
    ) -> io::Result<()> {
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        let tree = progress.tree.clone();
        if let Some(item) = &self.inventory[index]
            && let Some(targets) = tree.items.get(&item.id)
        {
            self.trigger_advancements(
                session,
                targets
                    .iter()
                    .filter_map(|&(target, min)| (occupied >= min).then_some(target)),
            )?;
        }
        for (target, min, groups) in &tree.inventory {
            if occupied >= *min
                && groups.iter().all(|set| {
                    self.inventory
                        .iter()
                        .flatten()
                        .any(|item| set.contains(&item.id))
                })
            {
                self.trigger_advancements(session, [*target])?;
            }
        }
        Ok(())
    }

    pub(super) fn advance_tick(
        &mut self,
        session: &mut Session<'_>,
        tick: bool,
        water: bool,
    ) -> io::Result<()> {
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        let tree = progress.tree.clone();
        if tick {
            self.trigger_advancements(session, tree.tick.iter().copied())?;
        }
        if water {
            self.trigger_advancements(session, tree.water.iter().copied())?;
        }
        Ok(())
    }
}
