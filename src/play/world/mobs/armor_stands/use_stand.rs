use super::*;
use crate::play::{ArmorStandEvent, StandDeath};
use crate::protocol::{Packet, put_varint};

impl ArmorStand {
    fn clicked_slot(&self, y: f64) -> usize {
        let small = self.appearance.small();
        let y = if small { y * 2. } else { y };
        [
            (2usize, 0.1..0.1 + if small { 0.8 } else { 0.45 }),
            (
                4,
                (0.9 + if small { 0.3 } else { 0. })..0.9 + if small { 1. } else { 0.7 },
            ),
            (3, 0.4..0.4 + if small { 1. } else { 0.8 }),
            (5, 1.6..f64::INFINITY),
        ]
        .into_iter()
        .find(|(slot, range)| self.equipment[*slot].is_some() && range.contains(&y))
        .map(|(slot, _)| slot)
        .unwrap_or(usize::from(
            self.equipment[0].is_none() && self.equipment[1].is_some(),
        ))
    }

    fn slot(
        &self,
        registry: &RegistrySnapshot,
        item: Option<&Item>,
        y: f64,
    ) -> Result<usize, StandReply> {
        let bit = |slot: usize| [0, 5, 1, 2, 3, 4][slot];
        let disabled = |slot| {
            self.appearance.disabled & (1 << bit(slot)) != 0
                || slot < 2 && self.appearance.flags & StandAppearance::ARMS == 0
        };
        let index = if let Some(item) = item {
            if item.id == "minecraft:name_tag" {
                return Err(StandReply::Pass);
            }
            // LivingEntity.getEquipmentSlotForItem falls back to mainhand
            // when the item's normal equippable slot cannot be used.
            let proposed = crate::menu::metadata(registry, item)
                .map_err(|_| StandReply::Denied)?
                .equipment_slot
                .map(usize::from)
                .filter(|&s| s < 6 && !disabled(s))
                .unwrap_or(0);
            if disabled(proposed) {
                return Err(StandReply::Denied);
            }
            proposed
        } else {
            let clicked = self.clicked_slot(y);
            let index = if disabled(clicked) { 0 } else { clicked };
            if self.equipment[index].is_none() {
                return Err(StandReply::Pass);
            }
            index
        };
        let offset = if self.equipment[index].is_some() {
            8
        } else {
            16
        };
        if self.appearance.disabled & (1 << (bit(index) + offset)) != 0 {
            return Err(StandReply::Pass);
        }
        Ok(index)
    }

    fn swap(&mut self, slot: usize, held: Option<Item>, creative: bool) -> StandReply {
        let worn = &mut Arc::make_mut(&mut self.equipment)[slot];
        if let Some(mut stack) = held {
            if creative && worn.is_none() {
                stack.count = 1;
                *worn = Some(stack);
                return StandReply::Handled;
            }
            if stack.count > 1 {
                if worn.is_some() {
                    return StandReply::Pass;
                }
                let mut single = stack.clone();
                single.count = 1;
                *worn = Some(single);
                stack.count -= 1;
                return StandReply::Swap(Some(stack));
            }
            StandReply::Swap(worn.replace(stack))
        } else {
            StandReply::Swap(worn.take())
        }
    }

    pub(super) fn event(
        &self,
        chunks: &Chunks,
        sim: &Simulation,
        actor: &Actor<'_>,
        change: Change<'_>,
    ) -> bool {
        let Some(callback) = &sim.armor_stand_events else {
            return !matches!(change, Change::Damage(_))
                || !self.appearance.invisible
                || matches!(actor.cause, StandCause::Void);
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        let mut pos = self.pose.pos.map(|v| v.floor() as i32);
        let mut duration = None;
        let mut copy = self.appearance;
        let mut appearance = &mut copy;
        let (action, face, slot, damage, death) = match change {
            Change::Place(clicked, face, placed) => {
                pos = clicked;
                appearance = placed;
                (0, face, 0, 0., None)
            }
            Change::Equip(slot) => (1, 0, slot as u8, 0., None),
            Change::Damage(amount) => (2, 0, 0, amount, None),
            Change::Death(amount, death) => (3, 0, 0, amount, Some(death)),
            Change::Ignite(seconds, by_block) => {
                duration = Some(seconds);
                (if by_block { 4 } else { 5 }, 0, 0, 0., None)
            }
        };
        if let StandCause::Fire(contact)
        | StandCause::Campfire(contact)
        | StandCause::Lava(contact) = actor.cause
        {
            pos = contact;
        }
        let Some(loaded) = chunks.get(&ChunkPos::new(pos[0] >> 4, pos[2] >> 4)) else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        callback(ArmorStandEvent {
            entity: self.id,
            uuid: self.uuid,
            pose: self.pose,
            hands: std::array::from_fn(|i| self.equipment[i].clone()),
            armor: std::array::from_fn(|i| self.equipment[i + 2].clone()),
            appearance,
            health: self.health,
            fire_ticks: self.fire_ticks,
            cause: actor.cause,
            duration,
            player: actor.id,
            hand: actor.hand,
            held: actor.item.clone(),
            action,
            face,
            slot,
            pos,
            damage,
            death,
            chunk,
            owner,
        })
    }

    pub(super) fn death(
        &self,
        chunks: &Chunks,
        sim: &Simulation,
        ground: &ground::Ground,
        actor: &Actor<'_>,
        damage: f32,
        items: Vec<Item>,
        drop_stand: bool,
        rewards: &mut StandRewards,
    ) -> io::Result<bool> {
        let mut death = StandDeath { drops: items.clone(), experience: 0 };
        if !self.event(chunks, sim, actor, Change::Death(damage, &mut death)) {
            return Ok(false);
        }
        if sim.clock.rules().block_drops || death.drops != items {
            let mut items = death.drops;
            let mut pos = self.pose.pos.map(|x| x.floor() as i32);
            if drop_stand && !items.is_empty() {
                let stand = items.remove(0);
                rewards.items.extend(ground.prepare(chunks, ground::Source::Block(pos), vec![stand])?);
            }
            pos[1] += 1;
            rewards.items.extend(ground.prepare(chunks, ground::Source::Block(pos), items)?);
        }
        rewards.orbs.extend(ground.prepare_stand_experience(
            chunks, self.pose.pos, death.experience, self.uuid,
        )?);
        Ok(true)
    }

    pub(super) fn breaking(&self, sim: &Simulation) {
        let Some(particle) = sim
            .registry
            .id("minecraft:particle_type", "minecraft:block")
        else {
            return;
        };
        let Some(planks) = sim.registry.default_block_state("minecraft:oak_planks") else {
            return;
        };
        let mut payload = Vec::with_capacity(65);
        put_varint(&mut payload, particle as usize);
        put_varint(&mut payload, planks as usize);
        payload.extend([0, 0]);
        let mut origin = self.pose.pos;
        let scale = if self.appearance.small() { 0.5f32 } else { 1. };
        origin[1] += f64::from(scale) * HEIGHT * (2. / 3.);
        for value in origin {
            payload.extend(value.to_be_bytes());
        }
        for value in [
            0.125 * scale,
            1.975 / 4. * scale,
            0.125 * scale,
            0.05,
            0.05,
            0.05,
        ] {
            payload.extend(value.to_be_bytes());
        }
        payload.extend([10, 0]);
        sim.players.broadcast(
            origin,
            32.,
            Packet {
                id: PlayerEntities::LEVEL_PARTICLES,
                payload,
            },
        );
    }
}

pub(super) struct Actor<'a> {
    id: i32,
    hand: u8,
    item: Option<Item>,
    cause: StandCause<'a>,
}
impl<'a> Actor<'a> {
    pub(super) fn environment(cause: StandCause<'a>) -> Self {
        Self {
            id: -1,
            hand: 0,
            item: None,
            cause,
        }
    }
}
pub(super) enum Change<'a> {
    Place([i32; 3], u8, &'a mut StandAppearance),
    Equip(usize),
    Damage(f32),
    Death(f32, &'a mut StandDeath),
    Ignite(&'a mut f32, bool),
}

#[derive(Default)]
pub(super) struct StandRewards {
    items: Vec<crate::drops::GroundItem>,
    orbs: Vec<crate::experience::Orb>,
}

impl StandRewards {
    pub(super) fn extend(&mut self, other: Self) {
        self.items.extend(other.items);
        self.orbs.extend(other.orbs);
    }

    pub(super) fn publish(self, ground: &ground::Ground) {
        if !self.items.is_empty() {
            ground.publish(self.items);
        }
        ground.publish_prepared_orbs(self.orbs);
    }
}

pub(in crate::play::world::mobs) fn equip_sound(item: &Item) -> &'static str {
    match item
        .id
        .strip_prefix("minecraft:")
        .and_then(|s| s.split('_').next())
    {
        Some("elytra") => "minecraft:item.armor.equip_elytra",
        Some("turtle") => "minecraft:item.armor.equip_turtle",
        Some("leather") => "minecraft:item.armor.equip_leather",
        Some("chainmail") => "minecraft:item.armor.equip_chain",
        Some("copper") => "minecraft:item.armor.equip_copper",
        Some("iron") => "minecraft:item.armor.equip_iron",
        Some("golden") => "minecraft:item.armor.equip_gold",
        Some("diamond") => "minecraft:item.armor.equip_diamond",
        Some("netherite") => "minecraft:item.armor.equip_netherite",
        _ => "minecraft:item.armor.equip_generic",
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn stand(
        &self,
        center: ChunkPos,
        id: i32,
    ) -> Option<ArmorStand> {
        let stands = self.stands.lock().unwrap();
        if stands.is_empty() {
            return None;
        }
        grid(center)
            .filter_map(|key| stands.get(&key))
            .flatten()
            .find(|s| s.id == id)
            .cloned()
    }
}

impl World {
    pub(in crate::play) fn use_stand(
        &self,
        view: &View,
        slot: &roster::Slot,
        hand: u8,
        held: Option<&Item>,
        action: StandAction,
    ) -> io::Result<StandReply> {
        use StandReply::*;
        let Some(sim) = self.mobs.get() else {
            return Ok(Pass);
        };
        let center = view.center;
        let expected = match &action {
            StandAction::Place { .. } => None,
            StandAction::Use { i, .. } | StandAction::Hit { i, .. } => {
                let Some(stand) = sim.stand(center, *i) else {
                    return Ok(Pass);
                };
                Some(stand.uuid)
            }
        };
        if (self.copied() && !self.in_place_java()) || self.ground.get().is_none() {
            return Ok(Denied);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let protection = self.spawn_protection.clone();
        let profile = slot.profile_id;
        let actor = Actor {
            id: slot.id,
            hand,
            item: held.cloned(),
            cause: StandCause::Player,
        };
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some((eye, creative)) = sim.players.chest_viewer(actor.id, profile) else {
                return claim.respond(Denied);
            };
            let mut sound = None;
            let mut remove = false;
            let mut rewards = StandRewards::default();
            let mut stand = match action {
                StandAction::Place { clicked, face, yaw } => {
                    let Some(item) = &actor.item else {
                        return claim.respond(Denied);
                    };
                    if item.id != ID
                        || !yaw.is_finite()
                        || crate::menu::metadata(&sim.registry, item).is_err()
                        || (item.components().get(crate::anvil::CUSTOM_NAME).is_some()
                            && item.custom_name().is_none())
                    {
                        return claim.respond(Denied);
                    }
                    let Some(pos) = sim.stand_position(chunks, ground, clicked, face)? else {
                        return claim.respond(Denied);
                    };
                    let rotation = (((yaw.rem_euclid(360.) - 180.) + 22.5) / 45.).floor() * 45.;
                    let pose = EntityPose {
                        pos,
                        rotation: [rotation, 0.],
                        ..Default::default()
                    };
                    let mut stand = ArmorStand::new(sim.allocate()?, pose)?;
                    stand.name = item.custom_name();
                    stand.appearance = item.stand_appearance()?;
                    stand
                }
                StandAction::Use { i, .. } | StandAction::Hit { i, .. } => {
                    let Some(stand) = sim.stand(center, i).filter(|s| Some(s.uuid) == expected)
                    else {
                        return claim.respond(Denied);
                    };
                    if stand.appearance.marker() {
                        return claim.respond(Pass);
                    }
                    let b = stand.body();
                    let reach = match action {
                        StandAction::Hit { reach, .. } => reach,
                        _ if creative => 8.,
                        _ => 6.,
                    };
                    if (0..3)
                        .map(|i| (eye[i] - eye[i].clamp(b.min[i], b.max[i])).powi(2))
                        .sum::<f64>()
                        >= reach * reach
                    {
                        return claim.respond(Denied);
                    }
                    stand
                }
            };
            let key = stand.pose.chunk();
            let cell = stand.pose.pos.map(|v| v.floor() as i32);
            if !live.owns(key)
                || chunks.get(&key).is_none_or(|c| !sim.gameplay_editable(c))
                || protection
                    .as_ref()
                    .is_some_and(|p| p.applies(cell, profile))
            {
                return claim.respond(Denied);
            }
            let result = match action {
                StandAction::Place { clicked, face, .. } => {
                    let mut appearance = stand.appearance;
                    if !stand.event(
                        chunks,
                        sim,
                        &actor,
                        Change::Place(clicked, face, &mut appearance),
                    ) || !appearance.valid()
                    {
                        return claim.respond(Cancelled);
                    }
                    stand.appearance = appearance;
                    sound = Some(("minecraft:entity.armor_stand.place", 4, 0.75, 0.8));
                    Handled
                }
                StandAction::Use { y, .. } => {
                    let index = match stand.slot(&sim.registry, actor.item.as_ref(), y) {
                        Ok(index) => index,
                        Err(reply) => return claim.respond(reply),
                    };
                    if !stand.event(chunks, sim, &actor, Change::Equip(index)) {
                        return claim.respond(Handled);
                    }
                    let before = stand.equipment[index].clone();
                    let reply = stand.swap(index, actor.item, creative);
                    if matches!(reply, Pass) {
                        return claim.respond(Pass);
                    }
                    if stand.ticks > 0
                        && index >= 2
                        && let Some(item) = &stand.equipment[index]
                        && before.as_ref() != Some(item)
                    {
                        sound = Some((equip_sound(item), 6, 1., 1.));
                    }
                    reply
                }
                StandAction::Hit {
                    damage, may_build, ..
                } => {
                    if stand.invulnerable && !creative
                        || !stand.event(chunks, sim, &actor, Change::Damage(damage))
                        || !may_build
                    {
                        return claim.respond(Denied);
                    }
                    let now = sim.clock.game_time();
                    if !creative && now.wrapping_sub(stand.last_hit) > 5 {
                        stand.last_hit = now;
                        stand.wobble = stand.wobble.wrapping_add(1);
                    } else {
                        let mut items = Vec::new();
                        if !creative {
                            items.push(stand.stack()?);
                            items.extend(stand.equipment_drops());
                        }
                        remove = stand.death(chunks, sim, ground, &actor, damage, items, !creative, &mut rewards)?;
                        sound = Some(("minecraft:entity.armor_stand.break", 6, 1., 1.));
                    }
                    Handled
                }
            };
            let origin = stand.pose.pos;
            let guard = sim.rewards.read().unwrap();
            let mut committed = false;
            claim.commit(|| {
                let mut all = sim.stands.lock().unwrap();
                if expected.is_none() {
                    all.entry(key).or_default().push(stand.clone());
                } else {
                    let Some(group) = all.get_mut(&key) else {
                        return Ok(Denied);
                    };
                    let Some(index) = group
                        .iter()
                        .position(|s| s.id == stand.id && s.uuid == stand.uuid)
                    else {
                        return Ok(Denied);
                    };
                    if remove {
                        group.remove(index);
                        if group.is_empty() {
                            all.remove(&key);
                        }
                    } else {
                        group[index] = stand.clone();
                    }
                }
                committed = true;
                Ok(result)
            })?;
            if committed {
                rewards.publish(ground);
            }
            drop(guard);
            if committed && let Some((cue, category, volume, pitch)) = sound {
                if !stand.silent {
                    sim.play_sound(cue, category, origin, volume, pitch);
                }
                if matches!(action, StandAction::Hit { .. }) {
                    stand.breaking(sim);
                }
            }
            Ok(())
        })
    }
}
