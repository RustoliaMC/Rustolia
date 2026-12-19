//! Chunk lifecycle notifications must never wait for a JVM listener.
use crate::commands::{self, Dispatch};
use rustolia::play::{ChunkLifecycleEvent, PlaySettings};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

pub(super) struct Bridge {
    stopped: Arc<AtomicBool>,
    chunks: mpsc::Sender<Option<ChunkLifecycleEvent>>,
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
                    commands::chunk_lifecycle(dispatch, event);
                }
            })?;
        let previous = settings.chunk_lifecycle_events.take();
        let queue = chunks.clone();
        let enabled = running.clone();
        settings.chunk_lifecycle_events = Some(Arc::new(move |event| {
            if let Some(previous) = &previous {
                previous(event);
            }
            if enabled() {
                let _ = queue.send(Some(event));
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
