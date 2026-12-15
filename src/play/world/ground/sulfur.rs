//! Resolve launches against immutable owner snapshots. A plugin may read
//! the item while observing the event, before its velocity is changed.
use super::super::circuit::sulfur::Exposure;
use super::*;
use crate::play::PlateEntity;

impl Ground {
    pub(in crate::play::world) fn geyser(
        &self,
        live: &TickWorld,
        chunks: &Chunks,
        vent: &Exposure<'_>,
    ) {
        let Some(limit) = vent.limit else { return };
        let push = [0., f64::from(0.2f32), 0.];
        for cell in vent.cells(live, chunks, 0.25) {
            let (items, orbs) = {
                let state = self.state.lock().unwrap();
                (
                    state.items.get(&cell).cloned(),
                    state.orbs.get(&cell).cloned(),
                )
            };
            if let Some(items) = items {
                let mut launch = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    if item.item().is_some()
                        && item.motion()[1] < limit
                        && item.bounds().intersects_entity(&vent.bounds)
                    {
                        vent.launch(|| PlateEntity::Item(Box::new(item.clone())));
                        launch.push(i);
                    }
                }
                if !launch.is_empty() {
                    let mut state = self.state.lock().unwrap();
                    if let Some(list) = state
                        .items
                        .get_mut(&cell)
                        .filter(|list| Arc::ptr_eq(list, &items))
                    {
                        drop(items);
                        let list = Arc::make_mut(list);
                        for i in launch {
                            list[i].pull(push);
                        }
                    }
                }
            }
            if let Some(orbs) = orbs {
                let mut launch = Vec::new();
                for (i, orb) in orbs.iter().enumerate() {
                    if orb.count() > 0
                        && orb.motion()[1] < limit
                        && orb.bounds().intersects_entity(&vent.bounds)
                    {
                        vent.launch(|| PlateEntity::Orb(Box::new(orb.clone())));
                        launch.push(i);
                    }
                }
                if !launch.is_empty() {
                    let mut state = self.state.lock().unwrap();
                    if let Some(list) = state
                        .orbs
                        .get_mut(&cell)
                        .filter(|list| Arc::ptr_eq(list, &orbs))
                    {
                        drop(orbs);
                        let list = Arc::make_mut(list);
                        for i in launch {
                            list[i].explosion(0., push, false);
                        }
                    }
                }
            }
        }
    }
}
