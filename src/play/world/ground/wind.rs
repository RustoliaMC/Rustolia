//! Wind Charged uses the dying mob as explosion source. With TRIGGER_BLOCK,
//! ItemEntity.ignoreExplosion defers to mobGriefing, but XP orbs do not.
use super::*;
use crate::registry::CollisionBox;

impl Ground {
    pub(in crate::play::world) fn wind_charged(
        &self,
        gust: &Gust<'_>,
        chunks: &Chunks,
        live: &TickWorld,
        mob_griefing: bool,
    ) {
        self.blast_scaled(gust, chunks, live, mob_griefing, None, 1.);
    }

    pub(in crate::play::world) fn blast(
        &self,
        gust: &Gust<'_>,
        chunks: &Chunks,
        live: &TickWorld,
        affect_items: bool,
        cause: &'static str,
    ) {
        self.blast_scaled(gust, chunks, live, affect_items, Some(cause), 1.);
    }

    pub(in crate::play::world) fn wind_projectile(
        &self,
        gust: &Gust<'_>,
        chunks: &Chunks,
        live: &TickWorld,
        strength: f64,
    ) {
        self.blast_scaled(gust, chunks, live, false, None, strength);
    }

    fn blast_scaled(
        &self,
        gust: &Gust<'_>,
        chunks: &Chunks,
        live: &TickWorld,
        affect_items: bool,
        cause: Option<&'static str>,
        strength: f64,
    ) {
        let [x, _, z] = gust.center;
        let range = f64::from(gust.radius) * 2.;
        let cells =
            |c: f64| (((c - range).floor() as i32) >> 4)..=(((c + range).floor() as i32) >> 4);
        let apply = |cell| {
            if chunks.contains_key(&cell) && live.owns(cell) && gust.loaded(cell) {
                if let Some(cause) = cause {
                    self.impact_cell(
                        cell,
                        affect_items,
                        Some((chunks, cause)),
                        None,
                        gust.excluded,
                        |pos, eye, bounds| gust.impact(pos, eye, bounds, 1.),
                    );
                } else {
                    self.push_cell(cell, affect_items, |pos, eye, bounds| {
                        gust.scaled_impulse(pos, eye, bounds, strength)
                            .map(|push| (0., push))
                    });
                }
            }
        };
        if gust.radius > crate::play::world::farming::blast::MAX_RADIUS {
            gust.loaded_columns().into_iter().for_each(apply);
        } else {
            for z in cells(z) {
                for x in cells(x) {
                    apply(ChunkPos::new(x, z));
                }
            }
        }
    }

    // Bundles and block items call ItemUtils.onContainerDestroyed for
    // lethal damage only. Stage the direct entries as fresh ItemEntities
    // at the exact position of the container, with no pickup delay.
    pub(super) fn spill_container(
        &self,
        source: &GroundItem,
        terminal: &GroundItem,
        chunks: Option<&Chunks>,
    ) -> io::Result<Vec<GroundItem>> {
        let item = source
            .item()
            .ok_or_else(|| invalid("missing destroyed container"))?;
        let contents = if item.has_container() {
            let size = item
                .container_capacity()
                .ok_or_else(|| invalid("unsupported destroyed container"))?;
            item.placed_contents(size)?.into_iter().flatten().collect()
        } else {
            item.bundle_contents()
                .ok_or_else(|| invalid("invalid destroyed bundle"))?
        };
        let mut batch = contents
            .into_iter()
            .map(|stack| {
                // Source::Mob uses the same ItemEntity constructor as a spill.
                let mut drop = self.spawn(Source::Mob(terminal.pos()), stack)?;
                drop.set_pickup_delay(0);
                Ok(drop)
            })
            .collect::<io::Result<Vec<_>>>()?;
        // ItemUtils.onContainerDestroyed sends one event per direct entry.
        // A veto omits just that drop. Allocate the full batch first.
        if !batch.is_empty()
            && let Some(chunks) = chunks
            && let Some(simulation) = self.simulation.upgrade()
            && let Some(sim) = simulation.get()
            && let Some(handler) = &sim.ground_damage_events
        {
            let mut empty = item.clone();
            if empty.is_bundle() {
                empty.toggle_bundle_selection(-1);
                empty.set_bundle_contents(&[], false)?;
            } else {
                empty.set_container_items(&[])?;
            }
            let item = terminal.destroyed_container(empty);
            let owner = sim
                .owner
                .upgrade()
                .filter(|owner| owner.owns(item.chunk()))
                .ok_or_else(|| invalid("unowned destroyed item"))?;
            let chunk = chunks
                .get(&item.chunk())
                .ok_or_else(|| invalid("missing destroyed item chunk"))?
                .chunk
                .read()
                .unwrap()
                .clone();
            batch.retain(|drop| {
                handler(GroundDamageEvent {
                    item: item.clone(),
                    action: 3,
                    drop: Some(drop.clone()),
                    cause: "minecraft:generic",
                    damage: 0.,
                    pos: None,
                    owner: owner.clone(),
                    chunk: chunk.clone(),
                })
                .is_some()
            });
        }
        Ok(batch)
    }

    fn push_cell(
        &self,
        cell: ChunkPos,
        affect_items: bool,
        impulse: impl Fn([f64; 3], [f64; 3], CollisionBox) -> Option<(f32, [f64; 3])>,
    ) {
        self.impact_cell(cell, affect_items, None, None, None, impulse)
    }

    /// LightningBolt.thunderHit does five points of damage and no push.
    /// Not a mob or an explosion, so mobGriefing, explosion resistance
    /// (including the Nether Star) and fire immunity do not apply.
    pub(in crate::play::world) fn lightning(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        bounds: CollisionBox,
        approve: impl Fn(&Loaded, &GroundItem) -> bool,
    ) {
        // Include entities straddling a chunk boundary with their center
        // just outside the strike box. The largest radius here is 1/4.
        let axis = |i: usize| {
            (((bounds.min[i] - 0.25).floor() as i32) >> 4)
                ..=(((bounds.max[i] + 0.25).floor() as i32) >> 4)
        };
        for z in axis(2) {
            for x in axis(0) {
                let key = ChunkPos::new(x, z);
                let Some(loaded) = chunks
                    .get(&key)
                    .filter(|c| live.owns(key) && c.editable && !c.copied)
                else {
                    continue;
                };
                self.impact_cell(
                    key,
                    !self.drop_rules().lightning_immune,
                    Some((chunks, "minecraft:lightning_bolt")),
                    Some(&|item| item.can_be_struck(&self.drop_rules()) && approve(loaded, item)),
                    None,
                    |_, _, body| bounds.intersects_entity(&body).then_some((5., [0.; 3])),
                );
            }
        }
    }

    fn impact_cell(
        &self,
        cell: ChunkPos,
        affect_items: bool,
        contact: Option<(&Chunks, &'static str)>,
        lightning: Option<&dyn Fn(&GroundItem) -> bool>,
        excluded: Option<(i32, [u8; 16])>,
        impulse: impl Fn([f64; 3], [f64; 3], CollisionBox) -> Option<(f32, [f64; 3])>,
    ) {
        // Only the owner writes this cell. Take immutable snapshots before
        // doing exposure ray casts so readers never wait for the geometry.
        let (mut items, mut orbs) = {
            let state = self.state.lock().unwrap();
            let items = if affect_items {
                state.items.get(&cell).cloned()
            } else {
                None
            };
            (items, state.orbs.get(&cell).cloned())
        };
        let mut removed = Vec::new();
        let mut spills = Vec::new();
        let mut changed_items = false;
        let mut changed_orbs = false;
        if let Some(list) = items.as_mut() {
            for i in 0..list.len() {
                if excluded == Some((list[i].id(), list[i].uuid())) {
                    continue;
                }
                let pos = list[i].pos();
                let mut eye = pos;
                eye[1] += f64::from(0.2125_f32);
                if let Some((damage, push)) = impulse(pos, eye, list[i].bounds()) {
                    let entity = &mut Arc::make_mut(list)[i];
                    let container = (damage > 0.
                        && entity.item().is_some_and(|i| i.spills_contents()))
                    .then(|| entity.clone());
                    if let Some(approve) = lightning {
                        if !approve(entity) {
                            continue;
                        }
                        entity.lightning();
                    } else {
                        let cause = contact.map_or("minecraft:explosion", |(_, cause)| cause);
                        entity.explosion(cause, damage, push, self.drop_rules().explosion_immune);
                    }
                    if entity.is_removed() {
                        if let Some(old) = container {
                            let Ok(contents) = self.spill_container(
                                &old,
                                entity,
                                contact.map(|(chunks, _)| chunks),
                            ) else {
                                // Never lose a partial batch if entity ID
                                // allocation or random UUID generation failed.
                                *entity = old;
                                continue;
                            };
                            spills.push((entity.id(), contents));
                        }
                        removed.push(entity.id());
                    }
                    changed_items = true;
                }
            }
        }
        if let Some(list) = orbs.as_mut() {
            for i in 0..list.len() {
                if excluded == Some((list[i].id(), list[i].uuid())) {
                    continue;
                }
                let pos = list[i].pos();
                let mut eye = pos;
                eye[1] += f64::from(0.5_f32 * 0.85);
                if let Some((damage, push)) = impulse(pos, eye, list[i].bounds()) {
                    let entity = &mut Arc::make_mut(list)[i];
                    if lightning.is_some() {
                        entity.lightning();
                    } else {
                        entity.explosion(damage, push, self.orb_rules().explosion_immune);
                    }
                    if entity.is_removed() {
                        removed.push(entity.id());
                    }
                    changed_orbs = true;
                }
            }
        }
        if changed_items || changed_orbs {
            let mut state = self.state.lock().unwrap();
            let mut spills = spills.into_iter().peekable();
            for &id in &removed {
                // Java adds the contents before discarding the container.
                // Only the original list saw this blast. Publish the entire
                // replacement and its Moonrise order in the same commit.
                if let Some((_, drops)) = spills.next_if(|(source, _)| *source == id) {
                    let list = Arc::make_mut(items.as_mut().expect("destroyed bundle"));
                    for mut drop in drops {
                        drop.pickup_order = state.slices.enter(drop.id(), cell);
                        list.push(drop);
                    }
                }
                state.slices.remove(id);
            }
            if let Some(mut list) = items.filter(|_| changed_items) {
                if !removed.is_empty() {
                    Arc::make_mut(&mut list).retain(|entity| !entity.is_removed());
                }
                if list.is_empty() {
                    state.items.remove(&cell);
                } else {
                    state.items.insert(cell, list);
                }
            }
            if let Some(mut list) = orbs.filter(|_| changed_orbs) {
                if !removed.is_empty() {
                    Arc::make_mut(&mut list).retain(|entity| !entity.is_removed());
                }
                if list.is_empty() {
                    state.orbs.remove(&cell);
                } else {
                    state.orbs.insert(cell, list);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn wind_charged_pushes_orbs_even_when_drops_ignore_explosions() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let ground = Ground::new(dir.path(), registry, Default::default(), Default::default());
    let pos = [40., 64., 40.];
    let motion = [-0.25, 0., 0.];
    let item = ground.id()?;
    let orb = ground.id()?;
    {
        let mut state = ground.state.lock().unwrap();
        state.add_item(GroundItem::new(
            item,
            [1; 16],
            Item::new("stone", 1)?,
            pos,
            motion,
            &ground.registry,
        )?);
        state.add_orb(Orb::new(orb, [2; 16], 3, pos, motion)?);
    }
    let push = |feet, eye: [f64; 3], body: CollisionBox| {
        assert_eq!(feet, pos);
        let height = (body.max[1] - body.min[1]) as f32;
        assert_eq!(eye[1], pos[1] + f64::from(height * 0.85));
        assert!(ground.state.try_lock().is_ok());
        Some((0., [0.5, 0.125, 0.]))
    };
    ground.push_cell(CENTER, false, push);
    let first = ground.snapshot(CENTER, 0);
    assert_eq!(first.items[&item].motion(), motion);
    assert_eq!(first.orbs[&orb].motion(), [0.25, 0.125, 0.]);
    ground.push_cell(CENTER, true, push);
    let next = ground.snapshot(CENTER, 0);
    assert_eq!(next.items[&item].motion(), [0.25, 0.125, 0.]);
    assert_eq!(next.orbs[&orb].motion(), [0.75, 0.25, 0.]);
    assert_eq!(next.items[&item].tracking_pose().hints.syncs, 1);
    assert_eq!(next.orbs[&orb].tracking_pose().hints.syncs, 2);
    assert_eq!(
        next.items[&item].pickup_order,
        first.items[&item].pickup_order
    );
    assert_eq!(next.orbs[&orb].pos(), pos);
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn anchor_blast_damage_respects_item_and_orb_immunity_without_blocking_impulse() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut ground = Ground::new(dir.path(), registry, Default::default(), Default::default());
    let pos = [40., 64., 40.];
    let (drop, star, orb) = (ground.id()?, ground.id()?, ground.id()?);
    {
        let mut state = ground.state.lock().unwrap();
        for (id, name) in [(drop, "stone"), (star, "nether_star")] {
            state.add_item(GroundItem::new(
                id,
                i128::from(id).to_be_bytes(),
                Item::new(name, 1)?,
                pos,
                [0.; 3],
                &ground.registry,
            )?);
        }
        state.add_orb(Orb::new(orb, [3; 16], 3, pos, [0.; 3])?);
    }
    ground.push_cell(CENTER, true, |_, _, _| Some((1.25, [0.25, 0., 0.])));
    let first = ground.snapshot(CENTER, 0);
    let health = |nbt: nbt::Compound| nbt.get("Health").cloned();
    assert_eq!(health(first.items[&drop].to_nbt()?), Some(Tag::Short(3)));
    assert_eq!(health(first.items[&star].to_nbt()?), Some(Tag::Short(5)));
    assert_eq!(health(first.orbs[&orb].to_nbt()?), Some(Tag::Short(3)));
    let hit = |_, _, _| Some((4., [0.25, 0., 0.]));
    ground.settings.explosion_immune = true;
    ground.push_cell(CENTER, true, hit);
    let next = ground.snapshot(CENTER, 0);
    assert_eq!(next.items[&drop].motion(), [0.5, 0., 0.]);
    assert!(next.orbs.is_empty());
    let mut restored = first.orbs[&orb].to_nbt()?;
    restored.insert("Health", Tag::Short(2));
    ground
        .state
        .lock()
        .unwrap()
        .add_orb(Orb::from_nbt(orb, &restored)?);
    ground.orb_settings.explosion_immune = true;
    ground.settings.explosion_immune = false;
    ground.push_cell(CENTER, true, hit);
    let last = ground.snapshot(CENTER, 0);
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.items[&star].motion(), [0.75, 0., 0.]);
    assert_eq!(health(last.orbs[&orb].to_nbt()?), Some(Tag::Short(2)));
    assert_eq!(last.orbs[&orb].motion(), [0.5, 0., 0.]);
    assert!(last.collected.is_empty());
    Ok(())
}
