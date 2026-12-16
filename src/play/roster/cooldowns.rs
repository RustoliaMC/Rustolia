//! The connection owns real cooldowns. Owner callbacks also see accepted edits
//! waiting in the mailbox, in the order in which the player API submitted them.
use super::*;

use crate::play::PluginBlockError::{self, Unavailable};

#[derive(Default)]
pub(super) struct View {
    current: BTreeMap<String, i32>,
    pending: VecDeque<(String, i32)>,
}

impl View {
    fn remaining(&self, group: &str) -> i32 {
        self.pending
            .iter()
            .rev()
            .find_map(|(key, ticks)| (key == group).then_some(*ticks))
            .or_else(|| self.current.get(group).copied())
            .unwrap_or(0)
    }
}

impl PlayerEntities {
    pub fn plugin_item_cooldown(&self, id: i32, group: &str) -> Result<i32, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let staged = self.staged(id).ok_or(Unavailable)?;
        let staged = staged.lock().unwrap();
        let current = staged
            .as_ref()
            .and_then(|s| s.in_view(self))
            .ok_or(Unavailable)?;
        Ok(current.item_cooldowns.remaining(group))
    }

    /// None resends the previous duration after a cancelled event.
    pub fn plugin_set_item_cooldown(
        &self,
        id: i32,
        group: String,
        ticks: Option<i32>,
    ) -> Result<(), PluginBlockError> {
        self.check_plugin_owner(id)?;
        if ticks.is_some_and(|ticks| ticks < 0) {
            return Err(Unavailable);
        }
        let staged = self.staged(id).ok_or(Unavailable)?;
        let mut staged = staged.lock().unwrap();
        let current = staged.as_mut().ok_or(Unavailable)?;
        current.in_view(self).ok_or(Unavailable)?;
        let request = mailbox::Request::PluginCooldown {
            group: group.clone(),
            ticks,
        };
        if self.plugin_command(id, request) != Some(true) {
            return Err(Unavailable);
        }
        if let Some(ticks) = ticks {
            current.item_cooldowns.pending.push_back((group, ticks));
        }
        Ok(())
    }
}

impl Slot {
    pub(in crate::play) fn publish_item_cooldowns(
        &self,
        cooldowns: &BTreeMap<String, i32>,
        completed_edit: bool,
    ) {
        if let Some(current) = self.staged.lock().unwrap().as_mut() {
            let view = &mut current.item_cooldowns;
            if completed_edit {
                view.pending.pop_front();
            }
            view.current.clone_from(cooldowns);
        }
    }
}

#[test]
fn projected_item_cooldowns_follow_pending_edit_order() {
    let mut view = View::default();
    view.current.insert("minecraft:shield".into(), 9);
    view.pending.push_back(("minecraft:shield".into(), 0));
    view.pending.push_back(("probe:group".into(), 23));
    view.pending.push_back(("minecraft:shield".into(), 5));
    assert_eq!(view.remaining("minecraft:shield"), 5);
    assert_eq!(view.remaining("probe:group"), 23);
    assert_eq!(view.remaining("minecraft:apple"), 0);
    view.pending.pop_back();
    assert_eq!(view.remaining("minecraft:shield"), 0);
}
