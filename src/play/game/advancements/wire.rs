use super::*;

const SELECT_TAB: u32 = 87;
const UPDATE_ADVANCEMENTS: u32 = 133;
pub(in crate::play::game) const SEEN: u32 = 51;

impl State {
    // AdvancementVisibilityEvaluator includes completed descendants' full ancestry
    // and looks up two generations from unfinished nodes unless HIDE intervenes.
    fn visibility(&self, tree: &Advancements) -> HashSet<usize> {
        let mut depth = vec![0_u8; tree.nodes.len()];
        let mut visible = HashSet::new();
        for (index, node) in tree.nodes.iter().enumerate() {
            if !node.attached {
                continue;
            }
            let done = self.completed.contains(&index);
            depth[index] = match node.hidden {
                None => 0,
                Some(_) if done => 3,
                Some(true) => 0,
                Some(false) => node
                    .parent_index
                    .map_or(0, |parent| depth[parent].saturating_sub(1)),
            };
            if done || depth[index] != 0 {
                visible.insert(index);
            }
        }
        for (index, node) in tree.nodes.iter().enumerate().rev() {
            if visible.contains(&index)
                && let Some(parent) = node.parent_index
            {
                visible.insert(parent);
            }
        }
        visible
    }

    fn packet(&mut self, tree: &Advancements, show: bool) -> Option<Vec<u8>> {
        if !self.layout_changed && self.pending.is_empty() {
            return None;
        }
        let mut added = Vec::new();
        let mut removed = Vec::new();
        if std::mem::take(&mut self.layout_changed) {
            let visible = self.visibility(tree);
            added.extend(visible.difference(&self.visible).copied());
            removed.extend(self.visible.difference(&visible).copied());
            self.pending.extend(added.iter().copied());
            self.visible = visible;
        }
        self.pending.retain(|index| self.visible.contains(index));
        let first = std::mem::take(&mut self.first);
        // A new connection has no client state to reset. A datapack reload
        // can still need a reset when the replacement tree is empty.
        let reset_client = std::mem::take(&mut self.reset_client);
        if !reset_client && self.pending.is_empty() && added.is_empty() && removed.is_empty() {
            return None;
        }
        let nodes = &tree.nodes;
        added.sort_unstable_by(|&a, &b| nodes[a].id.cmp(&nodes[b].id));
        let mut body = vec![u8::from(first)];
        put_varint(&mut body, added.len());
        for i in added {
            body.extend_from_slice(&nodes[i].wire);
        }
        put_varint(&mut body, removed.len());
        for i in removed {
            put_string(&mut body, &nodes[i].id);
        }
        put_varint(&mut body, self.pending.len());
        for i in self.pending.drain() {
            let node = &nodes[i];
            put_string(&mut body, &node.id);
            put_varint(&mut body, node.criteria.len());
            let times = self.obtained.get(&i);
            for (at, key) in node.criteria.iter().enumerate() {
                put_string(&mut body, key);
                if let Some(ms) = times.and_then(|times| times[at]) {
                    body.push(1);
                    body.extend_from_slice(&ms.to_be_bytes());
                } else {
                    body.push(0);
                }
            }
        }
        body.push(u8::from(show));
        Some(body)
    }
}

#[test]
fn empty_advancement_updates_only_reset_a_client_with_existing_state() {
    let tree = Advancements::single_test_definition();
    let mut state = State {
        first: true,
        layout_changed: true,
        ..State::default()
    };
    assert!(state.packet(&tree, true).is_none());
    assert!(!state.first);

    state.first = true;
    state.layout_changed = true;
    state.reset_client = true;
    assert_eq!(state.packet(&tree, true), Some(vec![1, 0, 0, 0, 1]));
    assert!(state.packet(&tree, true).is_none());
}

impl Player {
    pub(in crate::play::game) fn refresh_datapack_advancements(&mut self, session: &Session<'_>) {
        if let Some(progress) = &mut self.advancements
            && let Some(tree) = session.world.active_advancements()
            && progress.replace_tree(tree)
        {
            session.slot.attach_advancements(progress.live.clone());
        }
    }

    pub(in crate::play::game) fn flush_advancements(
        &mut self,
        session: &mut Session<'_>,
        show: bool,
    ) -> io::Result<()> {
        self.refresh_datapack_advancements(session);
        if let Some(progress) = &self.advancements {
            let tree = progress.tree.clone();
            let live = progress.live.clone();
            let rewards = std::mem::take(&mut live.state.lock().unwrap().rewards);
            for (index, decision) in rewards {
                self.complete_advancement(session, &tree.nodes[index], decision)?;
            }
            let packet = live.state.lock().unwrap().packet(&tree, show);
            if let Some(packet) = packet {
                session.conn.send(UPDATE_ADVANCEMENTS, &packet)?;
            }
        }
        Ok(())
    }

    pub(in crate::play::game) fn seen_advancements(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let id = match varint(&mut data, 5)? {
            0 => crate::protocol::read_string(&mut data, 32767)?,
            1 => return end(data),
            _ => return Err(invalid("invalid advancements screen action")),
        };
        end(data)?;
        let Some(progress) = &mut self.advancements else {
            return Ok(());
        };
        let Some(&index) = progress.tree.index.get(id) else {
            return Ok(());
        };
        let node = &progress.tree.nodes[index];
        let selected = (node.parent.is_none() && node.hidden.is_some()).then_some(index);
        if progress.selected != selected {
            progress.selected = selected;
            let mut body = vec![u8::from(selected.is_some())];
            if selected.is_some() {
                put_string(&mut body, id);
            }
            session.conn.send(SELECT_TAB, &body)?;
        }
        Ok(())
    }
}
