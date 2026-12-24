//! LecternBlock.placeBook and LecternMenu.clickMenuButton. A single
//! owner validates the inventory, lets plugins decide and publishes
//! the resulting block, book and any overflow against one delivery.
use super::*;
use crate::chunk::{LECTERN, Lectern};
use crate::chunk_wire::ChunkIds;
use crate::drops::Thrower;
use crate::player_data::Item;

#[cfg(test)]
mod comparison;

type Pos = [i32; 3];
type Overflow<'a> = (Thrower, Option<&'a PlayerControls>, u8);

pub(crate) fn button_page(page: i32, button: u32) -> Option<i32> {
    match button {
        1 => Some(page.wrapping_sub(1)),
        2 => Some(page.wrapping_add(1)),
        100.. => Some(i32::try_from(button).ok()? - 100),
        _ => None,
    }
}

enum Action {
    Insert(Item),
    Menu {
        expected: Lectern,
        button: u32,
        overflow: Option<(Thrower, Option<PlayerControls>, u8)>,
    },
}

impl World {
    pub(in crate::play) fn insert_lectern_book(
        &self,
        view: &View,
        pos: Pos,
        slot: &roster::Slot,
        book: &Item,
    ) -> io::Result<bool> {
        if book.count == 0 {
            return Ok(false);
        }
        let mut one = book.clone();
        one.count = 1;
        Ok(self
            .change_lectern(view, pos, slot, Action::Insert(one))?
            .is_some())
    }

    pub(in crate::play) fn lectern_button(
        &self,
        view: &View,
        pos: Pos,
        slot: &roster::Slot,
        expected: &Lectern,
        button: u32,
        overflow: Option<Overflow<'_>>,
    ) -> io::Result<Option<Lectern>> {
        if button != 3 && (overflow.is_some() || button_page(expected.page, button).is_none()) {
            return Ok(None);
        }
        self.change_lectern(
            view,
            pos,
            slot,
            Action::Menu {
                expected: expected.clone(),
                button,
                overflow: overflow.map(|(who, controls, count)| (who, controls.cloned(), count)),
            },
        )
    }

    fn change_lectern(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
        slot: &roster::Slot,
        action: Action,
    ) -> io::Result<Option<Lectern>> {
        let center = view.center;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let donor = self.staged_copy();
        if !visible(center, key)
            || self.registry.is_none()
            || self.ground.get().is_none()
            || donor
                && !matches!(
                    &action,
                    Action::Menu {
                        button: 1 | 2 | 100..,
                        overflow: None,
                        ..
                    }
                )
        {
            return Ok(None);
        }
        // As with copied machines, reserve the file stripe through the
        // owner's installation and the new disk digest's acknowledgement.
        let _guard = donor.then(|| self.files[stripe(key)].lock().unwrap());
        let events = self.lectern_events.clone();
        let inserts = self.lectern_insert_events.clone();
        let (id, uuid) = (slot.id, slot.profile_id);
        let owner = self.live.clone();
        let dirty = self.dirty.clone();
        let power = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        let result = self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(loaded) = chunks.get(&key) else {
                return claim.respond(None);
            };
            let placing = matches!(action, Action::Insert(_));
            let reach = if placing { 1. } else { 4. };
            let Some(players) = loaded.effects.recipients.get() else {
                return claim.respond(None);
            };
            let Some(mode) = players.block_user(id, Some(center), pos, reach) else {
                return claim.respond(None);
            };
            if !loaded.editable
                || loaded.copied != donor
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, uuid))
            {
                return claim.respond(None);
            }
            let registry = &ground.registry;
            let mut snapshot = loaded.chunk.read().unwrap().clone();
            let stand = if donor {
                snapshot.copied_lectern(pos, registry)
            } else {
                snapshot.lectern(x, y, z, registry).ok()
            };
            let Some(mut next) = stand else {
                return claim.respond(None);
            };
            let Some(old) = snapshot.block(x, y, z).cloned() else {
                return claim.respond(None);
            };
            let Some(old_id) = registry.block_id(&old) else {
                return claim.respond(None);
            };
            if *old.name() != LECTERN
                || next.has_book() != old.property("has_book").is_some_and(|s| *s == "true")
            {
                return claim.respond(None);
            }
            let event = |button, book| events::LecternEvent {
                uuid,
                pos,
                button,
                book,
                page: next.page,
                chunk: snapshot.clone(),
                owner: owner.clone(),
            };
            let mut drops = Vec::new();
            let changing_book = match action {
                Action::Insert(book) => {
                    if next.has_book() {
                        return claim.respond(None);
                    }
                    let approved = match inserts {
                        Some(insert) => insert(event(0, book)),
                        None => Some(book),
                    };
                    let Some(book) = approved else {
                        return claim.respond(None);
                    };
                    if book.count != 1 || next.set_book(Some(book), registry).is_err() {
                        return claim.respond(None);
                    }
                    true
                }
                Action::Menu {
                    expected,
                    button,
                    overflow,
                } => {
                    if expected != next || !next.has_book() || button == 3 && !mode.may_build() {
                        return claim.respond(None);
                    }
                    let mut page = button_page(next.page, button).unwrap_or(next.page);
                    // Direct page jumps do not enter Paper's left/right hook.
                    if button <= 3
                        && let Some(handler) = events
                    {
                        let Some(value) = handler(event(button, next.book.clone().unwrap())) else {
                            return claim.respond(None);
                        };
                        page = value;
                    }
                    if button == 3 {
                        if let Some((who, controls, count)) = overflow {
                            let mut book = next.book.take().unwrap();
                            if who.uuid != uuid
                                || count == 0
                                || count > book.count
                                || mode != GameMode::Survival
                            {
                                return claim.respond(None);
                            }
                            book.count = count;
                            let Some(batch) = ground.overflow(
                                chunks,
                                players,
                                center,
                                id,
                                (who, controls),
                                book,
                            )?
                            else {
                                return claim.respond(None);
                            };
                            drops = batch;
                        }
                        next.set_book(None, registry)?;
                        true
                    } else {
                        if !next.set_page(page) {
                            return claim.respond(Some((next, None)));
                        }
                        false
                    }
                }
            };
            let data = Arc::make_mut(&mut snapshot);
            if donor {
                // The player, prior page and plugin decision have all been
                // checked on the owner. No copied action exchanges inventory.
                data.set_copied_lectern_page(pos, next.page)?;
                let writer = chunks.get_mut(&key).unwrap().begin_write();
                return claim.respond(Some((next, Some((snapshot, writer)))));
            }
            let changed = if changing_book {
                let facing = old
                    .property("facing")
                    .map(|v| v.to_string_lossy())
                    .unwrap_or_else(|| "north".into());
                let state = BlockState::new(LECTERN)
                    .with_property("facing", facing.as_str())
                    .with_property("has_book", if placing { "true" } else { "false" })
                    .with_property("powered", "false");
                if registry.block_id(&state).is_none() {
                    return claim.respond(None);
                }
                data.set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
                Some(state)
            } else {
                None
            };
            data.set_lectern(x, y, z, &next, registry)?;
            // Claim serializes with player transfer and connection timeout.
            // No listener or neighbour work runs under its queue lock.
            claim.commit(|| {
                let loaded = chunks.get_mut(&key).unwrap();
                *loaded.chunk.write().unwrap() = snapshot;
                dirty.mark(key, loaded);
                if !drops.is_empty() {
                    ground.publish(drops);
                }
                Ok(Some((next, None)))
            })?;
            let loaded = chunks.get_mut(&key).unwrap();
            if let Some(state) = changed {
                if placing
                    && let Some(sound) =
                        registry.id("minecraft:sound_event", "minecraft:item.book.put")
                {
                    loaded.effects.block_sound(pos, sound, 1., 1., None);
                }
                loaded.broadcast(pos, &old, &state, false);
                if let Some(power) = power.get() {
                    power.notify(chunks, ground, pos, Some(old_id))?;
                    power.block_change(chunks, pos, placing.then_some(uuid), &state);
                }
            } else if let Some(power) = power.get() {
                power.lectern_page_changed(chunks, ground, pos)?;
            } else {
                loaded.effects.level_event(pos, 1043);
            }
            Ok(())
        })?;
        let Some((next, staged)) = result else {
            return Ok(None);
        };
        if let Some((snapshot, _writer)) = staged {
            let Some(receipt) = self.save.stage(&[&snapshot], &[])? else {
                return Ok(None);
            };
            receipt.commit(self, center, move |chunks, installed| {
                let loaded = chunks.get_mut(&key).expect("view pins lectern");
                loaded.replace(snapshot);
                installed.done();
                // Copied worlds have no circuit simulator. Preserve the
                // saved block state and publish the page turn to listeners.
                loaded.effects.level_event(pos, 1043);
            })?;
        }
        Ok(Some(next))
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn lectern_take_rejects_stale_pages_and_vetoed_overflow_before_commit() -> io::Result<()> {
    use crate::books::{Text, Writable};
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let (view, _) = world.watch(CENTER)?;
    let pos = [42, 64, 40];
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Reader".into(),
                id: [17; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.stage(
        Default::default(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let block = BlockState::new(LECTERN)
        .with_property("facing", "north")
        .with_property("powered", "false")
        .with_property("has_book", "false");
    assert!(world.set_block(&view, pos, block)?);
    let mut book = Item::new("writable_book", 1)?;
    book.set_writable_book(&Writable {
        pages: vec![Text::plain("First"), Text::plain("Last")],
    })?;
    assert!(world.insert_lectern_book(&view, pos, &slot, &book)?);
    let current = || view.chunk(CENTER).unwrap().lectern(42, 64, 40, &registry);
    let first = current()?;
    let last = world
        .lectern_button(&view, pos, &slot, &first, 2, None)?
        .unwrap();
    assert_eq!(last.page, 1);
    assert!(
        world
            .lectern_button(&view, pos, &slot, &first, 3, None)?
            .is_none()
    );
    let who = Thrower {
        uuid: slot.profile_id,
        pos: SPAWN,
        rotation: [0., 0.],
        eye_height: 1.62,
    };
    let veto: PlayerControls = Arc::new(|_, event| {
        assert!(matches!(event, PlayerControl::DropItem(_)));
        ControlReply {
            cancelled: true,
            ..Default::default()
        }
    });
    let take = |controls: Option<&PlayerControls>| {
        world.lectern_button(&view, pos, &slot, &last, 3, Some((who, controls, 1)))
    };
    assert!(take(Some(&veto))?.is_none());
    assert_eq!(current()?, last);
    assert!(world.drops(CENTER, 0).items.is_empty());
    assert_eq!(take(None)?, Some(Lectern::default()));
    assert!(take(None)?.is_none());
    let items = world.drops(CENTER, 0).items;
    assert_eq!(items.len(), 1);
    let dropped = items.values().next().unwrap();
    assert_eq!(dropped.item(), Some(&book));
    assert_eq!(dropped.thrower(), None);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn lectern_native_reload_clamps_blank_books_before_publication() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::storage::RegionFile;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut blank = Lectern::default();
    blank.set_book(Some(Item::new("writable_book", 1)?), &registry)?;
    let state = BlockState::new(LECTERN)
        .with_property("facing", "north")
        .with_property("powered", "false")
        .with_property("has_book", "true");
    let mut chunk = crate::storage::flat_chunk(CENTER);
    for x in 42..=44 {
        chunk.set_block(x, 64, 40, state.clone()).unwrap();
        chunk.set_lectern(x, 64, 40, &blank, &registry)?;
        assert_eq!(chunk.lectern(x, 64, 40, &registry)?.page, 0);
    }
    let mut fields = chunk.into_nbt();
    let Some(Tag::List(entries)) = fields.get_mut("block_entities") else {
        unreachable!()
    };
    let Tag::Compound(opaque) = &mut entries[1] else {
        unreachable!()
    };
    opaque.insert("plugin", Tag::Int(1));
    entries.push(entries[2].clone());
    let protected = entries[1..].to_vec();
    Save::open(dir.path())?.write(&ChunkData::from_nbt(fields).unwrap())?;
    let disk = || RegionFile::open(dir.path(), CENTER.into())?.read(CENTER);
    let before = disk()?.unwrap();
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let (view, _) = world.watch(CENTER)?;
    let loaded = view.chunk(CENTER).unwrap();
    let stand = loaded.lectern(42, 64, 40, &registry)?;
    assert_eq!(stand.page, -1);
    assert_eq!(stand.book, blank.book);
    assert_eq!(&loaded.block_entities().unwrap()[1..], protected.as_slice());
    for x in 43..=44 {
        assert!(loaded.lectern(x, 64, 40, &registry).is_err());
    }
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    assert_eq!(disk()?.unwrap(), before);
    Ok(())
}
