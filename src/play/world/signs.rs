//! A connection owns the only strong editor token. The chunk owner checks
//! the token again at submission, independently of the player's UUID.
use super::*;
use crate::chunk::{Sign, SignText};
use crate::chunk_wire::ChunkIds;

#[cfg(all(test, target_os = "linux"))]
mod copied;
mod seams;
pub(super) use seams::{Seams, Updates};
mod support;
pub(super) use support::Detachments;

type Pos = [i32; 3];

pub(in crate::play) struct SignEditor {
    pub pos: Pos,
    pub front: bool,
    login: Arc<i32>,
    expected: Option<Box<(BlockState, Sign)>>,
}

pub(in crate::play) enum SignAction {
    Dye(String),
    Glow(bool),
    Wax,
}

fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn solid(
    registry: &RegistrySnapshot,
    flow: Option<&liquid::Simulation>,
    state: &BlockState,
) -> bool {
    flow.and_then(|sim| sim.tables.solid(registry.block_id(state)?))
        .unwrap_or_else(|| farming::legacy_solid(registry, state))
}

fn support_pos([x, y, z]: Pos, state: &BlockState) -> Option<Pos> {
    let name = state.name().to_string_lossy();
    Some(
        if name.ends_with("_wall_sign") || name.ends_with("_wall_banner") {
            match state
                .property("facing")
                .map(|s| s.to_string_lossy())
                .as_deref()
                .unwrap_or("north")
            {
                "north" => [x, y, z + 1],
                "south" => [x, y, z - 1],
                "west" => [x + 1, y, z],
                "east" => [x - 1, y, z],
                _ => return None,
            }
        } else {
            [x, y - 1, z]
        },
    )
}

// Standing and wall signs and banners check the legacy isSolid flag.
// Recheck on the owner in case the support changed after item targeting.
pub(super) fn supported(
    chunks: &Chunks,
    registry: &RegistrySnapshot,
    flow: Option<&liquid::Simulation>,
    pos: Pos,
    state: &BlockState,
) -> bool {
    if Sign::is_hanging(&state.name().to_string_lossy()) {
        return hanging::supported(registry, pos, state, |at @ [x, y, z]| {
            let loaded = chunks.get(&key(at))?;
            if loaded.writing.strong_count() != 0 {
                return None;
            }
            loaded.chunk.read().unwrap().block(x, y, z).cloned()
        });
    }
    let Some(support) = support_pos(pos, state) else {
        return false;
    };
    let Some(loaded) = chunks.get(&key(support)) else {
        return false;
    };
    let [x, y, z] = support;
    loaded.writing.strong_count() == 0
        && loaded
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .is_some_and(|block| solid(registry, flow, block))
}

// SignBlockEntity allows four extra blocks while editing.
fn active(
    players: &PlayerEntities,
    id: i32,
    pos: Pos,
    center: Option<ChunkPos>,
    buffer: f64,
) -> bool {
    players
        .block_user(id, center, pos, buffer)
        .is_some_and(GameMode::may_build)
}

pub(super) fn can_modify(loaded: &Loaded, uuid: [u8; 16], pos: Pos, center: ChunkPos) -> bool {
    let Some(players) = loaded.effects.recipients.get() else {
        return false;
    };
    let Some(entity) = players.get(uuid) else {
        return false;
    };
    active(players, entity.id() as i32, pos, Some(center), 1.)
}

// SignBlockEntity.updateSignText also refreshes the block after a veto.
// Advance the watcher sequence without touching heightmaps or light.
fn publish(
    loaded: &mut Loaded,
    dirty: &Dirty,
    mut snapshot: Arc<ChunkData>,
    pos @ [x, y, z]: Pos,
    replacement: Option<Sign>,
    in_place_java: bool,
) -> Option<()> {
    let state = snapshot.block(x, y, z)?.clone();
    let next = Arc::make_mut(&mut snapshot);
    if let Some(sign) = &replacement {
        if in_place_java {
            let kind = Sign::entity_id(&state.name().to_string_lossy())?;
            let mut record = next.tile_record(pos, kind).ok()?.clone();
            for (field, value) in sign.update_tag().ok()?.iter() {
                record.insert(field.clone(), value.clone());
            }
            next.replace_tile_record(pos, kind, record).ok()?;
        } else {
            next.set_sign(x, y, z, sign).ok()?;
        }
    }
    next.advance_sign_revision();
    *loaded.chunk.write().unwrap() = snapshot;
    if replacement.is_some() {
        dirty.mark(key(pos), loaded);
    }
    loaded.broadcast(pos, &state, &state, false);
    Some(())
}

impl World {
    pub(in crate::play) fn sign_support(&self, state: &BlockState) -> bool {
        self.registry
            .as_deref()
            .is_some_and(|registry| solid(registry, self.liquid.get(), state))
    }

    // Keep the block entity type and text from the same chunk revision.
    pub(in crate::play) fn sign_in_view(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
    ) -> Option<(&'static str, Sign)> {
        let registry = self.registry.as_deref()?;
        if !visible(view.center, key(pos)) {
            return None;
        }
        let chunk = view.chunk(key(pos))?;
        let kind = Sign::entity_id(&chunk.block(x, y, z)?.name().to_string_lossy())?;
        let sign = if self.save.is_copy() && !self.in_place_java() {
            chunk.copied_sign(pos, registry)?
        } else {
            chunk.sign(x, y, z).ok()?
        };
        Some((kind, sign))
    }

    fn with_sign<T: Send + 'static>(
        &self,
        view: &View,
        pos @ [x, y, z]: Pos,
        slot: &roster::Slot,
        buffer: f64,
        action: impl FnOnce(&mut Loaded, Arc<ChunkData>, Sign) -> Option<T> + Send + 'static,
    ) -> io::Result<Option<T>> {
        let center = view.center;
        if self.registry.is_none() || !visible(center, key(pos)) {
            return Ok(None);
        }
        let copied = self.save.is_copy();
        let donor = copied && !self.in_place_java();
        let protection = self.spawn_protection.clone();
        let (id, uuid) = (slot.id, slot.profile_id);
        self.call(center, move |chunks| {
            let loaded = chunks.get_mut(&key(pos))?;
            let players = loaded.effects.recipients.get()?;
            if players.get(uuid)?.id() as i32 != id
                || !loaded.editable
                || loaded.copied != copied
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, uuid))
                || !active(players, id, pos, Some(center), buffer)
            {
                return None;
            }
            // A disconnected player or one who walked away cannot keep
            // the other side locked, even before the stale UI is dropped.
            if let Some(lease) = loaded.sign_editors.get(&pos).and_then(Weak::upgrade)
                && *lease != id
                && active(players, *lease, pos, None, 4.)
            {
                return None;
            }
            let snapshot = loaded.chunk.read().unwrap().clone();
            let sign = if donor {
                snapshot.copied_sign(pos, loaded.registry.as_deref()?)?
            } else {
                snapshot.sign(x, y, z).ok()?
            };
            if sign.waxed {
                return None;
            }
            action(loaded, snapshot, sign)
        })
    }

    pub(in crate::play) fn reserve_sign(
        &self,
        view: &View,
        pos: Pos,
        front: bool,
        slot: &roster::Slot,
    ) -> io::Result<Option<SignEditor>> {
        let id = slot.id;
        let donor = self.save.is_copy() && !self.in_place_java();
        self.with_sign(view, pos, slot, 1., move |loaded, snapshot, sign| {
            let expected = if donor {
                let [x, y, z] = pos;
                Some(Box::new((snapshot.block(x, y, z)?.clone(), sign)))
            } else {
                None
            };
            let login = Arc::new(id);
            loaded.sign_editors.insert(pos, Arc::downgrade(&login));
            Some(SignEditor {
                pos,
                front,
                login,
                expected,
            })
        })
    }

    pub(in crate::play) fn edit_sign(
        &self,
        view: &View,
        editor: SignEditor,
        slot: &roster::Slot,
        mut lines: [String; 4],
        filter_text: bool,
    ) -> io::Result<bool> {
        if *editor.login != slot.id {
            return Ok(false);
        }
        let SignEditor {
            pos,
            front,
            login,
            expected,
        } = editor;
        let [x, y, z] = pos;
        let center = view.center;
        let in_place_java = self.in_place_java();
        let donor = self.save.is_copy() && !in_place_java;
        let _guard = donor.then(|| self.files[stripe(key(pos))].lock().unwrap());
        let uuid = slot.profile_id;
        let events = self.sign_change_events.clone();
        let owner = self.live.clone();
        let dirty = self.dirty.clone();
        let result = self.with_sign(
            view,
            pos,
            slot,
            4.,
            move |loaded, mut snapshot, mut sign| {
                let current = loaded.sign_editors.get(&pos)?.upgrade()?;
                if !Arc::ptr_eq(&login, &current) {
                    return None;
                }
                loaded.sign_editors.remove(&pos);
                if donor {
                    let (state, reserved) = expected.as_deref()?;
                    if snapshot.block(x, y, z)? != state || &sign != reserved {
                        return None;
                    }
                }
                if filter_text {
                    lines = lines.map(|line| SignText::filtered_line(&line));
                }
                let approved = match events {
                    Some(handler) => handler(events::SignChangeEvent {
                        uuid,
                        pos,
                        front,
                        lines: lines.clone(),
                        chunk: snapshot.clone(),
                        owner,
                    }),
                    None => Some(lines.clone()),
                };
                let replacement = approved.map(|edited| {
                    sign.side_mut(front).set_lines(lines, edited);
                    sign
                });
                if donor && let Some(sign) = replacement.as_ref() {
                    if !active(
                        loaded.effects.recipients.get()?,
                        *login,
                        pos,
                        Some(center),
                        4.,
                    ) {
                        return None;
                    }
                    Arc::make_mut(&mut snapshot)
                        .set_copied_sign_lines(pos, front, sign.side(front))
                        .ok()?;
                    return Some(Some((snapshot, loaded.begin_write())));
                }
                // Native edits and veto refreshes retain their normal path.
                publish(loaded, &dirty, snapshot, pos, replacement, in_place_java)?;
                Some(None)
            },
        )?;
        let Some(staged) = result else {
            return Ok(false);
        };
        if let Some((snapshot, _writer)) = staged {
            let Some(receipt) = self.save.stage(&[&snapshot], &[])? else {
                return Ok(false);
            };
            receipt.commit(self, center, move |chunks, installed| {
                let loaded = chunks.get_mut(&key(pos)).expect("view pins sign");
                let state = snapshot.block(x, y, z).expect("validated sign").clone();
                loaded.replace(snapshot);
                installed.done();
                loaded.broadcast(pos, &state, &state, false);
            })?;
        }
        Ok(true)
    }

    pub(in crate::play) fn apply_sign(
        &self,
        view: &View,
        pos: Pos,
        front: bool,
        slot: &roster::Slot,
        action: SignAction,
    ) -> io::Result<bool> {
        let in_place_java = self.in_place_java();
        if self.save.is_copy() && !in_place_java {
            return Ok(false);
        }
        let dirty = self.dirty.clone();
        Ok(self
            .with_sign(view, pos, slot, 1., move |loaded, snapshot, mut sign| {
                let text = sign.side_mut(front);
                let wax = matches!(action, SignAction::Wax);
                if !wax && !text.has_message() {
                    return None;
                }
                match action {
                    SignAction::Dye(color) if text.color != color => text.color = color,
                    SignAction::Glow(on) if text.glowing != on => text.glowing = on,
                    SignAction::Wax => sign.waxed = true,
                    _ => return None,
                }
                publish(loaded, &dirty, snapshot, pos, Some(sign), in_place_java)?;
                if wax {
                    loaded.sign_editors.remove(&pos);
                    loaded.effects.level_event(pos, 3003);
                }
                Some(())
            })?
            .is_some())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn sign_edit_lease_is_per_login_and_block_and_preserves_queued_text() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::new(150.).unwrap())?;
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let (view, _) = world.watch(CENTER)?;
    let (peer, _) = world.watch(CENTER)?;
    let pos = [42, 64, 40];
    let sign = BlockState::new("minecraft:oak_sign")
        .with_property("rotation", "0")
        .with_property("waterlogged", "false");
    assert!(world.set_block(&view, pos, sign.clone())?);
    let login = |id| -> io::Result<roster::Slot> {
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    name: format!("Writer{id}"),
                    id: [id; 16],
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
        Ok(slot)
    };
    let a = login(1)?;
    let b = login(2)?;
    let open =
        |slot: &roster::Slot, front: bool| world.reserve_sign(&view, pos, front, slot).unwrap();
    let lines = || {
        [
            "A\u{7f}B".to_string(),
            String::new(),
            String::new(),
            String::new(),
        ]
    };

    let writer = world.call(CENTER, |chunks| {
        chunks.get_mut(&CENTER).unwrap().begin_write()
    })?;
    assert!(open(&a, true).is_none());
    drop(writer);
    let first = open(&a, true).unwrap();
    assert!(open(&b, false).is_none());
    assert!(!world.apply_sign(&peer, pos, false, &b, SignAction::Wax)?);
    a.stage(
        roster::Pose {
            pos: [32., 64., 40.5],
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    let second = open(&b, false).unwrap();
    a.stage(
        Default::default(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    assert!(!world.edit_sign(&view, first, &a, lines(), false)?);
    assert!(world.set_block(&view, pos, BlockState::new("minecraft:air"))?);
    assert!(world.set_block(&view, pos, sign)?);
    assert!(!world.edit_sign(&peer, second, &b, lines(), false)?);

    let abandoned = open(&a, true).unwrap();
    drop(a);
    let back = open(&b, false).unwrap();
    drop(abandoned);
    assert!(world.edit_sign(&peer, back, &b, lines(), true)?);
    assert!(world.edit_sign(&peer, open(&b, true).unwrap(), &b, lines(), false)?);
    assert!(world.apply_sign(&peer, pos, true, &b, SignAction::Glow(true))?);
    assert!(world.apply_sign(&peer, pos, false, &b, SignAction::Wax)?);
    assert!(open(&b, true).is_none());
    let updates: Vec<_> = view.changes()?.collect();
    assert_eq!(updates.len(), 7);
    assert!(
        updates
            .windows(2)
            .all(|p| p[0].revision + 1 == p[1].revision)
    );
    assert!(updates[1].sign.is_none());
    let before = updates[3].sign.as_ref().unwrap();
    assert_eq!(before.back.lines[0], "AB");
    assert!(!before.front.has_message());
    assert!(!updates[4].sign.as_ref().unwrap().front.glowing);
    let last = updates[6].sign.as_ref().unwrap();
    assert!(last.waxed && last.front.glowing);
    assert_eq!(last.front.lines, lines());
    assert_eq!(last.front.filtered.as_ref().unwrap()[0], "AB");
    world.save_chunks()?;
    let mut file = crate::storage::RegionFile::open(dir.path(), super::save::REGION)?;
    let stored = file.read_chunk(CENTER)?.unwrap();
    assert_eq!(&stored.sign(42, 64, 40)?, last.as_ref());
    drop(b);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mounted_signs_accept_dye_and_wax_while_donor_signs_stay_unchanged() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let target = tempfile::tempdir()?;
    let pos @ [x, y, z] = [-6, 64, 8];
    let region = farming::java_gameplay_fixture(root.path(), |chunk| {
        let state = BlockState::new("minecraft:oak_sign")
            .with_property("rotation", "0")
            .with_property("waterlogged", "false");
        chunk.set_block(x, y, z, state).map_err(io::Error::other)?;
        let mut sign = Sign::default();
        sign.front.lines[0] = "Mounted sign".into();
        chunk.set_sign(x, y, z, &sign)
    })?;
    let original = std::fs::read(&region)?;
    let copy = target.path().join("copy");
    crate::level::copy_world(root.path(), &copy)?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    for mounted in [false, true] {
        let (mut world, executor) = if mounted {
            World::open_java(crate::level::MountedJava::primary(root.path())?, &settings)?
        } else {
            World::open(&copy, settings.rate)?
        };
        world.registry = Some(registry.clone());
        let roster = Roster::default();
        world.effects.attach(roster.entities())?;
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    id: [7; 16],
                    name: "SignTest".into(),
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        slot.stage(
            world.spawn(),
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        slot.set_mob_active(true);
        let (view, _) = world.watch(world.spawn().chunk())?;
        assert_eq!(
            world.apply_sign(&view, pos, true, &slot, SignAction::Dye("red".into()))?,
            mounted
        );
        assert_eq!(
            world.apply_sign(&view, pos, true, &slot, SignAction::Wax)?,
            mounted
        );
        let (_, sign) = world.sign_in_view(&view, pos).unwrap();
        assert_eq!(sign.front.color, if mounted { "red" } else { "black" });
        assert_eq!(sign.front.lines[0], "Mounted sign");
        assert_eq!(sign.waxed, mounted);
        if mounted {
            world.save_chunks()?;
        } else {
            assert_eq!(std::fs::read(&region)?, original);
        }
        drop(view);
        drop(slot);
        executor.shutdown().unwrap();
    }
    let saved = crate::storage::RegionFile::open(region.parent().unwrap(), key(pos).into())?
        .read_chunk(key(pos))?
        .unwrap()
        .sign(x, y, z)?;
    assert!(saved.waxed);
    assert_eq!(saved.front.color, "red");
    Ok(())
}
