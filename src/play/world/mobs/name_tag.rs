//! NameTagItem.interactLivingEntity applies the approved name to a live
//! entity before consuming the tag. Player.interactOn retains creative items.
use super::*;
use crate::play::{NameEntityEvent, NameEntityReply, PickTarget};

impl crate::player_data::Item {
    /// Entity.applyImplicitComponents accepts a plain name on any supported
    /// spawn egg. Don't consume a stack whose other overrides would be lost.
    pub(in crate::play) fn spawn_egg_name(&self) -> io::Result<Option<String>> {
        let name = self.custom_name();
        if self.count == 0
            || self.components().iter().any(|(key, _)| {
                !(*key == crate::anvil::CUSTOM_NAME && name.is_some())
                    && !crate::consumption::custom::use_only(&key.to_string_lossy())
            })
            || name
                .as_deref()
                .is_some_and(|name| crate::anvil::filter_name(name).as_deref() != Some(name))
        {
            return Err(invalid("unsupported spawn egg components"));
        }
        Ok(name)
    }
}

impl Mob {
    pub(super) fn apply_custom_name(&mut self, name: Option<String>) {
        // Vindicator.setCustomName latches this even if the name is
        // subsequently removed, or if a second tag applies the same name.
        if self.kind == Kind::Vindicator && name.as_deref() == Some("Johnny") {
            self.brain.johnny = true;
        }
        if self.custom_name != name {
            self.name_revision = self.name_revision.wrapping_add(1);
            self.custom_name = name;
            self.custom_name_component = None;
        }
    }

    pub(super) fn apply_name_component(&mut self, name: Option<(String, crate::nbt::Tag)>) {
        let before = self.name_tag();
        let revision = self.name_revision;
        self.apply_custom_name(name.as_ref().map(|(plain, _)| plain.clone()));
        self.custom_name_component = name;
        if self.name_revision == revision && self.name_tag() != before {
            self.name_revision = revision.wrapping_add(1);
        }
    }
}

impl World {
    pub(in crate::play) fn name_entity(
        &self,
        view: &View,
        actor: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        name: String,
    ) -> io::Result<Option<bool>> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || !(FIRST_ID..END_ID).contains(&entity)
        {
            return Ok(None);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let center = view.center;
        let player = actor.id;
        let profile = actor.profile_id;
        let protection = self.spawn_protection.clone();
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(None);
            };
            let (key, pose, uuid, original, persistent, mob, stand) =
                if let Some((key, _, target)) = sim.target(chunks, center, entity, eye, reach) {
                    let snapshot = events::HitMob {
                        uuid: target.uuid,
                        kind: target.kind.id(),
                        pose: target.pose,
                        health: target.health,
                    };
                    (
                        key,
                        target.pose,
                        target.uuid,
                        target.custom_name,
                        target.persistent,
                        Some(snapshot),
                        None,
                    )
                } else if let Some(target) = sim.stand(center, entity) {
                    if target.appearance.marker()
                        || target.health <= 0.
                        || !roster::combat::reachable(eye, &target.body(), reach)
                        || protection.as_ref().is_some_and(|guard| {
                            guard.applies(target.pose.pos.map(|x| x.floor() as i32), profile)
                        })
                    {
                        return claim.respond(Some(false));
                    }
                    let snapshot = PickTarget::Stand {
                        id: entity,
                        uuid: target.uuid,
                        pose: target.pose,
                        health: target.health,
                        fire: target.fire_ticks,
                        appearance: target.appearance,
                        equipment: target.equipment,
                    };
                    (
                        target.pose.chunk(),
                        target.pose,
                        target.uuid,
                        target.name,
                        false,
                        None,
                        Some(snapshot),
                    )
                } else {
                    return claim.respond(None);
                };
            let Some(loaded) = chunks.get(&key) else {
                return claim.respond(Some(false));
            };
            if !sim.gameplay_editable(loaded) || !live.owns(key) {
                return claim.respond(Some(false));
            }

            // No resident or chunk lock is held while listeners run.
            let is_mob = mob.is_some();
            let reply = if let Some(callback) = &sim.name_entity_events {
                let chunk = loaded.chunk.read().unwrap().clone();
                let Some(reply) = callback(NameEntityEvent {
                    player,
                    entity,
                    mob,
                    stand,
                    original: original.clone(),
                    persistent,
                    name,
                    chunk,
                    owner: live.clone(),
                }) else {
                    return claim.respond(Some(false));
                };
                reply
            } else {
                NameEntityReply {
                    name: Some(name),
                    persistent: true,
                }
            };
            // Preserve the same literal component domain as the anvil,
            // bucket and resident codecs. Never truncate an edited name.
            if let Some(name) = reply.name.as_deref()
                && crate::anvil::filter_name(name).as_deref() != Some(name)
            {
                return claim.respond(Some(false));
            }
            let mut applied = false;
            claim.commit(|| {
                let _guard = sim.rewards.read().unwrap();
                if is_mob {
                    let mut state = sim.state.lock().unwrap();
                    let Some(group) = state.by_chunk.get_mut(&key) else {
                        return Ok(Some(false));
                    };
                    let Some(index) = group.iter().position(|m| {
                        m.id == entity
                            && m.uuid == uuid
                            && m.health > 0.
                            && m.custom_name == original
                            && m.persistent == persistent
                    }) else {
                        return Ok(Some(false));
                    };
                    let mob = &mut Arc::make_mut(group)[index];
                    mob.apply_custom_name(reply.name);
                    // setPersistenceRequired only sets the bit. Declining
                    // persistence must never clear a mob's prior flag.
                    mob.persistent |= reply.persistent;
                } else {
                    let mut stands = sim.stands.lock().unwrap();
                    let Some(target) = stands.get_mut(&key).and_then(|group| {
                        group.iter_mut().find(|s| {
                            s.id == entity
                                && s.uuid == uuid
                                && s.health > 0.
                                && s.name == original
                                && !s.appearance.marker()
                        })
                    }) else {
                        return Ok(Some(false));
                    };
                    target.name = reply.name;
                }
                applied = true;
                Ok(Some(true))
            })?;
            if applied
                && let Some(circuit) = sim.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                power.game_event(chunks, pose.pos, "minecraft:entity_interact", Some(player));
            }
            Ok(())
        })
    }
}

#[test]
fn plugin_name_component_survives_save_and_changes_revision_without_changing_text() -> io::Result<()>
{
    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    mob.apply_custom_name(Some("Blue".into()));
    let revision = mob.name_revision;
    let component = crate::chat::ComponentSerialization::from_json(&serde_json::json!({
        "text": "Blue", "color": "blue", "extra": [{"text":"", "bold":true}]
    }))
    .map_err(io::Error::other)?;
    let tag = crate::chat::ComponentSerialization::to_nbt(&component).map_err(io::Error::other)?;
    mob.apply_name_component(Some(super::plugin_entities::decode_custom_name(&tag)?));
    assert_eq!(mob.custom_name.as_deref(), Some("Blue"));
    assert_ne!(mob.name_revision, revision);
    assert_eq!(mob.name_tag(), Some(tag.clone()));
    assert_eq!(Mob::load(2, &mob.save())?.name_tag(), Some(tag));
    mob.apply_name_component(None);
    assert!(mob.name_tag().is_none());
    Ok(())
}
