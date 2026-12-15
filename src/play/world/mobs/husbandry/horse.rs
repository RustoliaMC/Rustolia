//! Equipment and donkey cargo are shared entity state. Commit their exchange
//! on the mount's owner using the same delivery claim as chest boats.
use super::*;
use crate::mobs::Horse;

type Slots = Vec<Option<Item>>;

impl Mob {
    pub(in crate::play::world) fn mount_equip_sound(&self, slot: usize) -> &'static str {
        if slot == 0 {
            return match self.kind {
                Kind::Pig => "minecraft:entity.pig.saddle",
                Kind::Strider => "minecraft:entity.strider.saddle",
                Kind::Camel => "minecraft:entity.camel.saddle",
                Kind::CamelHusk => "minecraft:entity.camel_husk.saddle",
                kind if kind.nautilus() && self.brain.eyes_in_water => {
                    "minecraft:item.nautilus_saddle_underwater_equip"
                }
                kind if kind.nautilus() => "minecraft:item.nautilus_saddle_equip",
                _ => "minecraft:entity.horse.saddle",
            };
        }
        if self.kind == Kind::HappyGhast {
            "minecraft:entity.happy_ghast.equip"
        } else if self.kind.nautilus() {
            "minecraft:item.armor.equip_nautilus"
        } else if self.kind.llama() {
            "minecraft:entity.llama.swag"
        } else {
            "minecraft:entity.horse.armor"
        }
    }

    pub(in crate::play) fn horse_slots(&self) -> impl Iterator<Item = &Option<Item>> {
        [&self.saddle, &self.horse.armor]
            .into_iter()
            .chain(&self.horse.slots)
    }
}

enum Edit {
    Hand(Item),
    Shear,
    Menu {
        uuid: [u8; 16],
        before: Slots,
        after: Slots,
    },
}

impl World {
    pub(in crate::play) fn shear_horse(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
    ) -> io::Result<bool> {
        self.edit_horse(view, actor, id, Edit::Shear)
    }

    pub(in crate::play) fn equip_horse(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        item: &Item,
    ) -> io::Result<bool> {
        self.edit_horse(view, actor, id, Edit::Hand(item.clone()))
    }

    pub(in crate::play) fn write_horse_contents(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        uuid: [u8; 16],
        before: Slots,
        after: Slots,
    ) -> io::Result<bool> {
        self.edit_horse(
            view,
            actor,
            id,
            Edit::Menu {
                uuid,
                before,
                after,
            },
        )
    }

    fn edit_horse(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        edit: Edit,
    ) -> io::Result<bool> {
        if self.copied() || self.ground.get().is_none() || self.mobs.get().is_none() {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let center = view.center;
        let (player, profile) = (actor.id, actor.profile_id);
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(false);
            };
            let margin = if matches!(edit, Edit::Menu { .. }) {
                4.
            } else {
                3.
            };
            let reach = margin + if creative { 5. } else { 3. };
            let Some((pos, index, mut mob)) = sim.target(chunks, center, id, eye, reach) else {
                return claim.respond(false);
            };
            if !live.owns(pos)
                || chunks[&pos].copied
                || if mob.kind == Kind::HappyGhast {
                    matches!(edit, Edit::Menu { .. })
                } else {
                    !(mob.kind.horse_family() || mob.kind.nautilus())
                        || (!mob.horse.tamed && !matches!(edit, Edit::Shear))
                }
            {
                return claim.respond(false);
            }
            let mounted = mob.passenger().is_some();
            let old_chest = mob.horse.chested;
            let previous: Slots = mob.horse_slots().cloned().collect();
            let mut equipped = previous.clone();
            let mut sheared = None;
            match edit {
                Edit::Shear => {
                    if mounted {
                        return claim.respond(false);
                    }
                    // Mob.attemptToShearEquipment walks EquipmentSlot.VALUES,
                    // where BODY precedes SADDLE. A bound item is skipped.
                    let Some(slot) = [1, 0].into_iter().find(|&slot| {
                        equipped[slot]
                            .as_ref()
                            .is_some_and(|s| creative || s.enchantment("binding_curse") == 0)
                    }) else {
                        return claim.respond(false);
                    };
                    sheared = Some((slot, equipped[slot].take().unwrap()));
                }
                Edit::Hand(mut item) => {
                    if (mounted && !mob.kind.camel() && !mob.kind.nautilus())
                        || crate::menu::metadata(&sim.registry, &item).is_err()
                    {
                        return claim.respond(false);
                    }
                    if item.id == "minecraft:chest"
                        && (matches!(mob.kind, Kind::Donkey | Kind::Mule) || mob.kind.llama())
                        && !old_chest
                    {
                        // AbstractChestedHorse.equipChest re-creates the container.
                        mob.horse.chested = true;
                        equipped
                            .resize(2 + usize::from(mob.horse.chest_columns(mob.kind)) * 3, None);
                    } else if !mob.baby()
                        && let Some(slot) = (0..2).find(|&slot| {
                            equipped[slot].is_none() && Horse::equippable(mob.kind, slot, &item)
                        })
                    {
                        item.count = 1;
                        equipped[slot] = Some(item);
                    } else {
                        return claim.respond(false);
                    }
                }
                Edit::Menu {
                    uuid,
                    before,
                    after,
                } => {
                    if uuid != mob.uuid
                        || before != previous
                        || after.len() != previous.len()
                        || mob.baby()
                        || (!creative
                            && (0..2).any(|slot| {
                                before[slot] != after[slot]
                                    && before[slot]
                                        .as_ref()
                                        .is_some_and(|item| item.enchantment("binding_curse") != 0)
                            }))
                    {
                        return claim.respond(false);
                    }
                    equipped = after;
                }
            }
            if !Horse::valid_slots(mob.kind, &equipped)
                || equipped.iter().flatten().any(|item| {
                    item.map_post_processing().is_some()
                        || crate::drops::stack_limit(item, &sim.registry).is_err()
                })
            {
                return claim.respond(false);
            }
            let mut rng = mob.brain.rng();
            let mut sound = None;
            if old_chest != mob.horse.chested {
                let key = if mob.kind.llama() {
                    "minecraft:entity.llama.chest"
                } else if mob.kind == Kind::Mule {
                    "minecraft:entity.mule.chest"
                } else {
                    "minecraft:entity.donkey.chest"
                };
                let pitch = (rng.next_float() - rng.next_float()) * 0.2 + 1.;
                sound = Some((key, pitch, rng.next_long()));
            }
            // Mob.createEquipmentSlotContainer retains the guaranteed drop
            // flag even on removal. LivingEntity sounds only on insertion.
            for slot in 0..2 {
                let key = mob.mount_equip_sound(slot);
                if equipped[slot].is_some() && previous[slot] != equipped[slot] {
                    if slot == 0 {
                        mob.saddle_drop = true;
                    } else {
                        mob.horse.armor_drop = true;
                    }
                    if mob.ticks > 0 {
                        sound = Some((key, 1., rng.next_long()));
                    }
                }
            }
            let checkpoint = sim.rewards.read().unwrap();
            let mut drops = Vec::new();
            if let Some((slot, item)) = sheared {
                let mut at = mob.pose.pos;
                at[1] += if mob.kind.camel() {
                    mob.camel_attachment(true, sim.clock.game_time())[1]
                } else {
                    mob.kind.seat_height()
                };
                drops = ground.prepare(chunks, ground::Source::Mob(at), vec![item])?;
                let key = if mob.kind == Kind::HappyGhast {
                    "minecraft:entity.happy_ghast.unequip"
                } else if slot == 1 && mob.kind.nautilus() {
                    "minecraft:item.armor.unequip_nautilus"
                } else if slot == 1 && mob.kind.llama() {
                    "minecraft:item.llama_carpet.unequip"
                } else if slot == 1 {
                    "minecraft:item.horse_armor.unequip"
                } else {
                    "minecraft:item.saddle.unequip"
                };
                sound = Some((key, 1., rng.next_long()));
            }
            mob.brain.random = rng.state().seed;
            mob.horse.slots = equipped.split_off(2);
            mob.horse.armor = equipped.pop().unwrap();
            mob.saddle = equipped.pop().unwrap();
            let mut committed = false;
            let origin = mob.pose.pos;
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(current) = state
                    .by_chunk
                    .get_mut(&pos)
                    .and_then(|group| Arc::make_mut(group).get_mut(index))
                    .filter(|m| m.id == id && m.uuid == mob.uuid && m.health > 0.)
                else {
                    return Ok(false);
                };
                *current = mob;
                committed = true;
                Ok(true)
            })?;
            if committed && !drops.is_empty() {
                ground.publish(drops);
            }
            drop(checkpoint);
            if committed && let Some((key, pitch, seed)) = sound {
                sim.sound_at(key, 6, origin, 1., pitch, seed);
            }
            Ok(())
        })
    }
}
