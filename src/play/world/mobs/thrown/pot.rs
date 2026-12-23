//! DecoratedPotBlock and ChorusFlowerBlock.onProjectileHit. The impact itself survives a veto.
//! Ask about the fluid replacement before unpacking the hidden inventory.
use super::*;
use crate::chunk::pot::ID;
use crate::play::EntityChangeSource;

impl Simulation {
    pub(in crate::play::world::mobs) fn trident_may_shatter(
        &self,
        chunks: &Chunks,
        shot: &Thrown,
        shooter: [u8; 16],
        pos @ [x, y, z]: [i32; 3],
    ) -> bool {
        let rules = self.clock.rules();
        if !rules.projectiles_can_break_blocks
            || !matches!(shot.kind, ProjectileKind::Arrow(arrow) if arrow.trident)
        {
            return false;
        }
        let player = self.players.current_id(shooter) == Some(shot.owner);
        if self
            .registry
            .tag_ids("minecraft:entity_type", "minecraft:impact_projectiles")
            .ok()
            .flatten()
            .is_some_and(|ids| {
                self.registry
                    .id("minecraft:entity_type", "minecraft:trident")
                    .is_none_or(|id| !ids.contains(&id))
            })
        {
            return false;
        }
        let (interact, normally_breaks) = if player {
            let interact = self
                .gateway_world
                .get()
                .and_then(Weak::upgrade)
                .is_some_and(|world| {
                    if self.players.shot_player(shot.owner, &world.live) == Some(shooter) {
                        self.projectile_player_can_reach_block(&world, shooter, pos)
                    } else {
                        rules.mob_griefing
                    }
                });
            let breaks = self
                .players
                .state(shot.owner)
                .is_some_and(|s| s.mode != GameMode::Adventure);
            (interact, breaks)
        } else {
            let entity_owner = (FIRST_ID..END_ID).contains(&shot.owner)
                && self.state.lock().unwrap().by_chunk.values().any(|group| {
                    group
                        .iter()
                        .any(|mob| mob.id == shot.owner && mob.uuid == shooter)
                });
            if entity_owner {
                (rules.mob_griefing, false)
            } else {
                (
                    true,
                    *self.default_mode.lock().unwrap() != GameMode::Adventure,
                )
            }
        };
        interact
            && (normally_breaks
                || chunks
                    .get(&ChunkPos::new(x >> 4, z >> 4))
                    .and_then(|chunk| {
                        self.registry
                            .block_id(chunk.chunk.read().unwrap().block(x, y, z)?)
                    })
                    .and_then(|id| self.registry.block_state(id))
                    .is_some_and(|block| {
                        trident_break_predicate(&self.registry, &shot.item, block)
                    }))
    }

    fn may_shatter(&self, world: &World, shot: &Thrown, shooter: [u8; 16], pos: [i32; 3]) -> bool {
        if !self.clock.rules().projectiles_can_break_blocks
            || !matches!(
                shot.kind,
                ProjectileKind::Arrow(_)
                    | ProjectileKind::Egg
                    | ProjectileKind::Snowball
                    | ProjectileKind::Firework { .. }
                    | ProjectileKind::SmallFireball { .. }
                    | ProjectileKind::LargeFireball { .. }
                    | ProjectileKind::WitherSkull { .. }
                    | ProjectileKind::WindCharge
                    | ProjectileKind::BreezeWindCharge
            )
        {
            return false;
        }
        // Projectile.canBreakBlockInAdventureMode rejects a non-player
        // owner without a can_break predicate. Ominous spawners retire at
        // launch, leaving projectiles without a live owner.
        if shot.owner == 0 {
            return *self.default_mode.lock().unwrap() != GameMode::Adventure;
        }
        if shot.mob_owned() {
            return *self.default_mode.lock().unwrap() != GameMode::Adventure
                && !self.state.lock().unwrap().by_chunk.values().any(|group| {
                    group
                        .iter()
                        .any(|mob| mob.id == shot.owner && mob.uuid == shooter)
                });
        }
        self.projectile_player_may_interact(world, shot, shooter, pos)
    }

    pub(in crate::play::world::mobs) fn projectile_player_may_interact(
        &self,
        world: &World,
        shot: &Thrown,
        shooter: [u8; 16],
        pos: [i32; 3],
    ) -> bool {
        if self.players.shot_player(shot.owner, &world.live) != Some(shooter)
            || self
                .players
                .state(shot.owner)
                .is_none_or(|s| s.mode == GameMode::Adventure)
        {
            return false;
        }
        self.projectile_player_can_reach_block(world, shooter, pos)
    }

    fn projectile_player_can_reach_block(
        &self,
        world: &World,
        shooter: [u8; 16],
        pos @ [x, _, z]: [i32; 3],
    ) -> bool {
        if world
            .spawn_protection
            .as_ref()
            .is_some_and(|p| p.applies(pos, shooter))
        {
            return false;
        }
        let border = world.border_at(self.clock.game_time());
        let half = border.size / 2.;
        (border.center_x - half..border.center_x + half).contains(&f64::from(x))
            && (border.center_z - half..border.center_z + half).contains(&f64::from(z))
    }

    pub(super) fn shatter_block(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        shot: &Thrown,
        shooter: [u8; 16],
        contact: Contact,
    ) -> io::Result<Option<BlockState>> {
        let Contact::Block(pos @ [x, y, z], _) = contact else {
            return Ok(None);
        };
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(world) = self.gateway_world.get().and_then(Weak::upgrade) else {
            return Ok(None);
        };
        if !world.live.owns(key)
            || !world.live.owns(shot.pose.chunk())
            || !self.may_shatter(&world, shot, shooter, pos)
        {
            return Ok(None);
        }
        let Some(loaded) = chunks
            .get(&key)
            .filter(|c| self.gameplay_editable(c) && c.writing.strong_count() == 0)
        else {
            return Ok(None);
        };
        let snapshot = loaded.chunk.read().unwrap().clone();
        let Some(old) = snapshot.block(x, y, z).cloned() else {
            return Ok(None);
        };
        let mut edited = (*snapshot).clone();
        let pot = if *old.name() == ID {
            let Ok(pot) = edited.remove_pot(pos, &self.registry) else {
                return Ok(None);
            };
            Some(pot)
        } else if *old.name() == "minecraft:chorus_flower" {
            None
        } else {
            return Ok(None);
        };
        let new = if old.property("waterlogged").is_some_and(|v| *v == "true") {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new("minecraft:air")
        };
        let event_state = if pot.is_some() {
            old.clone().with_property("cracked", "true")
        } else {
            old.clone()
        };
        let Some(event_id) = self.registry.block_id(&event_state) else {
            return Ok(None);
        };
        if let Some(handler) = &self.entity_change_block_events {
            let Some(impact) = self.projectile_snapshot(chunks, shot, shooter, contact) else {
                return Ok(None);
            };
            if !handler(EntityChangeBlockEvent {
                source: EntityChangeSource::Projectile(Box::new(impact)),
                default_cancelled: false,
                pos,
                old: old.clone(),
                new: new.clone(),
                chunk: snapshot.clone(),
                owner: world.live.clone(),
            }) {
                return Ok(None);
            }
        }
        if !Arc::ptr_eq(&snapshot, &loaded.chunk.read().unwrap())
            || loaded.writing.strong_count() != 0
        {
            return Ok(None);
        }
        edited
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        let mut drops = if self.clock.rules().block_drops {
            let items = if let Some(pot) = &pot {
                pot.harvest(true)?
            } else {
                vec![crate::player_data::Item::new("minecraft:chorus_flower", 1)?]
            };
            ground.prepare(chunks, ground::Source::Block(pos), items)?
        } else {
            Vec::new()
        };
        // BlockEntity.preRemoveSideEffects runs independently of the
        // gamerule that suppresses sherd drops from Block.dropResources.
        if let Some(mut pot) = pot {
            world.treasure.unpack_pot(&mut pot, &snapshot, pos, &self.registry)?;
            drops.extend(ground.scatter_contents(
                chunks,
                pos.map(f64::from),
                &[pot.item],
                &mut reward_random()?,
            )?);
        }
        let loaded = chunks.get_mut(&key).unwrap();
        {
            let mut current = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&snapshot, &current) || loaded.writing.strong_count() != 0 {
                return Ok(None);
            }
            *current = Arc::new(edited);
        }
        self.dirty.mark(key, loaded);
        loaded.effects.level_event_data(pos, 2001, event_id);
        loaded.publish(pos, &old, &new);
        if !drops.is_empty() {
            ground.publish(drops);
        }
        if let Some(power) = self.circuit.upgrade()
            && let Some(power) = power.get()
        {
            power.notify(chunks, ground, pos, Some(event_id))?;
        }
        if let Some(flow) = flow {
            flow.notify(chunks, ground, pos)?;
        }
        Ok(Some(old))
    }
}

fn trident_break_predicate(
    registry: &crate::registry::RegistrySnapshot,
    item: &crate::player_data::Item,
    block: &crate::registry::BlockState,
) -> bool {
    use crate::components::predicates::RegistryContext;
    use crate::predicates::{BlockPredicate, world::PropertyDomain};
    let Some(predicates) = item.components().get("minecraft:can_break") else {
        return false;
    };
    let domain = |name: &str| match name {
        "vertical_direction" => Some(PropertyDomain::Enum(&["down", "up"])),
        "thickness" => Some(PropertyDomain::Enum(&[
            "tip_merge",
            "tip",
            "frustum",
            "middle",
            "base",
        ])),
        "waterlogged" => Some(PropertyDomain::Boolean),
        _ => None,
    };
    if let crate::nbt::Tag::ByteArray(bytes) = predicates {
        return crate::protocol_game::adventure_state_matches(bytes, registry, block, domain)
            .unwrap_or(false);
    }
    let predicates = crate::paper_components_moonrise::adventure::tag_as_json(predicates);
    let context = RegistryContext {
        registry,
        brewing: None,
        prototypes: &|_| None,
    };
    predicates
        .as_array()
        .into_iter()
        .flatten()
        .any(|predicate| {
            BlockPredicate::from_json(predicate, registry).is_ok_and(|predicate| {
                // Pointed dripstone has no block entity. For state ranges the
                // declaration order, rather than string order, is significant.
                !predicate.requires_nbt()
                    && predicate
                        .blocks
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&context, "minecraft:block", &block.name))
                    && predicate
                        .state
                        .as_ref()
                        .is_none_or(|state| state.matches(block, domain))
            })
        })
}

#[test]
fn projectile_adventure_predicate_matches_the_actual_block_and_state() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::registry::BlockState;

    let registry = crate::registry::component_test_registry();
    let mut item = crate::player_data::Item::new("trident", 1)?;
    let mut block = BlockState {
        name: "minecraft:pointed_dripstone".into(),
        properties: vec![("thickness".into(), "tip".into())],
    };
    assert!(!trident_break_predicate(&registry, &item, &block));
    // A single predicate, no block set, with one exact state property.
    let mut bytes = vec![1, 0, 1, 1];
    crate::protocol::put_string(&mut bytes, "thickness");
    bytes.push(1);
    crate::protocol::put_string(&mut bytes, "tip");
    bytes.extend([0, 0, 0]);
    item.insert_patch_component("minecraft:can_break", Tag::ByteArray(bytes));
    assert!(trident_break_predicate(&registry, &item, &block));
    block.properties[0].1 = "base".into();
    assert!(!trident_break_predicate(&registry, &item, &block));
    Ok(())
}
