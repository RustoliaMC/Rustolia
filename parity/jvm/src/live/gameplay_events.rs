//! Chunk lifecycle notifications must never wait for a JVM listener.
use super::event_mask::{self, BIT_PLAYER_STATISTIC};
use crate::commands::{self, Dispatch, gameplay};
use rustolia::play::{ChunkLifecycleEvent, GameplayActor, PlaySettings, ReloadCause};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

enum Notification {
    Chunk(ChunkLifecycleEvent),
    Reload(ReloadCause),
}

pub(super) struct Bridge {
    stopped: Arc<AtomicBool>,
    chunks: mpsc::Sender<Option<Notification>>,
    worker: Option<JoinHandle<()>>,
}

impl Bridge {
    pub(super) fn attach(
        settings: &mut PlaySettings,
        dispatch: Dispatch,
        failed: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        let stopped = Arc::new(AtomicBool::new(false));
        let running = {
            let stopped = stopped.clone();
            move || !stopped.load(Ordering::Acquire) && !failed.load(Ordering::Relaxed)
        };
        let (chunks, incoming) = mpsc::channel();
        let enabled = running.clone();
        let worker = thread::Builder::new()
            .name("rustolia-jvm-chunk-events".into())
            .spawn(move || {
                while let Ok(Some(event)) = incoming.recv() {
                    if !enabled() {
                        break;
                    }
                    match event {
                        Notification::Chunk(event) => commands::chunk_lifecycle(dispatch, event),
                        Notification::Reload(cause) => {
                            gameplay::resources_reloaded(dispatch, cause)
                        }
                    }
                }
            })?;
        let previous = settings.chunk_lifecycle_events.take();
        let queue = chunks.clone();
        let enabled = running.clone();
        settings.chunk_lifecycle_events = Some(Arc::new(move |event| {
            if let Some(previous) = &previous {
                previous(event);
            }
            if event_mask::enabled(event_mask::chunk_bit(event.loaded)) && enabled() {
                let _ = queue.send(Some(Notification::Chunk(event)));
            }
        }));

        let previous = settings.player_chunk_events.take();
        let enabled = running.clone();
        settings.player_chunk_events = Some(Arc::new(move |event| {
            if let Some(previous) = &previous {
                previous(event);
            }
            if enabled() {
                commands::player_chunk(dispatch, event);
            }
        }));

        let previous = settings.world_save_events.take();
        let enabled = running.clone();
        settings.world_save_events = Some(Arc::new(move |world| {
            if let Some(previous) = &previous {
                previous(world);
            }
            if enabled() {
                commands::world_save(dispatch, world);
            }
        }));

        // A native veto ends the chain. For editable proposals the next listener
        // receives the last approved value, including when the JVM is stopped.
        macro_rules! decision {
            ($field:ident, $send:ident) => {{
                let previous = settings.$field.take();
                let running = running.clone();
                settings.$field = Some(Arc::new(move |actor, event| {
                    previous.as_ref().is_none_or(|f| f(actor, event))
                        && (!running() || gameplay::$send(dispatch, actor, event))
                }));
            }};
        }
        macro_rules! notice {
            ($field:ident, $send:ident) => {{
                let previous = settings.$field.take();
                let running = running.clone();
                settings.$field = Some(Arc::new(move |actor, event| {
                    if let Some(f) = &previous {
                        f(actor, event);
                    }
                    if running() {
                        gameplay::$send(dispatch, actor, event);
                    }
                }));
            }};
        }
        macro_rules! edit {
            ($field:ident, $send:ident, $value:ident) => {{
                let previous = settings.$field.take();
                let running = running.clone();
                settings.$field = Some(Arc::new(move |mut event| {
                    if let Some(f) = &previous {
                        event.$value = f(event)?;
                    }
                    if !running() {
                        return Some(event.$value);
                    }
                    gameplay::$send(dispatch, event)
                }));
            }};
        }
        let previous = settings.food_level_change_events.take();
        let enabled = running.clone();
        settings.food_level_change_events = Some(Arc::new(move |actor, mut value, item| {
            if let Some(f) = &previous {
                value = f(actor, value, item)?;
            }
            if !enabled() {
                return Some(value);
            }
            match item {
                Some(stack) => gameplay::meal(dispatch, actor, value, stack),
                None => gameplay::food_level_change(dispatch, actor, value),
            }
        }));

        let previous = settings.air_change_events.take();
        let enabled = running.clone();
        settings.air_change_events = Some(Arc::new(move |actor, mut value| {
            if let Some(f) = &previous {
                value = f(actor, value)?;
            }
            if !enabled() {
                return Some(value);
            }
            gameplay::air_change(dispatch, actor, value)
        }));

        decision!(player_action_events, player_action);
        decision!(item_lifecycle_events, item_lifecycle);
        decision!(toggle_swim_events, toggle_swim);
        notice!(player_notice_events, player_notice);
        notice!(entity_notice_events, entity_notice);
        notice!(block_damage_abort_events, block_damage_abort);
        edit!(block_damage_events, block_damage, instant);
        edit!(moisture_change_events, moisture_change, state);
        edit!(fluid_level_change_events, fluid_level_change, state);
        edit!(knockback_events, knockback, result);

        let previous = settings.block_from_to_events.take();
        let enabled = running.clone();
        settings.block_from_to_events = Some(Arc::new(move |event| {
            previous.as_ref().is_none_or(|f| f(event.clone()))
                && (!enabled() || gameplay::block_from_to(dispatch, event))
        }));

        let previous = settings.sponge_absorb_events.take();
        let enabled = running.clone();
        settings.sponge_absorb_events = Some(Arc::new(move |world, pos, mut blocks| {
            if let Some(f) = &previous {
                blocks = f(world, pos, blocks)?;
            }
            if !enabled() {
                return Some(blocks);
            }
            gameplay::sponge_absorb(dispatch, world, pos, blocks)
        }));

        let previous = settings.statistic_events.take();
        let enabled = running.clone();
        settings.statistic_events = Some(Arc::new(move |id, kind, key, old, new| {
            if previous
                .as_ref()
                .is_some_and(|f| !gameplay::previous_statistic(|| f(id, kind, key, old, new)))
            {
                return false;
            }
            if !event_mask::enabled(BIT_PLAYER_STATISTIC) || !enabled() {
                return true;
            }
            let Some(world) =
                crate::plugins::live_access().and_then(|live| live.players.dimension(id))
            else {
                return true;
            };
            gameplay::statistic(dispatch, GameplayActor { world, id }, kind, key, old, new)
        }));

        let previous = settings.resources_reloaded_events.take();
        let enabled = running.clone();
        let queue = chunks.clone();
        settings.resources_reloaded_events = Some(Arc::new(move |cause| {
            if let Some(f) = &previous {
                f(cause);
            }
            if enabled() {
                let _ = queue.send(Some(Notification::Reload(cause)));
            }
        }));

        let previous = settings.container_events.take();
        settings.container_events = Some(Arc::new(move |event| {
            previous.as_ref().is_none_or(|previous| previous(event))
                && (!running() || commands::container(dispatch, event))
        }));
        Ok(Self {
            stopped,
            chunks,
            worker: Some(worker),
        })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.chunks.send(None);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustolia::level::BuiltinDimension;
    use std::cell::Cell;

    #[test]
    fn native_edits_reach_java_and_survive_bridge_shutdown() -> io::Result<()> {
        thread_local! { static OBSERVED:Cell<Option<i32>> = const {Cell::new(None)}; }
        extern "C" fn dispatch(_id: i32, action: i32, _length: i32) -> i32 {
            if action == 258 {
                OBSERVED.set(Some((commands::rustolia_command_read(2) >> 32) as i32));
                commands::rustolia_command_write(i64::from_be_bytes(*b"food 8\0\0"), 6);
                commands::rustolia_command_write(0, 0);
            }
            1
        }
        let mut settings = PlaySettings {
            food_level_change_events: Some(Arc::new(|_, value, _| {
                (value != 0).then_some(value + 1)
            })),
            ..Default::default()
        };
        let failed = Arc::new(AtomicBool::new(false));
        let bridge = Bridge::attach(&mut settings, dispatch, failed.clone())?;
        let actor = GameplayActor {
            world: BuiltinDimension::Nether,
            id: 31,
        };
        let change = settings.food_level_change_events.unwrap();
        assert_eq!(change(actor, 0, None), None);
        assert_eq!(OBSERVED.take(), None);
        assert_eq!(change(actor, 3, None), Some(8));
        assert_eq!(OBSERVED.take(), Some(4));
        failed.store(true, Ordering::Release);
        assert_eq!(change(actor, 5, None), Some(6));
        failed.store(false, Ordering::Release);
        drop(bridge);
        assert_eq!(change(actor, 6, None), Some(7));
        assert_eq!(OBSERVED.take(), None);
        Ok(())
    }
}
