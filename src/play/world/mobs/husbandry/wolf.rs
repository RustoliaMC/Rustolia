//! Wolf and cat interactions share TamableAnimal ownership, collar events,
//! and orders. Their sit goals change the synchronized pose independently.
use super::*;

pub(in crate::play) enum PetReply {
    Order,
    CorrectCollar { color: u8, spent: bool },
    Shear,
    Spend { predicted: bool },
}

fn cat_eat(mob: &Mob) -> &'static str {
    if mob.baby() {
        "minecraft:entity.baby_cat.eat"
    } else if mob.cat.sound == "minecraft:royal" {
        "minecraft:entity.cat_royal.eat"
    } else {
        "minecraft:entity.cat.eat"
    }
}

fn order(mob: &mut Mob, sit: bool) {
    mob.wolf.sitting = sit;
    if mob.kind == Kind::Cat {
        return;
    }
    mob.brain.prey = None;
    mob.brain.target = None;
    mob.brain.unseen_ticks = 0;
    mob.brain.path.clear();
    mob.brain.repath_delay = 0;
}

impl Simulation {
    fn pet_event(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        player: [u8; 16],
        color: Option<u8>,
    ) -> Option<u8> {
        let Some(handler) = &self.wolf_events else {
            return Some(color.unwrap_or_default());
        };
        handler(self.wolf_event_snapshot(chunks, mob, Some(player))?, color).filter(|c| *c < 16)
    }

    pub(super) fn try_tame_pet(&self, chunks: &Chunks, mob: &mut Mob, player: [u8; 16]) {
        let mut rng = mob.brain.rng();
        let chance = if mob.kind == Kind::Parrot { 10 } else { 3 };
        let tamed =
            rng.next_bounded(chance) == 0 && self.pet_event(chunks, mob, player, None).is_some();
        mob.brain.random = rng.state().seed;
        if tamed {
            if mob.kind.nautilus() {
                mob.horse.owner = Some(player);
                mob.horse.tamed = true;
                mob.stop_nautilus_charge();
                mob.brain.target = None;
                mob.brain.path.clear();
            } else {
                mob.wolf.owner = Some(player);
            }
            self.players.tamed(player, mob);
            if mob.kind == Kind::Wolf {
                mob.health = mob.max_health();
            }
            if mob.kind != Kind::Parrot && !mob.kind.nautilus() {
                order(mob, true);
            }
            mob.wolf.tame_sequence = mob.wolf.tame_sequence.wrapping_add(1);
        } else {
            mob.wolf.smoke_sequence = mob.wolf.smoke_sequence.wrapping_add(1);
        }
    }
}

impl World {
    pub(in crate::play) fn use_pet(
        &self,
        view: &View,
        actor: &roster::Slot,
        id: i32,
        hand: Option<&Item>,
        action: Option<AnimalAction>,
        offhand: bool,
    ) -> io::Result<Option<PetReply>> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(None);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let center = view.center;
        let (player, profile) = (actor.id, actor.profile_id);
        let hook = hand
            .filter(|item| {
                Kind::Wolf.is_food(&item.id)
                    || Kind::Cat.is_food(&item.id)
                    || Kind::Panda.is_food(&item.id)
            })
            .and_then(|food| love::Hook::food(self, player, offhand, food));
        let hand = hand.cloned();
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(player, profile) else {
                return claim.respond(None);
            };
            let Some((pos, index, mut mob)) =
                sim.target(chunks, center, id, eye, if creative { 8. } else { 6. })
            else {
                return claim.respond(None);
            };
            if !live.owns(pos)
                || !sim.gameplay_editable(&chunks[&pos])
                || !matches!(
                    mob.kind,
                    Kind::Wolf | Kind::Cat | Kind::Ocelot | Kind::Parrot | Kind::Panda
                )
            {
                return claim.respond(None);
            }
            let owner = mob.wolf.owner == Some(profile);
            let item = hand.as_ref().map_or("", |item| item.id.as_str());
            let mut sound = None;
            let mut removed = None;
            let mut equip_seed = None;
            let spend = PetReply::Spend { predicted: true };
            let cat = mob.kind == Kind::Cat;
            let mut pitch = 1.;
            let reply = if mob.kind == Kind::Ocelot {
                if !Kind::Ocelot.is_food(item) {
                    return claim.respond(None);
                }
                // Ocelot.mobInteract falls through to Animal when it isn't
                // tempted or the player is three or more blocks away.
                if !mob.cat.trusting
                    && mob.brain.tempted.is_some()
                    && sim.players.mob_targets().iter().any(|p| {
                        p.id == player
                            && (0..3)
                                .map(|i| (mob.pose.pos[i] - p.pos[i]).powi(2))
                                .sum::<f64>()
                                < 9.
                    })
                {
                    let mut random = mob.brain.rng();
                    let trust = random.next_bounded(3) == 0
                        && sim.pet_event(chunks, &mob, profile, None).is_some();
                    mob.brain.random = random.state().seed;
                    if trust {
                        mob.cat.trusting = true;
                        mob.cat.threat = None;
                        mob.cat.fleeing = false;
                        mob.wolf.tame_sequence = mob.wolf.tame_sequence.wrapping_add(1);
                    } else {
                        mob.wolf.smoke_sequence = mob.wolf.smoke_sequence.wrapping_add(1);
                    }
                    spend
                } else {
                    let predicted = mob.baby();
                    if !love::feed(hook, chunks, &mut mob, profile) {
                        return claim.respond(None);
                    }
                    PetReply::Spend { predicted }
                }
            } else if mob.kind == Kind::Panda {
                let Some(panda) = mob.panda.as_deref() else {
                    return claim.respond(None);
                };
                let water = mob.immersion(&sim.registry, &|x, y, z| {
                    let chunk = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
                    let data = chunk.chunk.read().unwrap();
                    sim.registry.block_id(data.block(x, y, z)?)
                })[0]
                    > 0.;
                if panda.variant() == 2 && !water && sim.clock.climate().1.is_thundering() {
                    return claim.respond(None);
                }
                if panda.flags & 16 != 0 {
                    mob.panda.as_mut().unwrap().flags &= !16;
                    PetReply::Order
                } else if !Kind::Panda.is_food(item) {
                    return claim.respond(None);
                } else {
                    // Bamboo calms a retaliating panda. An adult already in
                    // love or on cooldown sits down to eat the new stalk.
                    let sitting = panda.flags & 8 != 0;
                    mob.brain.prey = None;
                    mob.brain.pursuing = false;
                    if mob.baby() || mob.age == 0 && mob.in_love <= 0 {
                        if !love::feed(hook, chunks, &mut mob, profile) {
                            return claim.respond(None);
                        }
                    } else {
                        if sitting || water {
                            return claim.respond(None);
                        }
                        if !creative {
                            removed = mob.mouth.take().map(|stack| *stack);
                        }
                        mob.mouth = Some(Box::new(Item::new(item, 1)?));
                        mob.mouth_drop = false;
                        let panda = mob.panda.as_mut().unwrap();
                        panda.flags |= 8;
                        panda.eat = 1;
                    }
                    spend
                }
            } else if mob.kind == Kind::Parrot {
                if mob.wolf.owner.is_none() && Kind::Chicken.is_food(item) {
                    if !mob.silent {
                        let mut rng = mob.brain.rng();
                        pitch += (rng.next_float() - rng.next_float()) * 0.2;
                        mob.brain.random = rng.state().seed;
                        sound = Some("minecraft:entity.parrot.eat");
                    }
                    sim.try_tame_pet(chunks, &mut mob, profile);
                    spend
                } else if item == "minecraft:cookie" {
                    sim.conversion_buff(chunks, &mut mob, crate::effects::Kind::Poison, 900)?;
                    if creative || !mob.invulnerable {
                        if creative {
                            mob.creative_hit(&sim.registry, f32::MAX, [0.; 2], player);
                        } else {
                            mob.hurt(&sim.registry, f32::MAX, [0.; 2], Some(player));
                        }
                        mob.kill_credit = Some((profile, 100));
                    }
                    spend
                } else if owner && mob.pose.grounded {
                    let sit = !mob.wolf.sitting;
                    order(&mut mob, sit);
                    PetReply::Order
                } else {
                    return claim.respond(None);
                }
            } else if cat && mob.kind.is_food(item) && mob.wolf.owner.is_none() {
                sim.try_tame_pet(chunks, &mut mob, profile);
                mob.persistent = true;
                sound = Some(cat_eat(&mob));
                spend
            } else if cat && owner && mob.kind.is_food(item) && mob.health < mob.max_health() {
                // Cod and salmon both have nutrition two. Cat heals by
                // nutrition once, where Wolf heals by twice that value.
                sim.regain(chunks, &mut mob, 2., "EATING");
                sound = Some(cat_eat(&mob));
                spend
            } else if !cat
                && owner
                && matches!(action, Some(AnimalAction::Shear(false)))
                && mob
                    .wolf
                    .armor
                    .as_ref()
                    .is_some_and(|a| creative || a.enchantment("binding_curse") == 0)
            {
                // Entity.interact handles equipment before Wolf.mobInteract.
                removed = mob.wolf.armor.take();
                sound = Some("minecraft:item.armor.unequip_wolf");
                PetReply::Shear
            } else if !cat
                && item == "minecraft:bone"
                && mob.wolf.owner.is_none()
                && mob.wolf.anger_end <= sim.clock.game_time()
            {
                sim.try_tame_pet(chunks, &mut mob, profile);
                PetReply::Spend { predicted: false }
            } else if !cat
                && let Some(nutrition) = Kind::wolf_nutrition(item)
                && mob.wolf.owner.is_some()
                && mob.health < mob.max_health()
            {
                sim.regain(chunks, &mut mob, f64::from(2 * nutrition), "EATING");
                spend
            } else if let Some(AnimalAction::Dye(color)) = action
                && owner
                && (!cat || color != mob.wolf.collar)
            {
                if color == mob.wolf.collar {
                    return claim.respond(None);
                }
                let Some(dye) = sim.pet_event(chunks, &mob, profile, Some(color)) else {
                    return claim.respond(Some(PetReply::CorrectCollar {
                        color: mob.wolf.collar,
                        spent: false,
                    }));
                };
                mob.wolf.collar = dye;
                mob.persistent |= cat;
                if color == dye {
                    spend
                } else {
                    PetReply::CorrectCollar {
                        color: dye,
                        spent: true,
                    }
                }
            } else if !cat
                && owner
                && item == "minecraft:wolf_armor"
                && !mob.baby()
                && mob.wolf.armor.is_none()
            {
                let armor = hand.as_ref().unwrap();
                if armor.count != 1
                    || armor.map_post_processing().is_some()
                    || !crate::menu::metadata(&sim.registry, armor)
                        .is_ok_and(|m| armor.damage() < m.max_damage)
                {
                    return claim.respond(None);
                }
                mob.wolf.armor = hand;
                mob.wolf.armor_drop = true;
                if mob.ticks > 0 {
                    let mut rng = mob.brain.rng();
                    equip_seed = Some(rng.next_long());
                    mob.brain.random = rng.state().seed;
                }
                spend
            } else if !cat
                && owner
                && item == "minecraft:armadillo_scute"
                && mob.wolf.seated
                && let Some(armor) = mob
                    .wolf
                    .armor
                    .as_mut()
                    .filter(|it| !it.unbreakable() && it.damage() > 0)
            {
                let max = crate::menu::metadata(&sim.registry, armor)?.max_damage;
                armor.set_damage(armor.damage().saturating_sub(max / 8))?;
                sound = Some("minecraft:item.wolf_armor.repair");
                spend
            } else if mob.kind.is_food(item)
                && ((mob.age == 0 && mob.in_love <= 0) || (mob.baby() && !mob.age_locked))
            {
                let predicted = mob.baby();
                if !love::feed(hook, chunks, &mut mob, profile) {
                    return claim.respond(None);
                }
                if cat {
                    mob.persistent |= !owner;
                    sound = Some(cat_eat(&mob));
                }
                PetReply::Spend { predicted }
            } else if owner {
                let sit = !mob.wolf.sitting;
                order(&mut mob, sit);
                PetReply::Order
            } else {
                return claim.respond(None);
            };
            sim.check_mob_protection(chunks, &mut mob);
            let origin = mob.pose.pos;
            let guard =
                (removed.is_some() || mob.health <= 0.).then(|| sim.rewards.read().unwrap());
            let drops = if let Some(held) = removed {
                // EntityTypes.WOLF passenger attachment, as used by Mob.shearItem.
                let [x, y, z] = origin;
                let at = if mob.kind == Kind::Wolf {
                    [x, y + 0.81875, z - 0.0625]
                } else {
                    origin
                };
                ground.prepare(chunks, ground::Source::Mob(at), vec![held])?
            } else {
                Vec::new()
            };
            let mut committed = false;
            claim.commit(|| {
                if mob.health <= 0. {
                    sim.loot(chunks, ground, [&mut mob])?;
                    sim.hit_sound(&mut mob);
                }
                let mut state = sim.state.lock().unwrap();
                let Some(current) = state
                    .by_chunk
                    .get_mut(&pos)
                    .and_then(|group| Arc::make_mut(group).get_mut(index))
                    .filter(|m| m.id == id && m.uuid == mob.uuid && m.health > 0.)
                else {
                    return Ok(None);
                };
                *current = mob;
                committed = true;
                Ok(Some(reply))
            })?;
            if committed && !drops.is_empty() {
                ground.publish(drops);
            }
            drop(guard);
            if committed {
                if let Some(cue) = sound {
                    sim.play_sound(cue, 6, origin, 1., pitch);
                }
                if let Some(seed) = equip_seed {
                    sim.sound_at("minecraft:item.armor.equip_wolf", 6, origin, 1., 1., seed);
                }
            }
            Ok(())
        })
    }
}
