//! GiveCommand sends a one-item throw for each fully inserted stack.
//! It is visible to trackers for one tick, never to the spatial index,
//! pickups, hoppers, merges, or persistence.
use super::*;

// A paused region can keep receiving grants without running entity ticks.
// Budget only the cosmetic copies, independently of real overflow.
const MAX_PER_CHUNK: usize = 512;

pub(super) struct Visuals {
    window: Weak<Window>,
    pub(super) items: Arc<Vec<GroundItem>>,
}

impl Visuals {
    pub(super) fn live(&self) -> bool {
        self.window.strong_count() != 0
    }
}

impl State {
    pub(super) fn show(&mut self, center: ChunkPos, window: Weak<Window>, items: Vec<GroundItem>) {
        if items.is_empty() {
            return;
        }
        let batch = self.visuals.entry(center).or_insert_with(|| Visuals {
            window,
            items: Arc::default(),
        });
        Arc::make_mut(&mut batch.items).extend(items);
    }
}

pub(super) enum Request {
    Real(Vec<Item>),
    Give(Vec<(Item, bool)>),
}

impl Request {
    pub(super) fn prepare(
        self,
        ground: &Ground,
        chunks: &Chunks,
        source: Source,
        center: ChunkPos,
    ) -> io::Result<(Vec<GroundItem>, Vec<GroundItem>)> {
        let items = match self {
            Self::Real(items) => return Ok((ground.prepare(chunks, source, items)?, Vec::new())),
            Self::Give(items) => items,
        };
        let limit = {
            let mut state = ground.state.lock().unwrap();
            state.visuals.retain(|_, batch| batch.live());
            MAX_PER_CHUNK.saturating_sub(
                state
                    .visuals
                    .get(&center)
                    .map_or(0, |batch| batch.items.len()),
            )
        };
        let mut real = Vec::new();
        let mut visuals = Vec::new();
        // Keep entity IDs in command order but reserve room for every
        // actual overflow when the monotonic ID range is almost exhausted.
        let reserve = items.iter().filter(|(_, fake)| !fake).count() as i32;
        for (mut stack, fake) in items {
            if !fake {
                let drop = ground.spawn(source, stack)?;
                if !ground.can_store(chunks, drop.chunk()) {
                    return Err(invalid("drop outside loaded region"));
                }
                real.push(drop);
                continue;
            }
            if visuals.len() == limit || ground.next.load(Ordering::Relaxed) >= i32::MAX - reserve {
                continue;
            }
            stack.count = 1;
            if let Ok(mut drop) = ground.spawn(source, stack)
                && drop.chunk() == center
                && chunks.contains_key(&center)
            {
                drop.set_target(None);
                drop.set_pickup_delay(i16::MAX);
                drop.set_age(ground.settings.despawn_rate.wrapping_sub(1));
                visuals.push(drop);
            }
        }
        Ok((real, visuals))
    }
}

impl World {
    /// Each stack is either an already-inserted visual (true) or real
    /// overflow (false). Receipt approval covers the entire batch.
    pub(in crate::play) fn give_stacks_if(
        &self,
        view: &View,
        slot: Option<&roster::Slot>,
        source: Source,
        items: Vec<(Item, bool)>,
        before_commit: impl FnOnce() -> bool + Send + 'static,
    ) -> io::Result<bool> {
        if !matches!(source, Source::Give(_)) {
            return Err(invalid("expected a grant source"));
        }
        if items.is_empty() {
            return Ok(before_commit());
        }
        self.commit_drops(view, slot, source, Request::Give(items), before_commit)
    }
}
