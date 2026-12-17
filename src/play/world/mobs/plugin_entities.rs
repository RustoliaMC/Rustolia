use super::*;
use crate::mobs::Leash;
use crate::player_data::Item;

pub(in crate::play::world) enum Group {
    Mob,
    Stand,
    Boat,
    Shot,
    Lightning,
}

fn locate<T>(groups: &HashMap<ChunkPos, T>, matches: impl Fn(&T) -> bool) -> Option<ChunkPos> {
    groups
        .iter()
        .find_map(|(&key, group)| matches(group).then_some(key))
}

fn discard<T>(group: &mut Vec<T>, matches: impl Fn(&T) -> bool) -> Option<T> {
    let index = group.iter().position(matches)?;
    Some(group.remove(index))
}

fn relocate<T: Default, E>(
    groups: &mut HashMap<ChunkPos, T>,
    source: ChunkPos,
    target: ChunkPos,
    entries: impl Fn(&mut T) -> &mut Vec<E>,
    mut move_entity: impl FnMut(&mut E) -> bool,
) -> bool {
    let Some(group) = groups.get_mut(&source).map(&entries) else {
        return false;
    };
    let Some(index) = group.iter_mut().position(&mut move_entity) else {
        return false;
    };
    if source != target {
        let entity = group.remove(index);
        if group.is_empty() {
            groups.remove(&source);
        }
        entries(groups.entry(target).or_default()).push(entity);
    }
    true
}

impl Simulation {
    pub(in crate::play::world) fn plugin_persistent_data(
        &self,
        live: &TickWorld,
        id: i32,
        replacement: Option<crate::nbt::Compound>,
    ) -> Result<crate::nbt::Compound, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let writing = replacement.is_some();
        let apply = |key, data: &mut crate::auxiliary::PersistentData| {
            if let Some(replacement) = replacement {
                if !live.owns(key) {
                    return Err(WrongOwner);
                }
                data.replace(replacement);
                Ok(crate::nbt::Compound::new())
            } else {
                Ok(data.snapshot())
            }
        };
        // A synchronous event may already hold a simulation lock.
        if let Ok(mut state) = self.state.try_lock() {
            for (&key, group) in &mut state.by_chunk {
                if let Some(index) = group.iter().position(|mob| mob.id == id && mob.health > 0.) {
                    if !writing {
                        return Ok(group[index].persistent_data.snapshot());
                    }
                    if !live.owns(key) {
                        return Err(WrongOwner);
                    }
                    return apply(key, &mut Arc::make_mut(group)[index].persistent_data);
                }
            }
        }
        if let Ok(mut stands) = self.stands.try_lock() {
            for (&key, group) in &mut *stands {
                if let Some(stand) = group
                    .iter_mut()
                    .find(|stand| stand.id == id && stand.health > 0.)
                {
                    return apply(key, &mut stand.persistent_data);
                }
            }
        }
        if let Ok(mut boats) = self.boats.try_lock() {
            for (&key, group) in &mut *boats {
                if let Some(boat) = group.iter_mut().find(|boat| boat.id == id) {
                    return apply(key, &mut boat.persistent_data);
                }
            }
        }
        Err(Unavailable)
    }

    pub(in crate::play::world) fn plugin_entity(&self, id: i32) -> Option<(ChunkPos, Group)> {
        // Release each group lock before checking chunk ownership or locking
        // another group. Mutation later rechecks the ID in the owned column.
        let mob = locate(&self.state.lock().unwrap().by_chunk, |group| {
            group.iter().any(|mob| mob.id == id)
        });
        if let Some(key) = mob {
            return Some((key, Group::Mob));
        }
        let stand = locate(&self.stands.lock().unwrap(), |group| {
            group.iter().any(|stand| stand.id == id)
        });
        if let Some(key) = stand {
            return Some((key, Group::Stand));
        }
        let boat = locate(&self.boats.lock().unwrap(), |group| {
            group.iter().any(|boat| boat.id == id)
        });
        if let Some(key) = boat {
            return Some((key, Group::Boat));
        }
        if let Some(key) = locate(&self.shots.lock().unwrap(), |group| {
            group.iter().any(|flight| flight.shot.id == id)
        }) {
            return Some((key, Group::Shot));
        }
        self.lightning
            .lock()
            .unwrap()
            .iter()
            .find(|bolt| bolt.source.0 == id && bolt.cell.strong_count() != 0)
            .map(|bolt| (bolt.source.2.chunk(), Group::Lightning))
    }

    pub(in crate::play::world) fn plugin_views(&self, id: i32, views: &mut Vec<PluginEntityView>) {
        let wanted = |entity_id| id == 0 || id == entity_id;
        let mobs: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .by_chunk
            .values()
            .cloned()
            .collect();
        let mut knots = HashMap::new();
        for mob in mobs
            .iter()
            .flat_map(|group| group.iter())
            .filter(|mob| mob.health > 0.)
        {
            if let Some(knot) = mob.leash.and_then(Leash::knot)
                && wanted(knot.entity)
            {
                knots.insert(knot.entity, knot);
            }
            if !wanted(mob.id) {
                continue;
            }
            let mut view =
                PluginEntityView::new(mob.id, mob.uuid, mob.kind.id(), mob.pose, mob.dimensions());
            view.name.clone_from(&mob.custom_name);
            view.flags = metadata_flags(
                mob.name_visible,
                mob.glowing_tag || mob.effects.get(crate::effects::Kind::Glowing).is_some(),
                mob.silent,
                mob.invulnerable,
            );
            view.health = Some(mob.health);
            view.max_health = Some((
                mob.max_health(),
                mob.attributes.base(
                    crate::attributes::Key::MaxHealth,
                    f64::from(mob.base_health()),
                ),
            ));
            views.push(view);
        }
        for stand in self
            .stands
            .lock()
            .unwrap()
            .values()
            .flatten()
            .filter(|stand| wanted(stand.id) && stand.health > 0.)
        {
            let mut view =
                PluginEntityView::new(stand.id, stand.uuid, armor_stands::ID, stand.pose, [0.; 2]);
            view.bounds = stand.body();
            view.name.clone_from(&stand.name);
            view.flags = metadata_flags(
                stand.appearance.name_visible,
                stand.glowing,
                stand.silent,
                stand.invulnerable,
            );
            view.health = Some(stand.health);
            views.push(view);
        }
        for boat in self.boats.lock().unwrap().values().flatten() {
            if let Some(knot) = boat.leash.and_then(Leash::knot)
                && wanted(knot.entity)
            {
                knots.insert(knot.entity, knot);
            }
            if !wanted(boat.id) {
                continue;
            }
            let mut view = PluginEntityView::new(boat.id, boat.uuid, boat.kind, boat.pose, [0.; 2]);
            view.bounds = boat.body();
            view.name = boat.name.as_deref().map(str::to_owned);
            view.flags = u8::from(boat.name_visible);
            views.push(view);
        }
        for shot in self
            .shots
            .lock()
            .unwrap()
            .values()
            .flat_map(|group| group.iter())
            .map(|flight| &flight.shot)
            .filter(|shot| wanted(shot.id) && shot.hit.is_none())
        {
            views.push(PluginEntityView::new(
                shot.id,
                shot.uuid,
                shot.kind.id(),
                shot.pose,
                [0.25; 2],
            ));
        }
        for bolt in self
            .lightning
            .lock()
            .unwrap()
            .iter()
            .filter(|bolt| wanted(bolt.source.0) && bolt.cell.strong_count() != 0)
        {
            let (id, uuid, pose) = bolt.source;
            let mut view =
                PluginEntityView::new(id, uuid, "minecraft:lightning_bolt", pose, [0.; 2]);
            view.flags = u8::from(bolt.effect_only) << 4;
            views.push(view);
        }
        for knot in knots.into_values() {
            let target = knot.target();
            let pose = EntityPose {
                pos: target.pos,
                ..Default::default()
            };
            let mut view = PluginEntityView::new(
                knot.entity,
                knot.uuid,
                "minecraft:leash_knot",
                pose,
                [0.; 2],
            );
            view.bounds = target.body;
            views.push(view);
        }
        self.plugin_fishing_views(id, views);
        self.plugin_other_views(id, views);
    }

    fn plugin_other_views(&self, id: i32, views: &mut Vec<PluginEntityView>) {
        let wanted = |entity_id| id == 0 || id == entity_id;
        let mut add = |entity, uuid, kind, pose, size| {
            if wanted(entity) {
                views.push(PluginEntityView::new(entity, uuid, kind, pose, size));
            }
        };
        for frame in self.frames.lock().unwrap().values().flatten() {
            add(frame.id, frame.uuid, frame.kind(), frame.pose(), [0.5; 2]);
        }
        for painting in self.paintings.lock().unwrap().values() {
            add(
                painting.id,
                painting.uuid,
                "minecraft:painting",
                painting.pose,
                [1.; 2],
            );
        }
        for cushion in self.cushions.lock().unwrap().values() {
            add(
                cushion.id,
                cushion.uuid,
                "minecraft:cushion",
                cushion.pose,
                [0.75, 0.25],
            );
        }
        for crystal in self.all_crystals() {
            add(
                crystal.id,
                crystal.uuid,
                "minecraft:end_crystal",
                crystal.pose,
                [2.; 2],
            );
        }
        for tnt in self.tnt.lock().unwrap().values().flatten() {
            add(tnt.id, tnt.uuid, "minecraft:tnt", tnt.pose, [0.98; 2]);
        }
        for bullet in self.bullets.lock().unwrap().values().flatten() {
            add(
                bullet.id,
                bullet.uuid,
                "minecraft:shulker_bullet",
                bullet.pose,
                [0.3125; 2],
            );
        }
        for fang in self.fangs.lock().unwrap().iter() {
            add(
                fang.id,
                fang.uuid,
                "minecraft:evoker_fangs",
                fang.pose,
                [0.5, 0.8],
            );
        }
        for fall in self
            .falls
            .lock()
            .unwrap()
            .values()
            .flat_map(|group| group.iter())
        {
            add(
                fall.id,
                fall.uuid,
                "minecraft:falling_block",
                fall.pose,
                [0.98; 2],
            );
        }
        for eye in self
            .eyes
            .lock()
            .unwrap()
            .values()
            .flat_map(|group| group.iter())
        {
            add(
                eye.id,
                eye.uuid,
                "minecraft:eye_of_ender",
                eye.pose,
                [0.25; 2],
            );
        }
        for spawner in self.ominous.lock().unwrap().iter() {
            add(
                spawner.id,
                spawner.uuid,
                "minecraft:ominous_item_spawner",
                spawner.pose,
                [0.25; 2],
            );
        }
        if let Some(dragon) = self
            .gateway_world
            .get()
            .and_then(Weak::upgrade)
            .and_then(|world| world.dragon())
            .filter(|dragon| wanted(dragon.id) && dragon.health > 0.)
        {
            let mut view = PluginEntityView::new(
                dragon.id,
                dragon.uuid,
                "minecraft:ender_dragon",
                dragon.pose,
                [16., 8.],
            );
            view.health = Some(dragon.health);
            views.push(view);
        }
        for cloud in self
            .clouds
            .lock()
            .unwrap()
            .values()
            .flat_map(|group| group.iter())
            .filter(|cloud| wanted(cloud.id))
        {
            let pose = EntityPose {
                pos: cloud.pos,
                ..Default::default()
            };
            let mut view = PluginEntityView::new(
                cloud.id,
                cloud.uuid,
                "minecraft:area_effect_cloud",
                pose,
                [0.; 2],
            );
            view.bounds = cloud.body();
            views.push(view);
        }
    }

    pub(in crate::play::world) fn plugin_discard(
        &self,
        key: ChunkPos,
        group: Group,
        id: i32,
    ) -> bool {
        match group {
            Group::Mob => {
                let mut state = self.state.lock().unwrap();
                let Some(mobs) = state.by_chunk.get_mut(&key) else {
                    return false;
                };
                let Some(mut mob) = discard(Arc::make_mut(mobs), |mob| mob.id == id) else {
                    return false;
                };
                if mobs.is_empty() {
                    state.by_chunk.remove(&key);
                }
                state
                    .waypoints
                    .changed(mob.attributes.has(crate::attributes::Key::Transmit));
                if let Some(copper) = &mut mob.copper {
                    copper.stop();
                }
                true
            }
            Group::Stand => self
                .stands
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|stands| discard(stands, |stand| stand.id == id))
                .is_some(),
            Group::Boat => self
                .boats
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|boats| discard(boats, |boat| boat.id == id))
                .is_some(),
            Group::Lightning => discard(&mut self.lightning.lock().unwrap(), |bolt| {
                bolt.source.0 == id && bolt.source.2.chunk() == key
            })
            .is_some(),
            Group::Shot => self
                .shots
                .lock()
                .unwrap()
                .get_mut(&key)
                .and_then(|shots| discard(Arc::make_mut(shots), |flight| flight.shot.id == id))
                .is_some(),
        }
    }
}

fn metadata_flags(visible: bool, glowing: bool, silent: bool, invulnerable: bool) -> u8 {
    u8::from(visible)
        | (u8::from(glowing) << 1)
        | (u8::from(silent) << 2)
        | (u8::from(invulnerable) << 3)
}

impl WorldAccess {
    pub fn plugin_check_entity_owner(&self, id: i32) -> Result<bool, PluginBlockError> {
        let mobs = self.mobs.upgrade().ok_or(PluginBlockError::Unavailable)?;
        let sim = mobs.get().ok_or(PluginBlockError::Unavailable)?;
        let Some((key, _)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.check_plugin_entity_owner(key, id)?;
        Ok(true)
    }

    pub fn plugin_teleport_entity(
        &self,
        id: i32,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if id <= 0 || !game::allowed(pos) || !yaw.is_finite() || !pitch.is_finite() {
            return Err(Unavailable);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((source, group)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        let location = EntityPose {
            pos,
            rotation: [yaw, pitch],
            ..EntityPose::default()
        };
        let target = location.chunk();
        self.with_plugin_entity_column(source, id, |chunks| {
            if !self.is_chunk_loaded(target.x, target.z) {
                return Ok(false);
            }
            if !self.live.owns(target) {
                return Err(WrongOwner);
            }
            if !self.live.owns_full_columns(std::iter::once(target))
                || !chunks.get(&target).is_some_and(|chunk| {
                    chunk.editable && !chunk.copied && chunk.writing.strong_count() == 0
                })
            {
                return Ok(false);
            }
            let move_pose = |pose: &mut EntityPose| {
                pose.pos = pos;
                pose.rotation = [yaw, pitch];
                pose.motion = [0.; 3];
                pose.grounded = false;
            };
            Ok(match group {
                Group::Mob => {
                    let mut state = sim.state.lock().unwrap();
                    let mut transmitter = false;
                    let moved =
                        relocate(&mut state.by_chunk, source, target, Arc::make_mut, |mob| {
                            if mob.id != id
                                || mob.health <= 0.
                                || mob.brain.cart.is_some()
                                || mob.brain.mob_mount.is_some()
                                || mob.rider_ids().iter().any(Option::is_some)
                            {
                                return false;
                            }
                            move_pose(&mut mob.pose);
                            mob.brain.head_yaw = yaw;
                            mob.fall_distance = 0.;
                            mob.plugin_teleports = mob.plugin_teleports.wrapping_add(1);
                            transmitter = mob.attributes.has(crate::attributes::Key::Transmit);
                            true
                        });
                    state.waypoints.changed(transmitter);
                    moved
                }
                Group::Stand => relocate(
                    &mut sim.stands.lock().unwrap(),
                    source,
                    target,
                    |v| v,
                    |stand| {
                        if stand.id != id || stand.health <= 0. {
                            return false;
                        }
                        move_pose(&mut stand.pose);
                        true
                    },
                ),
                Group::Boat => relocate(
                    &mut sim.boats.lock().unwrap(),
                    source,
                    target,
                    |v| v,
                    |boat| {
                        if boat.id != id || !boat.passengers().is_empty() {
                            return false;
                        }
                        move_pose(&mut boat.pose);
                        true
                    },
                ),
                _ => false,
            })
        })
    }

    pub fn plugin_get_mob_equipment(
        &self,
        id: i32,
        slot: usize,
    ) -> Result<Option<Item>, PluginBlockError> {
        use PluginBlockError::Unavailable;

        if slot >= 6 {
            return Err(Unavailable);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let (key, group) = sim.plugin_entity(id).ok_or(Unavailable)?;
        self.check_plugin_entity_owner(key, id)?;
        match group {
            Group::Mob => sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&key)
                .and_then(|mobs| mobs.iter().find(|mob| mob.id == id && mob.health > 0.))
                .map(|mob| mob.equipped_item(slot)),
            Group::Stand => sim
                .stands
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|stands| {
                    stands
                        .iter()
                        .find(|stand| stand.id == id && stand.health > 0.)
                })
                .map(|stand| stand.equipment[slot].clone()),
            _ => None,
        }
        .ok_or(Unavailable)
    }

    pub fn plugin_set_mob_equipment(
        &self,
        id: i32,
        slot: usize,
        item: Option<Item>,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::Unavailable;

        if slot >= 6 {
            return Err(Unavailable);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, group)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.with_plugin_entity_column(key, id, |_| {
            match group {
                Group::Mob => {
                    let mut state = sim.state.lock().unwrap();
                    let Some(mob) = state.by_chunk.get_mut(&key).and_then(|mobs| {
                        Arc::make_mut(mobs)
                            .iter_mut()
                            .find(|mob| mob.id == id && mob.health > 0.)
                    }) else {
                        return Ok(false);
                    };
                    mob.plugin_equipment.get_or_insert_with(Default::default)[slot] = Some(item);
                }
                Group::Stand => {
                    let mut stands = sim.stands.lock().unwrap();
                    let Some(stand) = stands.get_mut(&key).and_then(|stands| {
                        stands
                            .iter_mut()
                            .find(|stand| stand.id == id && stand.health > 0.)
                    }) else {
                        return Ok(false);
                    };
                    Arc::make_mut(&mut stand.equipment)[slot] = item;
                }
                _ => return Err(Unavailable),
            }
            Ok(true)
        })
    }

    pub fn plugin_check_mob_owner(&self, id: i32) -> Result<(), PluginBlockError> {
        self.with_plugin_mob(id, |_, _, _| Ok(()))
    }

    pub fn plugin_set_mob_health(&self, id: i32, health: f64) -> Result<(), PluginBlockError> {
        if !health.is_finite() || health < 0. {
            return Err(PluginBlockError::Unavailable);
        }
        self.edit_plugin_mob_health(id, health, None)
    }

    pub fn plugin_damage_mob(
        &self,
        id: i32,
        amount: f64,
        source: i32,
        player: Option<[u8; 16]>,
    ) -> Result<(), PluginBlockError> {
        if !amount.is_finite() || amount <= 0. || source < 0 {
            return Err(PluginBlockError::Unavailable);
        }
        self.edit_plugin_mob_health(id, amount, Some((source, player)))
    }

    fn with_plugin_mob<T>(
        &self,
        id: i32,
        apply: impl FnOnce(&Simulation, &Chunks, Impact) -> Result<T, PluginBlockError>,
    ) -> Result<T, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if id <= 0 {
            return Err(Unavailable);
        }
        if !TickWorld::is_worker() {
            return Err(WrongOwner);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, Group::Mob)) = sim.plugin_entity(id) else {
            return Err(Unavailable);
        };
        self.with_plugin_entity_column(key, id, |chunks| {
            let impact = sim
                .state
                .lock()
                .unwrap()
                .by_chunk
                .get(&key)
                .and_then(|group| {
                    group
                        .iter()
                        .enumerate()
                        .find(|(_, mob)| mob.id == id && mob.health > 0.)
                        .map(|(index, mob)| Impact {
                            pos: key,
                            index,
                            sequence: mob.damage_sequence,
                            mob: mob.clone(),
                        })
                })
                .ok_or(Unavailable)?;
            apply(sim, chunks, impact)
        })
    }

    fn edit_plugin_mob_health(
        &self,
        id: i32,
        value: f64,
        damage: Option<(i32, Option<[u8; 16]>)>,
    ) -> Result<(), PluginBlockError> {
        use PluginBlockError::Unavailable;

        self.with_plugin_mob(id, |sim, chunks, mut impact| {
            let mob = &mut impact.mob;
            if let Some((source, player)) = damage {
                mob.health = (f64::from(mob.health) - value).max(0.) as f32;
                mob.damage_sequence = mob.damage_sequence.wrapping_add(1);
                mob.hurt_ticks = 10;
                mob.attacker = (source > 0).then_some(source);
                mob.damage_projectile = None;
                mob.damage_type = if player.is_some() {
                    "minecraft:player_attack"
                } else if source > 0 {
                    "minecraft:mob_attack"
                } else {
                    "minecraft:generic"
                };
                if let Some(player) = player {
                    mob.credit_player_hit(player);
                }
            } else {
                if value > f64::from(mob.max_health()) {
                    return Err(Unavailable);
                }
                mob.health = value as f32;
                if mob.health <= 0. {
                    mob.damage_type = "minecraft:generic";
                    mob.attacker = None;
                    mob.damage_projectile = None;
                }
            }

            // Retain a lethal mob for the vanilla tracking death interval.
            // World API queries already omit it once health reaches zero.
            let ground = self.ground.upgrade();
            let _death = if mob.health <= 0. {
                let guard = sim.rewards.read().unwrap();
                let ground = ground
                    .as_ref()
                    .and_then(|ground| ground.get())
                    .ok_or(Unavailable)?;
                sim.loot(chunks, ground, std::iter::once(mob), true)
                    .map_err(|_| Unavailable)?;
                Some(guard)
            } else {
                None
            };
            sim.publish_witnessed(chunks, vec![impact], Vec::new());
            Ok(())
        })
    }

    /// Update the published entity. Connection trackers diff their metadata
    /// against this same state, including when viewers start tracking later.
    pub fn plugin_edit_entity(
        &self,
        id: i32,
        field: u8,
        name: Option<String>,
        value: bool,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !TickWorld::is_worker() {
            return Err(WrongOwner);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let Some((key, group)) = sim.plugin_entity(id) else {
            return Ok(false);
        };
        self.check_plugin_entity_owner(key, id)?;
        match group {
            Group::Mob => {
                let mut state = sim.state.lock().unwrap();
                let Some(mob) = state.by_chunk.get_mut(&key).and_then(|group| {
                    Arc::make_mut(group)
                        .iter_mut()
                        .find(|mob| mob.id == id && mob.health > 0.)
                }) else {
                    return Ok(false);
                };
                match field {
                    0 => mob.apply_custom_name(name),
                    1 => mob.name_visible = value,
                    2 => mob.glowing_tag = value,
                    3 => mob.silent = value,
                    4 => mob.invulnerable = value,
                    _ => return Err(Unavailable),
                }
            }
            Group::Stand => {
                let mut stands = sim.stands.lock().unwrap();
                let Some(stand) = stands.get_mut(&key).and_then(|group| {
                    group
                        .iter_mut()
                        .find(|stand| stand.id == id && stand.health > 0.)
                }) else {
                    return Ok(false);
                };
                match field {
                    0 => stand.name = name,
                    1 => stand.appearance.name_visible = value,
                    2 => stand.glowing = value,
                    3 => stand.silent = value,
                    4 => stand.invulnerable = value,
                    _ => return Err(Unavailable),
                }
            }
            Group::Boat => {
                let mut boats = sim.boats.lock().unwrap();
                let Some(boat) = boats
                    .get_mut(&key)
                    .and_then(|group| group.iter_mut().find(|boat| boat.id == id))
                else {
                    return Ok(false);
                };
                match field {
                    0 => boat.name = name.map(Arc::from),
                    1 => boat.name_visible = value,
                    _ => return Err(Unavailable),
                }
            }
            _ => return Err(Unavailable),
        }
        Ok(true)
    }
}

enum TransferEntity {
    Mob(Box<Mob>),
    Stand(Box<ArmorStand>),
    Boat(Box<Boat>),
}

impl TransferEntity {
    fn take(
        sim: &Simulation,
        key: ChunkPos,
        group: Group,
        id: i32,
        uuid: [u8; 16],
    ) -> Option<Self> {
        match group {
            Group::Mob => {
                let mut state = sim.state.lock().unwrap();
                let mobs = state.by_chunk.get_mut(&key)?;
                let mob = discard(Arc::make_mut(mobs), |mob| {
                    mob.id == id
                        && mob.uuid == uuid
                        && mob.health > 0.
                        && mob.leash.is_none()
                        && mob.brain.cart.is_none()
                        && mob.brain.mob_mount.is_none()
                        && mob.rider_ids().iter().all(Option::is_none)
                })?;
                if mobs.is_empty() {
                    state.by_chunk.remove(&key);
                }
                state
                    .waypoints
                    .changed(mob.attributes.has(crate::attributes::Key::Transmit));
                Some(Self::Mob(Box::new(mob)))
            }
            Group::Stand => {
                let mut stands = sim.stands.lock().unwrap();
                let stand = discard(stands.get_mut(&key)?, |stand| {
                    stand.id == id && stand.uuid == uuid && stand.health > 0.
                })?;
                Some(Self::Stand(Box::new(stand)))
            }
            Group::Boat => {
                let mut boats = sim.boats.lock().unwrap();
                let boat = discard(boats.get_mut(&key)?, |boat| {
                    boat.id == id
                        && boat.uuid == uuid
                        && boat.leash.is_none()
                        && boat.passengers().is_empty()
                })?;
                Some(Self::Boat(Box::new(boat)))
            }
            _ => None,
        }
    }

    fn move_to(
        &mut self,
        sim: &Simulation,
        new_id: Option<i32>,
        location: EntityPose,
    ) -> io::Result<()> {
        let pose = match self {
            Self::Mob(mob) => {
                if let Some(id) = new_id {
                    let mut restored = Mob::load(id, &mob.save())?;
                    restored.villager.set_dimension(sim.dimension)?;
                    restored.baby_speed = sim.baby_zombie_movement_modifier;
                    **mob = restored;
                }
                mob.brain.head_yaw = location.rotation[0];
                mob.brain.last_head_yaw = location.rotation[0];
                mob.fall_distance = 0.;
                mob.plugin_teleports = mob.plugin_teleports.wrapping_add(1);
                &mut mob.pose
            }
            Self::Stand(stand) => {
                if let Some(id) = new_id {
                    stand.id = id;
                }
                &mut stand.pose
            }
            Self::Boat(boat) => {
                if let Some(id) = new_id {
                    boat.id = id;
                }
                &mut boat.pose
            }
        };
        *pose = location;
        Ok(())
    }

    fn insert(self, sim: &Simulation) {
        match self {
            Self::Mob(mob) => sim.state.lock().unwrap().insert(*mob),
            Self::Stand(stand) => sim
                .stands
                .lock()
                .unwrap()
                .entry(stand.pose.chunk())
                .or_default()
                .push(*stand),
            Self::Boat(boat) => sim
                .boats
                .lock()
                .unwrap()
                .entry(boat.pose.chunk())
                .or_default()
                .push(*boat),
        }
    }
}

struct TransferTicket {
    live: Arc<TickWorld>,
    pos: ChunkPos,
    id: u32,
}

impl TransferTicket {
    fn acquire(world: &World, pos: ChunkPos) -> io::Result<Self> {
        let id = world.next.fetch_add(1, Ordering::Relaxed);
        if !world
            .live
            .add_ticket(pos, id, crate::ticket::FULL_CHUNK_LEVEL, 0)
            .map_err(io::Error::other)?
        {
            return Err(invalid("duplicate entity teleport ticket"));
        }
        Ok(Self {
            live: world.live.clone(),
            pos,
            id,
        })
    }
}

impl Drop for TransferTicket {
    fn drop(&mut self) {
        let _ = self
            .live
            .remove_ticket(self.pos, self.id, crate::ticket::FULL_CHUNK_LEVEL);
    }
}

#[derive(Clone, Copy)]
struct TransferRequest {
    id: i32,
    uuid: [u8; 16],
    location: EntityPose,
}

impl TransferRequest {
    fn run(
        self,
        source: &Arc<World>,
        destination: &World,
        checkpoints: &crate::play::checkpoint::Checkpoints,
    ) -> io::Result<i32> {
        use crate::queue::Priority;
        let Some(_departure) = source.mount.arrive() else {
            return Ok(0);
        };
        let Some(_arrival) = destination.mount.arrive() else {
            return Ok(0);
        };
        let from = source
            .mobs
            .get()
            .ok_or_else(|| invalid("missing source entities"))?;
        let to = destination
            .mobs
            .get()
            .ok_or_else(|| invalid("missing destination entities"))?;
        let target = self.location.chunk();
        let _target_ticket = TransferTicket::acquire(destination, target)?;
        let access = destination.access();
        if !access.is_chunk_loaded(target.x, target.z) {
            let (loaded, ready) = mpsc::sync_channel(1);
            access.load_chunk_async(target, true, true, move |success| {
                let _ = loaded.send(success);
            })?;
            if !ready.recv_timeout(Duration::from_secs(20)).unwrap_or(false) {
                return Ok(0);
            }
        }
        destination.retain_portal(target)?;
        let Some((origin, group)) = from.plugin_entity(self.id) else {
            return Ok(0);
        };
        let _source_ticket = TransferTicket::acquire(source, origin)?;
        let new_id = (source.dimension() != destination.dimension())
            .then(|| to.allocate())
            .transpose()?;
        let mode = RequestMode::FullColumn(Priority::Higher);
        let mut placed = 0;
        // The cross-world checkpoint must see the entity on exactly one side.
        // Neither owner waits for the other. The transfer worker coordinates
        // the two publications and restores the source on a failed arrival.
        checkpoints.try_transfer(|| {
            let held = Arc::new(Mutex::new(Some(None)));
            let outgoing = held.clone();
            let mobs = source.mobs.clone();
            let _ = source.dispatch(origin, mode, move |chunks| {
                let mut slot = outgoing.lock().unwrap();
                if let (Some(entry), Some(sim), true) =
                    (slot.as_mut(), mobs.get(), editable_column(chunks, origin))
                {
                    *entry = TransferEntity::take(sim, origin, group, self.id, self.uuid);
                }
            });
            {
                let mut slot = held.lock().unwrap();
                if slot.as_ref().is_none_or(Option::is_none) {
                    *slot = None;
                    return;
                }
            }
            let incoming = held.clone();
            let mobs = destination.mobs.clone();
            let published = Arc::new(AtomicBool::new(false));
            let did_publish = published.clone();
            let _ = destination.dispatch(target, mode, move |chunks| {
                let mut slot = incoming.lock().unwrap();
                if let (Some(sim), Some(entity), true) = (
                    mobs.get(),
                    slot.as_mut().and_then(Option::as_mut),
                    editable_column(chunks, target),
                ) && entity.move_to(sim, new_id, self.location).is_ok()
                {
                    slot.take().flatten().unwrap().insert(sim);
                    did_publish.store(true, Ordering::Release);
                }
            });
            // If the dispatch timed out after it began, use the same slot
            // lock as publication to decide which side has the entity.
            let rollback = held.lock().unwrap().take().flatten();
            if published.load(Ordering::Acquire) {
                placed = new_id.unwrap_or(self.id);
                return;
            }
            let Some(entity) = rollback else { return };
            let rollback = Arc::new(Mutex::new(Some(entity)));
            while !source.live.is_stopped() {
                let restore = rollback.clone();
                let mobs = source.mobs.clone();
                let _ = source.dispatch(origin, mode, move |_| {
                    if let Some(entity) = restore.lock().unwrap().take() {
                        entity.insert(mobs.get().expect("source simulation retained by transfer"));
                    }
                });
                if rollback.lock().unwrap().is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        Ok(placed)
    }
}

fn editable_column(chunks: &Chunks, key: ChunkPos) -> bool {
    chunks
        .get(&key)
        .is_some_and(|chunk| chunk.editable && !chunk.copied && chunk.writing.strong_count() == 0)
}

impl WorldAccess {
    pub fn plugin_entity_owner_task(
        &self,
        id: i32,
        uuid: [u8; 16],
        complete: impl FnOnce(bool) + Send + 'static,
    ) -> bool {
        let Some(mobs) = self.mobs.upgrade() else {
            return false;
        };
        let Some(queue) = mobs.get().and_then(|sim| sim.portals.queue.get()).cloned() else {
            return false;
        };
        let access = self.clone();
        // The caller may be an event inside a simulation store's lock.
        // Resolve the source off-owner, then recheck the entity on its owner.
        queue.submit(self.dimension, move |_, _| {
            let Some((key, _)) = mobs.get().and_then(|sim| sim.plugin_entity(id)) else {
                complete(false);
                return Ok(());
            };
            let live = access.live.clone();
            let _ = live.queue_task(
                key,
                crate::queue::QueueKind::Tick,
                crate::queue::Priority::Normal,
                move || {
                    let owned = access.plugin_check_entity_owner(id) == Ok(true)
                        && access
                            .plugin_entities(id)
                            .iter()
                            .any(|view| view.uuid == uuid);
                    complete(owned);
                },
            );
            Ok(())
        })
    }

    pub fn plugin_entity_teleport_async(
        &self,
        id: i32,
        uuid: [u8; 16],
        destination: crate::level::BuiltinDimension,
        location: EntityPose,
        complete: impl FnOnce(i32) + Send + 'static,
    ) -> bool {
        if id <= 0 || !game::allowed(location.pos) || location.validate().is_err() {
            return false;
        }
        let target = location.chunk();
        if self.dimension == destination
            && self.live.owns(target)
            && self.is_chunk_loaded(target.x, target.z)
            && self
                .plugin_entities(id)
                .iter()
                .any(|view| view.uuid == uuid)
            && self.plugin_teleport_entity(
                id,
                location.pos,
                location.rotation[0],
                location.rotation[1],
            ) == Ok(true)
        {
            complete(id);
            return true;
        }
        let Some(source) = self.world.upgrade() else {
            return false;
        };
        let Some(queue) = source
            .mobs
            .get()
            .and_then(|sim| sim.portals.queue.get())
            .cloned()
        else {
            return false;
        };
        let request = TransferRequest { id, uuid, location };
        queue.submit(destination, move |target, checkpoints| {
            let result = request.run(&source, target, checkpoints);
            complete(result.as_ref().copied().unwrap_or(0));
            result.map(|_| ())
        })
    }
}
