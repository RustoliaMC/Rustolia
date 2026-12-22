use super::*;

pub(super) enum Decision<T> {
    Return(T),
    Publish(T),
}

impl Patch<'_> {
    fn blocked(&self, actor: [u8; 16], pos: Pos) -> bool {
        let viewer = self.sim.players.current_id(actor);
        // The staged patch also contains upper halves of tall plants.
        self.batch
            .edits
            .iter()
            .filter(|edit| edit.pos == pos || edit.pos == offset(pos, 1))
            .any(|edit| {
                self.registry.chunk_metadata(&edit.new).is_none_or(|meta| {
                    meta.collision.iter().any(|shape| {
                        self.sim.blocks_building_for(
                            cell(edit.pos),
                            shape.translated(edit.pos.map(f64::from)),
                            viewer,
                        )
                    })
                })
            })
    }

    pub(super) fn bone_meal(&mut self, pos: Pos, expected: &BlockState) -> io::Result<bool> {
        self.fertilizing = true;
        precipitation::with_level_random(|random| {
            if saplings::ticks(expected) {
                saplings::bonemeal(self, pos, expected, random)
            } else if nether::patch_target(expected) {
                nether::bonemeal(self, pos, expected, random)
            } else if let Some(vine) = vines::kind(expected) {
                vine.bonemeal(self, pos, random)
            } else if *expected.name() == aquatic::GRASS || *expected.name() == aquatic::PICKLE {
                aquatic::bonemeal(self, pos, expected, random)
            } else if garden::bonemeal(self, pos, expected, random)?
                || berries::bonemeal(self, pos, expected)?
            {
                Ok(true)
            } else {
                // Includes bamboo and Canvas's optional cane and wart rules.
                crops::bonemeal(self, pos, expected, random)
            }
        })
    }

    fn interact(
        &mut self,
        actor: [u8; 16],
        action: &FarmAction,
        face: usize,
        expected: &BlockState,
    ) -> io::Result<FarmResult> {
        let pos = match action {
            FarmAction::Pick(pos) => *pos,
            FarmAction::Use(place) => place.against,
        };
        if self.block(pos).as_ref() != Some(expected) || self.writing.contains(&cell(pos)) {
            return Ok(FarmResult::Denied);
        }
        let FarmAction::Use(place) = action else {
            return berries::pick(self, actor, pos, expected);
        };
        if place.item.id == "minecraft:bone_meal" {
            let used = self.bone_meal(pos, expected)?;
            if used {
                return Ok(FarmResult::Bonemeal);
            }
            let at = offset(pos, face);
            if self
                .registry
                .chunk_metadata(expected)
                .is_some_and(|m| m.sturdy_faces & (1 << face) != 0)
                && aquatic::spread(self, at, Some(face))?
            {
                return Ok(FarmResult::WaterPlant(at));
            }
        } else if garden::sound(&place.item.id).is_some()
            || aquatic::coral::sound(&place.item.id).is_some()
        {
            if crate::menu::metadata(self.registry, &place.item).is_err() {
                return Ok(FarmResult::Denied);
            }
            let Some(player) = self
                .sim
                .players
                .current_id(actor)
                .and_then(|id| self.sim.players.state(id))
            else {
                return Ok(FarmResult::Denied);
            };
            let placed = if garden::sound(&place.item.id).is_some() {
                garden::place(
                    self,
                    pos,
                    face,
                    &place.item.id,
                    player.location.rotation,
                    player.flags & 2 != 0,
                )?
            } else {
                aquatic::coral::place(self, &place.item.id, pos, face, player.location.rotation)?
            };
            if let Some(at) = placed {
                return Ok(if self.blocked(actor, at) {
                    FarmResult::Denied
                } else {
                    FarmResult::Plant(at)
                });
            }
        } else if place.item.id == aquatic::PICKLE {
            if crate::menu::metadata(self.registry, &place.item).is_err() {
                return Ok(FarmResult::Denied);
            }
            let secondary = self
                .sim
                .players
                .current_id(actor)
                .and_then(|id| self.sim.players.state(id))
                .is_some_and(|p| p.flags & 2 != 0);
            if let Some(at) = aquatic::place_pickle(self, pos, face, secondary)? {
                return Ok(if self.blocked(actor, at) {
                    FarmResult::Denied
                } else {
                    FarmResult::Plant(at)
                });
            }
        } else if place.item.id == "minecraft:shears" {
            if let Some(next) = vines::trim(expected)
                && self.set(pos, next)?
            {
                return Ok(FarmResult::Trim);
            }
        } else if place.item.id == "minecraft:honeycomb" || place.item.id.ends_with("_axe") {
            return CopperUse::interact(self, actor, pos, expected, &place.item);
        } else if place.item.id.ends_with("_hoe") {
            if soil::till(self, pos, expected, face)? {
                return Ok(FarmResult::Till);
            }
        } else if place.item.id.ends_with("_shovel") {
            if soil::flatten(self, pos, expected, face)? {
                return Ok(FarmResult::Till);
            }
        } else if makes_mud(expected, face, &place.item) {
            if crate::menu::metadata(self.registry, &place.item).is_err() {
                return Ok(FarmResult::Denied);
            }
            let mud = BlockState::new("minecraft:mud");
            // PotionItem.useOn calls EntityChangeBlockEvent first. On a veto
            // there are no particles, sounds or captured placement event.
            if let Some(change) = &self.sim.entity_change_block_events {
                let Some(owner) = self.sim.owner.upgrade() else {
                    return Ok(FarmResult::Denied);
                };
                if !change(crate::play::EntityChangeBlockEvent {
                    source: crate::play::EntityChangeSource::Player(actor),
                    default_cancelled: false,
                    pos,
                    old: expected.clone(),
                    new: mud.clone(),
                    chunk: self.terrain[&cell(pos)].clone(),
                    owner,
                }) {
                    return Ok(FarmResult::MudCancelled);
                }
            }
            return Ok(if self.set(pos, mud)? {
                FarmResult::Mud
            } else {
                FarmResult::Denied
            });
        } else if let Some(target) = plant::plant(self, pos, expected, face, &place.item)? {
            return Ok(if self.blocked(actor, target) {
                FarmResult::Denied
            } else {
                FarmResult::Plant(target)
            });
        }
        Ok(FarmResult::Pass)
    }
}

impl World {
    pub(in crate::play) fn update_debug_stick_block(
        &self,
        view: &View,
        pos: Pos,
        expected: BlockState,
        state: BlockState,
    ) -> io::Result<bool> {
        Ok(self
            .modify(view, pos, Some(state), true, None, Some(expected))?
            .1
            .is_some())
    }

    pub(in crate::play) fn trample(
        &self,
        view: &View,
        slot: &crate::play::roster::Slot,
        pos: Pos,
        state: BlockState,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java()) || !visible(view.center, cell(pos)) {
            return Ok(false);
        }
        let residents = self.mobs.clone();
        let ground = self.ground.clone();
        let actor = trample::Actor::Player(slot.id, slot.profile_id);
        self.call(view.center, move |chunks| {
            let (Some(sim), Some(ground)) = (residents.get(), ground.get()) else {
                return Ok(false);
            };
            trample_soil(sim, chunks, ground, pos, &state, actor)
        })?
    }

    /// Bone meal can grow a fruit in any horizontal neighbor. Reserve its
    /// possible files in view-loading order before drawing on the owner.
    pub(in crate::play) fn farm(
        &self,
        view: &View,
        expected: BlockState,
        actor: &roster::Slot,
        face: usize,
        action: FarmAction,
    ) -> io::Result<FarmResult> {
        let clicked = match &action {
            FarmAction::Pick(pos) => *pos,
            FarmAction::Use(place) => place.against,
        };
        let center = view.center;
        if (self.copied() && !self.in_place_java()) || face >= 6 || !visible(center, cell(clicked))
        {
            return Ok(FarmResult::Denied);
        }
        let fruit = match &action {
            FarmAction::Use(place) if place.item.id == "minecraft:bone_meal" => {
                stems::candidates(clicked, &expected)
            }
            _ => None,
        };
        let mut columns = vec![cell(clicked)];
        if matches!(&action, FarmAction::Use(p) if p.item.id == "minecraft:bone_meal") {
            // Tree crowns and the longest underwater walk, including
            // its clicked face offset, fit within the eight neighbors.
            let root = cell(clicked);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if dx != 0 || dz != 0 {
                        columns.push(ChunkPos::new(root.x + dx, root.z + dz));
                    }
                }
            }
        } else if matches!(action, FarmAction::Use(_)) {
            columns.push(cell(offset(clicked, face)));
        }
        if let FarmAction::Use(place) = &action
            && (place.item.id == "minecraft:honeycomb" || place.item.id.ends_with("_axe"))
            && let Some(metal) = copper::Copper::from_state(&expected)
            && let Some(other) = metal.companion(clicked, &expected)
        {
            columns.push(cell(other));
        }
        let actor_id = actor.id;
        let protection = self.spawn_protection.clone();
        let uuid = actor.profile_id;
        let player = actor.name.clone();
        let handler = self.events.clone();
        let owner = self.live.clone();
        self.apply_player_patch(center, columns, FarmResult::Denied, move |patch, chunks| {
            let allowed = |pos| {
                visible(center, cell(pos))
                    && protection.as_ref().is_none_or(|p| !p.applies(pos, uuid))
            };
            if !allowed(clicked) {
                return Ok(Decision::Return(FarmResult::Denied));
            }
            if let Some(targets) = fruit {
                patch
                    .blocked_fruit
                    .extend(targets.into_iter().filter(|&pos| !allowed(pos)));
            }
            let result = patch.interact(uuid, &action, face, &expected)?;
            let pos = match result {
                FarmResult::Plant(pos) => pos,
                FarmResult::WaterPlant(pos) => pos,
                FarmResult::Copper(_) => clicked,
                FarmResult::Till
                | FarmResult::Trim
                | FarmResult::Mud
                | FarmResult::Bonemeal
                | FarmResult::Harvest => clicked,
                _ => return Ok(Decision::Return(result)),
            };
            let key = cell(pos);
            if !allowed(pos) || !patch.edits_allowed(allowed) {
                return Ok(Decision::Return(FarmResult::Denied));
            }
            if matches!(result, FarmResult::Bonemeal | FarmResult::WaterPlant(_)) {
                // BoneMealItem emits the effect before ItemStack.useOn
                // dispatches BlockFertilizeEvent. A veto leaves the item
                // untouched but still returns SUCCESS_SERVER.
                for at in patch.batch.happy.drain(..) {
                    effects::happy(&patch.sim.players, &patch.sim.registry, at);
                }
                effects::level(&patch.sim.players, pos, 1505, 15);
                if !patch.approve_fertilization(chunks, clicked, uuid)? {
                    return Ok(Decision::Return(FarmResult::BonemealCancelled));
                }
                // A replacement can cause additional neighbor shape edits.
                if !patch.edits_allowed(allowed) {
                    return Ok(Decision::Return(FarmResult::Denied));
                }
            }
            // PotionItem emits the sounds and splash before ItemStack.useOn
            // fires BlockPlaceEvent for the single captured block.
            if result == FarmResult::Mud {
                effects::mud(patch, &chunks[&key], pos)?;
            }
            if let FarmResult::Copper(treatment) = result {
                treatment.effects(patch, &chunks[&key], actor_id)?;
            }
            if matches!(
                result,
                FarmResult::Till
                    | FarmResult::Trim
                    | FarmResult::Mud
                    | FarmResult::Plant(_)
                    | FarmResult::Copper(_)
            ) && let Some(handler) = handler
                && let FarmAction::Use(placement) = action
            {
                let edit = &patch.batch.edits[0];
                let chunk = chunks[&key].chunk.read().unwrap().clone();
                if !handler(BlockEvent {
                    player,
                    uuid,
                    pos,
                    old: edit.old.clone(),
                    new: edit.new.clone(),
                    place: Some(placement),
                    chunk,
                    owner,
                }) {
                    return Ok(Decision::Return(FarmResult::Denied));
                }
            }
            if result == FarmResult::Trim {
                patch.batch.shearing.push((pos, Some(actor_id)));
            }
            Ok(Decision::Publish(result))
        })
    }

    /// Reserve the possible save files before drawing on the owner. Keep
    /// the write tokens until both the disk group and live publication finish.
    pub(super) fn apply_player_patch<T: Send + 'static>(
        &self,
        center: ChunkPos,
        columns: Vec<ChunkPos>,
        denied: T,
        prepare: impl FnOnce(&mut Patch<'_>, &Chunks) -> io::Result<Decision<T>> + Send + 'static,
    ) -> io::Result<T> {
        let mut stripes = columns.iter().copied().map(stripe).collect::<Vec<_>>();
        stripes.sort_unstable();
        stripes.dedup();
        let _guards = stripes
            .into_iter()
            .map(|i| self.files[i].lock().unwrap())
            .collect::<Vec<_>>();
        let residents = self.mobs.clone();
        let ground = self.ground.clone();
        let (result, staged) = self.call(center, move |chunks| -> io::Result<_> {
            let (Some(sim), Some(ground)) = (residents.get(), ground.get()) else {
                return Ok((denied, None));
            };
            let mut patch = Patch::new(sim, chunks, ground);
            let result = match prepare(&mut patch, chunks)? {
                Decision::Return(value) => return Ok((value, None)),
                Decision::Publish(value) => value,
            };
            let batch = patch.finish(chunks)?;
            if batch.updated.keys().any(|key| !columns.contains(key))
                || batch
                    .restored_shapes
                    .iter()
                    .any(|&p| !columns.contains(&cell(p)))
            {
                return Err(invalid("block action exceeded reserved columns"));
            }
            let tokens = batch
                .updated
                .keys()
                .map(|key| chunks.get_mut(key).unwrap().begin_write())
                .collect::<Vec<_>>();
            // A blocked tree can restore several saplings in one column
            // without ever replacing that column's snapshot. Hold it until
            // the owner can publish the approved shape notifications.
            let mut restores = Vec::new();
            for &pos in &batch.restored_shapes {
                let loaded = chunks.get_mut(&cell(pos)).unwrap();
                if loaded.writing.strong_count() == 0 {
                    restores.push(loaded.begin_write());
                }
            }
            Ok((result, Some((batch, tokens, restores))))
        })??;
        if let Some((batch, _tokens, restores)) = staged {
            let mut updates: Vec<_> = batch.updated.values().map(Arc::as_ref).collect();
            updates.sort_unstable_by_key(|c| (c.pos().x, c.pos().z));
            self.save.write_group(&updates)?;
            let residents = self.mobs.clone();
            let ground = self.ground.clone();
            let flow = self.liquid.clone();
            self.commit(center, move |chunks| -> io::Result<()> {
                let sim = residents.get().unwrap();
                let ground = ground.get().unwrap();
                // Unlike updated columns these do not pass through replace().
                drop(restores);
                batch.publish(sim, chunks, ground, flow.get(), None)
            })??;
        }
        Ok(result)
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn shovel_flattens_all_six_soils_only_with_air_and_a_non_down_face() -> io::Result<()> {
    crops::with_owner(PlaySettings::default(), |patch| {
        let pos = [40, 66, 40];
        let above = offset(pos, 1);
        let action = FarmAction::Use(BlockPlacement {
            against: pos,
            hand: 0,
            item: Item::new("copper_shovel", 1)?,
            door: None,
        });
        for name in [
            "grass_block",
            "dirt",
            "coarse_dirt",
            "rooted_dirt",
            "podzol",
            "mycelium",
        ] {
            let soil = BlockState::new(format!("minecraft:{name}"));
            patch.set(pos, soil.clone())?;
            patch.set(above, BlockState::new("minecraft:stone"))?;
            assert_eq!(
                patch.interact([0; 16], &action, 1, &soil)?,
                FarmResult::Pass
            );
            patch.set(above, BlockState::new("minecraft:water"))?;
            assert_eq!(
                patch.interact([0; 16], &action, 2, &soil)?,
                FarmResult::Pass
            );
            patch.set(above, BlockState::new("minecraft:cave_air"))?;
            assert_eq!(
                patch.interact([0; 16], &action, 0, &soil)?,
                FarmResult::Pass
            );
            assert_eq!(patch.block(pos).as_ref(), Some(&soil));
            for face in 1..6 {
                patch.set(pos, soil.clone())?;
                assert_eq!(
                    patch.interact([0; 16], &action, face, &soil)?,
                    FarmResult::Till
                );
                assert_eq!(*patch.block(pos).unwrap().name(), "minecraft:dirt_path");
            }
        }
        let stone = BlockState::new("minecraft:stone");
        patch.set(pos, stone.clone())?;
        assert_eq!(
            patch.interact([0; 16], &action, 1, &stone)?,
            FarmResult::Pass
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn water_bottles_convert_only_the_mud_tag_and_never_from_below() -> io::Result<()> {
    const PLAYER: [u8; 16] = [7; 16];
    let settings = PlaySettings {
        entity_change_block_events: Some(Arc::new(|event| {
            assert!(!event.default_cancelled);
            assert!(matches!(
                event.source,
                crate::play::EntityChangeSource::Player(PLAYER)
            ));
            assert_eq!(*event.new.name(), "minecraft:mud");
            let [x, y, z] = event.pos;
            assert_eq!(event.chunk.block(x, y, z), Some(&event.old));
            x == 40
        })),
        ..Default::default()
    };
    crops::with_owner(settings, |patch| {
        let registry = patch.registry;
        let soils = registry
            .tag_ids("minecraft:block", "minecraft:convertible_to_mud")?
            .unwrap();
        assert_eq!(soils.len(), 3);
        let pos = [40, 64, 40];
        for id in soils {
            let soil = BlockState::new(registry.name("minecraft:block", id).unwrap());
            for name in ["potion", "splash_potion", "lingering_potion"] {
                let mut item = Item::new(name, 1)?;
                item.set_potion("awkward", registry)?;
                assert!(!makes_mud(&soil, 1, &item));
                item.set_potion("water", registry)?;
                assert!(!makes_mud(
                    &BlockState::new("minecraft:grass_block"),
                    1,
                    &item
                ));
                let action = |against| {
                    FarmAction::Use(BlockPlacement {
                        against,
                        hand: 1,
                        item: item.clone(),
                        door: None,
                    })
                };
                let denied = [41, 64, 40];
                patch.set(denied, soil.clone())?;
                assert_eq!(
                    patch.interact(PLAYER, &action(denied), 1, &soil)?,
                    FarmResult::MudCancelled
                );
                assert_eq!(patch.block(denied).as_ref(), Some(&soil));
                let action = action(pos);
                patch.set(pos, soil.clone())?;
                assert_eq!(patch.interact(PLAYER, &action, 0, &soil)?, FarmResult::Pass);
                for face in 1..6 {
                    patch.set(pos, soil.clone())?;
                    assert_eq!(
                        patch.interact(PLAYER, &action, face, &soil)?,
                        FarmResult::Mud
                    );
                    assert_eq!(*patch.block(pos).unwrap().name(), "minecraft:mud");
                    assert_eq!(
                        patch.interact(PLAYER, &action, face, &soil)?,
                        FarmResult::Denied
                    );
                }
            }
        }
        Ok(())
    })
}
