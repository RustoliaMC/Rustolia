//! Dispatch synchronous gameplay events on their owner. Only reloads use a worker.
use super::event_mask::{self, BIT_PLAYER_STATISTIC};
use crate::commands::{self, Dispatch, gameplay};
use rustolia::play::{GameplayActor, PlaySettings, ReloadCause};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

pub(super) struct Bridge {
    stopped: Arc<AtomicBool>,
    reloads: mpsc::Sender<Option<ReloadCause>>,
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
        let (reloads, incoming) = mpsc::channel();
        let enabled = running.clone();
        let worker = thread::Builder::new()
            .name("rustolia-jvm-reload-events".into())
            .spawn(move || {
                while let Ok(Some(event)) = incoming.recv() {
                    if !enabled() {
                        break;
                    }
                    gameplay::resources_reloaded(dispatch, event);
                }
            })?;
        let previous = settings.chunk_lifecycle_events.take();
        let enabled = running.clone();
        settings.chunk_lifecycle_events = Some(Arc::new(move |event| {
            if let Some(previous) = &previous {
                previous(event);
            }
            if enabled() {
                commands::chunk_lifecycle(dispatch, event);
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
        let previous = settings.entity_jump_events.take();
        let enabled = running.clone();
        settings.entity_jump_events = Some(Arc::new(move |actor, uuid| {
            previous.as_ref().is_none_or(|f| f(actor, uuid))
                && (!enabled() || gameplay::entity_jump(dispatch, actor))
        }));

        let previous = settings.entity_damage_item_events.take();
        let enabled = running.clone();
        settings.entity_damage_item_events = Some(Arc::new(move |actor, uuid, item, mut damage| {
            if let Some(f) = &previous {
                damage = f(actor, uuid, item, damage)?;
            }
            if !enabled() || damage == 0 {
                return Some(damage);
            }
            gameplay::entity_damage_item(dispatch, actor, item, damage)
        }));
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
        let queue = reloads.clone();
        settings.resources_reloaded_events = Some(Arc::new(move |cause| {
            if let Some(f) = &previous {
                f(cause);
            }
            if enabled() {
                let _ = queue.send(Some(cause));
            }
        }));

        let previous = settings.container_events.take();
        settings.container_events = Some(Arc::new(move |event| {
            previous.as_ref().is_none_or(|previous| previous(event))
                && (!running() || commands::container(dispatch, event))
        }));
        Ok(Self {
            stopped,
            reloads,
            worker: Some(worker),
        })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.reloads.send(None);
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
    fn chunk_callbacks_finish_on_the_calling_thread() -> io::Result<()> {
        thread_local! { static SEEN: Cell<u8> = const { Cell::new(0) }; }
        extern "C" fn dispatch(_: i32, action: i32, _: i32) -> i32 {
            if action == 253 {
                SEEN.set(SEEN.get() + 1);
                commands::rustolia_command_write(i64::from_be_bytes(*b"discard\0"), 7);
                commands::rustolia_command_write(0, 0);
            }
            1
        }
        let mut settings = PlaySettings::default();
        let bridge = Bridge::attach(&mut settings, dispatch, Arc::default())?;
        let callback = settings.chunk_lifecycle_events.unwrap();
        let mut event = rustolia::play::ChunkLifecycleEvent {
            world: BuiltinDimension::Nether,
            chunk: rustolia::region::ChunkPos::new(3, -1),
            loaded: true,
            flag: true,
        };
        callback(event);
        assert_eq!(SEEN.get(), 2);
        event.loaded = false;
        callback(event);
        assert_eq!(SEEN.get(), 3);
        drop(bridge);
        callback(event);
        assert_eq!(SEEN.get(), 3);
        Ok(())
    }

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
