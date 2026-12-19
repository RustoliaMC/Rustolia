//! SpawnEggItem.useOn edits the existing block entity. It neither places
//! another block nor creates an entity beside the spawner.
use super::*;
use crate::mobs::Kind;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::play) enum Reply {
    Changed,
    Disabled,
    Denied,
}

impl World {
    pub(in crate::play) fn configure_spawner(
        &self,
        view: &View,
        pos @ [x, _, z]: [i32; 3],
        expected: Arc<ChunkData>,
        actor: [u8; 16],
        kind: Kind,
    ) -> io::Result<Reply> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        if self.staged_copy() || expected.pos() != key || !visible(view.center, key) {
            return Ok(Reply::Denied);
        }
        let Ok(mut before) = expected.spawner(pos) else {
            return Ok(Reply::Denied);
        };
        let revision = expected.block_revision();
        let _guard = self.files[stripe(key)].lock().unwrap();
        let simulation = self.mobs.clone();
        let protection = self.spawn_protection.clone();
        let (reply, staged) = self.call(view.center, move |chunks| -> io::Result<_> {
            let deny = || Ok((Reply::Denied, None));
            let (Some(sim), Some(loaded)) = (simulation.get(), chunks.get_mut(&key)) else {
                return deny();
            };
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, actor))
                || !sim.allowed(kind)
            {
                return deny();
            }
            let current = loaded.chunk.read().unwrap().clone();
            let Ok(live) = current.spawner(pos) else {
                return deny();
            };
            // A normal tick can advance the countdown and initialize an
            // empty SpawnData. Preserve both without accepting a different mob.
            before.delay = live.delay;
            if before.entity.is_empty() {
                before.has_spawn_data = live.has_spawn_data;
            }
            if current.block_revision() != revision || live != before {
                return deny();
            }
            if !sim.spawners_enabled() {
                return Ok((Reply::Disabled, None));
            }
            let mut edited = (*current).clone();
            edited.set_spawner_entity(pos, kind.id())?;
            let notify = sim.spawner_changed(&edited.spawner(pos)?)?;
            Ok((
                Reply::Changed,
                Some((Arc::new(edited), notify, loaded.begin_write())),
            ))
        })??;
        if let Some((edited, notify, _token)) = staged {
            self.save.write(&edited)?;
            self.commit(view.center, move |chunks| {
                let loaded = chunks.get_mut(&key).expect("view pins edited spawner");
                loaded.replace(edited);
                notify();
            })?;
        }
        Ok(reply)
    }
}
