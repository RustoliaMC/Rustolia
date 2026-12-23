//! DecoratedPotBlock.useItemOn and useWithoutItem. Resolve a template's
//! single slot before testing compatibility, even on an unsuccessful click.
use super::*;
use crate::chunk::pot::ID;
use crate::player_data::Item;

impl World {
    pub(in crate::play) fn use_pot(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos @ [x, y, z]: [i32; 3],
        state: &BlockState,
        item: Option<Item>,
        main: bool,
    ) -> io::Result<Option<bool>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let center = view.center;
        let in_place_java = self.in_place_java();
        let id = slot.id;
        if !visible(center, key)
            || *state.name() != ID
            || !self.supports_chests()
            || self.ground.get().is_none()
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, slot.profile_id))
        {
            return Ok(None);
        }
        let expected = state.clone();
        let dirty = self.dirty.clone();
        let treasure = self.treasure.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(loaded) = chunks.get_mut(&key).filter(|l| {
                l.editable && (!l.copied || in_place_java) && l.writing.strong_count() == 0
            }) else {
                return claim.respond(None);
            };
            let Some(players) = loaded.effects.recipients.get() else {
                return claim.respond(None);
            };
            if players.block_user(id, Some(center), pos, 1.).is_none() {
                return claim.respond(None);
            }
            let registry = &ground.registry;
            let mut data = loaded.chunk.read().unwrap().clone();
            if data.block(x, y, z) != Some(&expected) {
                return claim.respond(None);
            }
            let Ok(mut pot) = data.pot(pos, registry) else {
                return claim.respond(None);
            };
            let mut pitch = None;
            claim.commit(|| {
                let opened = treasure.unpack_pot(&mut pot, &data, pos, registry)?;
                if let Some(mut item) = item
                    && let Ok(max) = crate::drops::stack_limit(&item, registry)
                    && pot.item.as_ref().is_none_or(|other| {
                        other.id == item.id
                            && other.components() == item.components()
                            && other.count < max
                    })
                {
                    item.count = pot.item.as_ref().map_or(1, |other| other.count + 1);
                    pitch = Some(0.7 + 0.5 * (item.count as f32 / max as f32));
                    pot.item = Some(item);
                }
                if opened || pitch.is_some() {
                    Arc::make_mut(&mut data).set_pot(pos, &pot, registry)?;
                    *loaded.chunk.write().unwrap() = data;
                    dirty.mark(key, loaded);
                    loaded.container_changed(pos);
                }
                Ok(Some(pitch.is_some()))
            })?;
            if pitch.is_some() || main {
                let sound = if pitch.is_some() {
                    "minecraft:block.decorated_pot.insert"
                } else {
                    "minecraft:block.decorated_pot.insert_fail"
                };
                if let Some(sound) = registry.id("minecraft:sound_event", sound) {
                    loaded
                        .effects
                        .block_sound(pos, sound, 1., pitch.unwrap_or(1.), None);
                }
                if pitch.is_some()
                    && let Some(players) = loaded.effects.recipients.get()
                    && let Some(id) = registry.id("minecraft:particle_type", "minecraft:dust_plume")
                {
                    farming::particle(
                        players,
                        id,
                        [x as f64 + 0.5, y as f64 + 1.2, z as f64 + 0.5],
                        [0.; 6],
                        7,
                    );
                }
                loaded
                    .effects
                    .block_event(registry, pos, ID, 1, usize::from(pitch.is_none()));
            }
            Ok(())
        })
    }
}
