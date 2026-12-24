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
        let (id, uuid) = (slot.id, slot.profile_id);
        let power = self.circuit.clone();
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
                if let Some(power) = power.get() {
                    power.block_event(chunks, pos, "minecraft:block_change", uuid, &expected);
                }
            }
            Ok(())
        })
    }
}

#[test]
fn lane_b_block_entity_interactions_emit_committed_vibrations() -> io::Result<()> {
    let (send, received) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        game_events: Some(Arc::new(move |event| {
            if event.name == "minecraft:block_change" && !event.listener {
                let player = match event.source {
                    Some(events::PlateEntity::Player(id)) => Some(id),
                    _ => None,
                };
                send.send((event.pos, player)).unwrap();
            }
            Some(event.radius)
        })),
        ..PlaySettings::default()
    };
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let profile = Profile {
        name: "Potter".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(CENTER)?;
    let pos = [40, 65, 40];
    let pot = BlockState::new(ID);
    assert!(world.set_block(&view, pos, pot.clone())?);
    slot.move_to(CENTER)?;
    slot.stage(
        roster::Pose {
            pos: [40.5, 65.0, 39.5],
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    assert_eq!(
        world.use_pot(&view, &slot, pos, &pot, Some(Item::new("stone", 1)?), true)?,
        Some(true)
    );
    assert_eq!(
        world.use_pot(&view, &slot, pos, &pot, None, false)?,
        Some(false)
    );
    assert_eq!(
        world.use_pot(&view, &slot, pos, &pot, None, true)?,
        Some(false)
    );
    let shelf = [41, 65, 40];
    let empty = crate::chunk::Shelf::default().state("north");
    assert!(world.set_block(&view, shelf, empty.clone())?);
    let book = Item::new("minecraft:book", 1)?;
    assert!(world.change_shelf(
        &view,
        &slot,
        shelf,
        &empty,
        0,
        bookshelf::ShelfAction::Insert(book.clone()),
    )?);
    let occupied = view.block(shelf).unwrap();
    assert!(world.change_shelf(
        &view,
        &slot,
        shelf,
        &occupied,
        0,
        bookshelf::ShelfAction::Take {
            book,
            overflow: None
        },
    )?);

    let lectern @ [lx, ly, lz] = [40, 65, 41];
    let block = BlockState::new("minecraft:lectern")
        .with_property("facing", "north")
        .with_property("powered", "false")
        .with_property("has_book", "false");
    assert!(world.set_block(&view, lectern, block)?);
    let mut book = Item::new("minecraft:writable_book", 1)?;
    book.set_writable_book(&crate::books::Writable {
        pages: vec![
            crate::books::Text::plain("First"),
            crate::books::Text::plain("Second"),
        ],
    })?;
    assert!(world.insert_lectern_book(&view, lectern, &slot, &book)?);
    let book = view.chunk(CENTER).unwrap().lectern(lx, ly, lz, &registry)?;
    let turned = world
        .lectern_button(&view, lectern, &slot, &book, 2, None)?
        .unwrap();
    assert!(
        world
            .lectern_button(&view, lectern, &slot, &turned, 3, None)?
            .is_some()
    );

    let anchor = [42, 65, 40];
    let uncharged = BlockState::new("minecraft:respawn_anchor");
    assert!(world.set_block(&view, anchor, uncharged.clone())?);
    assert!(world.charge_anchor(&view, anchor, &slot, &uncharged)?);
    assert!(!world.charge_anchor(&view, anchor, &slot, &uncharged)?);
    world.call(CENTER, |_| ())?;
    let player = Some(slot.id);
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [
            (pos, player),
            (pos, player),
            (shelf, None),
            (shelf, None),
            (shelf, player),
            (lectern, player),
            (lectern, None),
            (anchor, player),
        ]
    );
    executor.shutdown().unwrap();
    Ok(())
}
