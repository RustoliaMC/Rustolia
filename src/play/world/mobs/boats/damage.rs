//! Player.attack and VehicleEntity.hurtServer for unarmored boats and rafts.
//! Validate the live hull on its owner before any listener or item publication.
use super::*;

mod blast;

/// Publish sensor/warden feedback only once the vehicle mutation has
/// committed and no vehicle, checkpoint or player queue lock is held.
pub(in crate::play::world::mobs) struct Feedback {
    pos: [f64; 3],
    source: i32,
    dead: Option<crate::play::VehicleSnapshot>,
}

impl Feedback {
    pub(super) fn hit(boat: &Boat, source: i32, dead: bool) -> Self {
        Self {
            pos: boat.pose.pos,
            source,
            dead: dead.then(|| boat.snapshot()),
        }
    }

    pub(in crate::play::world::mobs) fn send(self, sim: &Simulation, chunks: &mut Chunks) {
        let Some(circuit) = sim.circuit.upgrade() else {
            return;
        };
        let Some(power) = circuit.get() else { return };
        if self.source != 0 {
            let player = (self.source > 0).then_some(self.source);
            power.game_event(chunks, self.pos, "minecraft:entity_damage", player);
        }
        if let Some(dead) = self.dead {
            power.contact_event_at(
                chunks,
                sim,
                self.pos,
                "minecraft:entity_die",
                Some(&crate::play::PlateEntity::Vehicle(dead)),
            );
        }
    }
}

impl Boat {
    // AbstractChestBoat.remove drops the contents for destructive removals
    // even when a creative attacker suppresses the hull item. Consume each
    // occupied slot exactly once, before publication of either the items or
    // the removal. ChestVehicleDestroyed would then see an empty container.
    pub(super) fn destruction_drops(
        &self,
        ground: &ground::Ground,
        chunks: &Chunks,
        drop_hull: bool,
    ) -> io::Result<Vec<crate::drops::GroundItem>> {
        let mut drops = Vec::new();
        if let Some(chest) = &self.chest {
            drops = ground.scatter_contents(chunks, self.pose.pos, chest, &mut reward_random()?)?;
        }
        if drop_hull {
            let item = match self.kind {
                Self::COMMAND_CART | Self::SPAWNER_CART => Self::CART,
                kind => kind,
            };
            let mut hull = Item::new(item, 1)?;
            hull.set_custom_name(self.name.as_deref())?;
            drops.extend(ground.prepare(chunks, ground::Source::Mob(self.pose.pos), vec![hull])?);
        }
        Ok(drops)
    }
}

struct Removal {
    drops: Vec<crate::drops::GroundItem>,
    riders: passengers::Riders,
}

impl Removal {
    fn publish(self, sim: &Simulation, ground: &ground::Ground) {
        self.riders.publish(sim);
        ground.publish(self.drops);
    }
}

impl Boat {
    fn prepare_removal(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        drop_hull: bool,
    ) -> io::Result<Option<Removal>> {
        // Keep the original cargo and deferred loot intact for the final
        // owner comparison. Only the proposed drops need the opened copy.
        let mut opened = self.clone();
        if !sim.prepare_cargo_drop(chunks, &mut opened)? {
            return Ok(None);
        }
        let mut drops = opened.destruction_drops(ground, chunks, drop_hull)?;
        sim.boat_lead_drop(chunks, ground, self, &mut drops)?;
        let mut riders = passengers::Riders::default();
        if self.mob_seats().next().is_some() {
            let terrain = terrain(sim, chunks, live);
            riders = passengers::Riders::nearby(sim, &terrain, std::slice::from_ref(self), live);
            riders.release(sim, &terrain, &mut self.clone(), true)?;
        }
        Ok(Some(Removal { drops, riders }))
    }

    fn matches_damage_target(&self, current: &Self) -> bool {
        current.id == self.id
            && current.uuid == self.uuid
            && current.pose == self.pose
            && current.name == self.name
            && current.name_visible == self.name_visible
            && current.ticks == self.ticks
            && current.damage == self.damage
            && current.invulnerable == self.invulnerable
            && current.loot == self.loot
            && current.chest == self.chest
            && current.leash.map(|l| (l.uuid, l.post, l.holder))
                == self.leash.map(|l| (l.uuid, l.post, l.holder))
            && current.occupant == self.occupant
            && current.rear_occupant == self.rear_occupant
    }
}

enum Stage {
    Pre,
    Damage,
    Destroy,
}

impl World {
    /// Player.canCriticalAttack needs to know if the target is living.
    /// Only use this location as a hint for the subsequent owner lookup.
    pub(in crate::play) fn attackable_boat(&self, view: &View, id: i32) -> Option<ChunkPos> {
        if !(FIRST_ID..END_ID).contains(&id) {
            return None;
        }
        let groups = self.mobs.get()?.boats.lock().unwrap();
        if groups.is_empty() {
            return None;
        }
        grid(view.center).find(|key| {
            groups
                .get(key)
                .is_some_and(|boats| boats.iter().any(|boat| boat.id == id))
        })
    }

    pub(in crate::play) fn hit_boat(
        &self,
        view: &View,
        slot: &roster::Slot,
        key: ChunkPos,
        hit: &Hit,
        creative: bool,
    ) -> io::Result<Option<HitOutcome>> {
        if self.copied() && !self.in_place_java()
            || self.ground.get().is_none()
            || !visible(view.center, key)
            || !hit.damage.is_finite()
            || hit.player != slot.id
            || hit.uuid != slot.profile_id
        {
            return Ok(None);
        }
        let owner = self.live.clone();
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(None);
        };
        let border = self.border_at(sim.clock.game_time());
        let hit = hit.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| owner.owns(key) && sim.gameplay_editable(c))
            else {
                return claim.respond(None);
            };
            let target = sim
                .boats
                .lock()
                .unwrap()
                .get(&key)
                .and_then(|group| group.iter().find(|b| b.id == hit.entity))
                .cloned();
            let Some(mut boat) = target else {
                return claim.respond(None);
            };
            let bounds = boat.body();
            let [x, _, z] = boat.pose.pos;
            let radius = border.size * 0.5;
            if !game::allowed(boat.pose.pos)
                || !(border.center_x - radius..border.center_x + radius).contains(&x.floor())
                || !(border.center_z - radius..border.center_z + radius).contains(&z.floor())
                || !roster::combat::reachable(hit.eye, &bounds, hit.reach)
            {
                return claim.respond(None);
            }

            // The plugin may call back into owner-local reads. Release the
            // boat and chunk locks before dispatching any of these events.
            let event = |stage: Stage, damage: f32| {
                let Some(listener) = &sim.boat_damage_events else {
                    return Some(if matches!(stage, Stage::Pre) {
                        1.
                    } else {
                        damage
                    });
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                listener(crate::play::BoatDamageEvent {
                    blast: None,
                    hazard: None,
                    entity: boat.id,
                    uuid: boat.uuid,
                    kind: boat.kind,
                    pose: boat.pose,
                    passengers: boat.passengers(),
                    occupant: boat.occupant_snapshot(),
                    attacker: hit.player,
                    damage,
                    pre: matches!(stage, Stage::Pre),
                    destroy: matches!(stage, Stage::Destroy),
                    owner: owner.clone(),
                    chunk,
                })
            };
            let Some(reset) = event(Stage::Pre, hit.cooled) else {
                return claim.respond(None);
            };
            let mut outcome = HitOutcome {
                hurt: false,
                lost: 0.,
                center: [x, (bounds.min[1] + bounds.max[1]) * 0.5, z],
                bounds,
                keep_charge: reset == 0.,
                grounded: boat.pose.grounded,
            };
            if hit.damage <= 0. {
                return claim.respond(Some(outcome));
            }
            let Some(amount) = event(Stage::Damage, hit.damage) else {
                return claim.respond(Some(outcome));
            };
            let mut damage = boat.damage + amount * 10.;
            if !damage.is_finite() {
                return claim.respond(Some(outcome));
            }
            outcome.hurt = true;
            let mut destroy = creative || damage > 40.;
            if destroy && event(Stage::Destroy, damage).is_none() {
                damage = 40.;
                destroy = false;
            }
            let ignite = if destroy
                && !creative
                && boat.kind == Boat::TNT_CART
                && boat.speed_squared() >= f64::from(0.01f32)
            {
                destroy = false;
                let data = loaded.chunk.read().unwrap().clone();
                boat.ignite_on_destroy(sim, &data, Some(hit.uuid))?
            } else {
                false
            };
            let drop_hull = !creative && sim.clock.rules().entity_drops;
            let removal = if destroy {
                let Some(removal) = boat.prepare_removal(sim, chunks, &owner, ground, drop_hull)?
                else {
                    return claim.respond(None);
                };
                Some(removal)
            } else {
                None
            };
            // Keep the drop and the removal in one checkpoint generation.
            let _rewards = sim.rewards.read().unwrap();
            let mut primed = false;
            let mut guarded = false;
            let mut committed = false;
            claim.commit(|| {
                let mut groups = sim.boats.lock().unwrap();
                let Some(group) = groups.get_mut(&key) else {
                    return Ok(None);
                };
                let Some(index) = group.iter().position(|b| boat.matches_damage_target(b)) else {
                    return Ok(None);
                };
                if let Some(removal) = removal {
                    group.remove(index);
                    if group.is_empty() {
                        groups.remove(&key);
                    }
                    drop(groups);
                    removal.publish(sim, ground);
                    // ContainerEntity.chestVehicleDestroyed runs for hopper
                    // carts too. Creative discard bypasses destroy().
                    guarded = drop_hull && boat.chest.is_some();
                } else {
                    let hull = &mut group[index];
                    hull.hurt_dir = -hull.hurt_dir;
                    hull.hurt_time = 10;
                    hull.damage = damage;
                    if ignite {
                        hull.charge = boat.charge.clone();
                        hull.activations = boat.activations;
                        primed = true;
                    }
                    if hit.knockback != [0.; 2] {
                        crate::drops::motion::push(
                            &mut hull.pose.motion,
                            [hit.knockback[0], 0.1, hit.knockback[1]],
                        );
                    }
                }
                committed = true;
                Ok(Some(outcome))
            })?;
            drop(_rewards);
            if committed {
                Feedback::hit(&boat, hit.player, destroy && !creative).send(sim, chunks);
            }
            if guarded {
                sim.anger_piglins(chunks, hit.player, true);
            }
            if primed {
                sim.play_tnt(chunks, boat.pose.pos);
            }
            Ok(())
        })
    }
}

impl Simulation {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::play::world::mobs) fn hit_direct_vehicle(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mut boat: Boat,
        damage: f32,
        player: i32,
        shooter: [u8; 16],
        bolt: Option<crate::play::LightningSource>,
    ) -> io::Result<bool> {
        let key = boat.pose.chunk();
        let Some(cell) = chunks.get(&key).filter(|cell| {
            live.owns(key) && self.gameplay_editable(cell) && cell.writing.strong_count() == 0
        }) else {
            return Ok(false);
        };
        let Some(owner) = self.owner.upgrade() else {
            return Ok(false);
        };
        let chunk = cell.chunk.read().unwrap().clone();
        let original = boat.clone();
        let lightning_event = |action, fire_ticks| {
            self.bolt_event(
                &owner,
                cell,
                bolt?,
                crate::play::LightningAction::Vehicle {
                    vehicle: Box::new(crate::play::VehicleSnapshot {
                        id: original.id,
                        uuid: original.uuid,
                        kind: original.kind,
                        pose: original.pose,
                        passengers: original.passengers(),
                        occupant: original.occupant_snapshot(),
                    }),
                    fire_ticks,
                    action,
                },
            )
        };
        use crate::play::LightningVehicleAction::{Combust, Damage, Destroy};
        if bolt.is_some() {
            boat.fire_ticks = boat.fire_ticks.saturating_add(1);
            if boat.fire_ticks == 0 {
                boat.fire_ticks = lightning_event(Combust, 0)
                    .filter(|seconds| seconds.is_finite())
                    .map_or(-1, |seconds| (seconds.max(0.) * 20.).floor() as i16);
            }
        }
        let fire_ticks = boat.fire_ticks;
        let event = |damage, destroy| {
            let damage = if bolt.is_some() && self.lightning_events.is_some() {
                let accepted = lightning_event(
                    if destroy {
                        Destroy(damage)
                    } else {
                        Damage(damage)
                    },
                    fire_ticks,
                )?;
                if destroy { damage } else { accepted }
            } else {
                damage
            };
            self.boat_damage_events
                .as_ref()
                .map_or(Some(damage), |listener| {
                    listener(crate::play::BoatDamageEvent {
                        blast: None,
                        hazard: None,
                        entity: original.id,
                        uuid: original.uuid,
                        kind: original.kind,
                        pose: original.pose,
                        passengers: original.passengers(),
                        occupant: original.occupant_snapshot(),
                        attacker: player,
                        damage,
                        pre: false,
                        destroy,
                        owner: owner.clone(),
                        chunk: chunk.clone(),
                    })
                })
        };
        let accepted = (bolt.is_none() || !boat.invulnerable)
            .then(|| event(damage, false))
            .flatten()
            .filter(|amount| amount.is_finite());
        if let Some(amount) = accepted {
            boat.damage = (boat.damage + amount * 10.).clamp(-f32::MAX, f32::MAX);
        } else if bolt.is_none() {
            return Ok(false);
        }
        let creative = player > 0
            && self
                .players
                .state(player)
                .is_some_and(|p| p.mode == GameMode::Creative);
        let mut destroy = accepted.is_some() && (creative || boat.damage > 40.);
        if destroy && event(boat.damage, true).is_none() {
            boat.damage = 40.;
            destroy = false;
        }
        let discard = destroy && creative && boat.damage <= 40.;
        if destroy
            && !discard
            && boat.charge.is_some()
            && boat.speed_squared() >= f64::from(0.01f32)
        {
            boat.ignite_on_destroy(self, &chunk, (shooter != [0; 16]).then_some(shooter))?;
            destroy = false;
        }
        let drop_hull = !discard && self.clock.rules().entity_drops;
        let removal = if destroy {
            let Some(removal) = boat.prepare_removal(self, chunks, live, ground, drop_hull)? else {
                return Ok(false);
            };
            Some(removal)
        } else {
            None
        };
        {
            // The caller holds the checkpoint guard across damage publication.
            let mut groups = self.boats.lock().unwrap();
            let Some(group) = groups.get_mut(&key) else {
                return Ok(false);
            };
            let Some(index) = group.iter().position(|b| original.matches_damage_target(b)) else {
                return Ok(false);
            };
            if let Some(removal) = removal {
                group.remove(index);
                if group.is_empty() {
                    groups.remove(&key);
                }
                drop(groups);
                removal.publish(self, ground);
            } else {
                if accepted.is_some() {
                    boat.hurt_dir = -boat.hurt_dir;
                    boat.hurt_time = 10;
                }
                group[index] = boat;
            }
        }
        if accepted.is_some() {
            Feedback::hit(&original, player, destroy && !discard).send(self, chunks);
        }
        Ok(accepted.is_some())
    }

    pub(in crate::play::world::mobs) fn command_vehicle(
        &self,
        chunks: &mut Chunks,
        ground: Option<&ground::Ground>,
        key: ChunkPos,
        target: crate::commands::data::Candidate,
        hit: &crate::play::game::command::mailbox::harm::Hit,
    ) -> io::Result<Option<bool>> {
        let Some(mut boat) = self.boats.lock().unwrap().get(&key).and_then(|group| {
            group
                .iter()
                .find(|b| b.id == target.id && b.uuid == target.uuid)
                .cloned()
        }) else {
            return Ok(None);
        };
        let (Some(owner), Some(ground), Some(loaded)) =
            (self.owner.upgrade(), ground, chunks.get(&key))
        else {
            return Ok(None);
        };
        let player = hit.cause_player().map(|t| t.actor.id);
        let event = |boat: &Boat, damage, destroy| {
            let (Some(listener), Some(attacker)) = (&self.boat_damage_events, player) else {
                return Some(damage);
            };
            let chunk = loaded.chunk.read().unwrap().clone();
            listener(crate::play::BoatDamageEvent {
                blast: None,
                hazard: None,
                entity: boat.id,
                uuid: boat.uuid,
                kind: boat.kind,
                pose: boat.pose,
                passengers: boat.passengers(),
                occupant: boat.occupant_snapshot(),
                attacker,
                damage,
                pre: false,
                destroy,
                owner: owner.clone(),
                chunk,
            })
        };
        let mut destroy = hit.kill;
        let mut damage = boat.damage;
        if !hit.kill {
            let Some(amount) = event(&boat, hit.amount, false) else {
                return Ok(Some(false));
            };
            damage = (damage + amount * 10.).min(f32::MAX);
            let ignites = boat.charge.is_some()
                && (crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                    .has("minecraft:is_fire")
                    || crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                        .has("minecraft:is_explosion"));
            if damage > 40. || ignites {
                if event(&boat, damage, true).is_none() {
                    damage = 40.;
                } else if ignites
                    || boat.charge.is_some() && boat.speed_squared() >= f64::from(0.01f32)
                {
                    let data = loaded.chunk.read().unwrap().clone();
                    boat.ignite_on_destroy(self, &data, hit.cause_player().map(|t| t.actor.uuid))?;
                } else {
                    destroy = true;
                }
            }
        }
        let removal = if destroy {
            let hull = !hit.kill && self.clock.rules().entity_drops;
            let Some(removal) = boat.prepare_removal(self, chunks, &owner, ground, hull)? else {
                return Ok(None);
            };
            Some(removal)
        } else {
            None
        };
        let source = if hit.kill { 0 } else { player.unwrap_or(-1) };
        let feedback = Feedback::hit(&boat, source, destroy);
        let _guard = self.rewards.read().unwrap();
        let mut groups = self.boats.lock().unwrap();
        let Some(group) = groups.get_mut(&key) else {
            return Ok(None);
        };
        let Some(index) = group.iter().position(|b| boat.matches_damage_target(b)) else {
            return Ok(None);
        };
        if let Some(removal) = removal {
            group.remove(index);
            if group.is_empty() {
                groups.remove(&key);
            }
            drop(groups);
            removal.publish(self, ground);
            drop(_guard);
            if !hit.kill
                && boat.chest.is_some()
                && self.clock.rules().entity_drops
                && let Some(direct) = hit.direct.as_ref().filter(|target| target.player.is_some())
            {
                self.anger_piglins(chunks, direct.actor.id, true);
            }
        } else {
            let hull = &mut group[index];
            hull.hurt_dir = -hull.hurt_dir;
            hull.hurt_time = 10;
            hull.damage = damage;
            hull.charge = boat.charge;
            hull.activations = boat.activations;
            drop(groups);
            drop(_guard);
        }
        feedback.send(self, chunks);
        Ok(Some(true))
    }
}
