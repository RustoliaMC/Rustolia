//! Use-item requests are consumed once. The entity owner's tick counter
//! advances the use even when the client sends no more packets.
use super::*;
use crate::consumption::{Hand, UseTick, flags_packet};
use crate::play::EffectCause;
use crate::play::roster::player_state::ItemUse;

mod boat;
mod bow;
mod brush;
mod bundle;
mod cooldowns;
mod crossbow;
mod instruments;
mod interact;
mod sounds;
mod spear;
mod surface;
mod trident;

pub(super) use interact::ClickedItem;

// Blocking and consuming share a single active hand, including release,
// hand swaps, held slot changes, and interruptions by block interaction.
pub(super) enum Active {
    Consume(Box<crate::consumption::ActiveUse>),
    // LivingEntity.startUsingItem also accepts stacks with no right-click action.
    Forced {
        hand: Hand,
        id: String,
        duration: i32,
        elapsed: i32,
    },
    Spyglass {
        hand: Hand,
        elapsed: u16,
    },
    Horn {
        hand: Hand,
        elapsed: i32,
        duration: i32,
    },
    Spear(Box<spear::Charge>),
    Trident {
        hand: Hand,
        elapsed: u32,
    },
    Bow {
        hand: Hand,
        elapsed: u32,
    },
    Crossbow {
        hand: Hand,
        elapsed: u32,
    },
    Brush {
        hand: Hand,
        elapsed: u16,
    },
    Bundle {
        hand: Hand,
        id: String,
        elapsed: u16,
    },
    Block {
        hand: Hand,
        elapsed: u32,
        guard: shield::Guard,
    },
}

impl Active {
    fn duration(&self) -> i32 {
        match self {
            Self::Consume(used) => used.consumable().ticks,
            Self::Horn { duration, .. } | Self::Forced { duration, .. } => *duration,
            Self::Brush { .. } | Self::Bundle { .. } => 200,
            Self::Spyglass { .. } => 1200,
            _ => 72_000,
        }
    }

    fn set_remaining(&mut self, ticks: i32) {
        let elapsed = (self.duration() - ticks).max(0);
        match self {
            Self::Consume(used) => used.set_remaining(ticks),
            Self::Spear(charge) => charge.charge_ticks = elapsed,
            Self::Horn { elapsed: used, .. } | Self::Forced { elapsed: used, .. } => *used = elapsed,
            Self::Spyglass { elapsed: used, .. }
            | Self::Brush { elapsed: used, .. }
            | Self::Bundle { elapsed: used, .. } => *used = elapsed as u16,
            Self::Bow { elapsed: used, .. }
            | Self::Crossbow { elapsed: used, .. }
            | Self::Trident { elapsed: used, .. }
            | Self::Block { elapsed: used, .. } => *used = elapsed as u32,
        }
    }

    fn sword(&self) -> bool {
        matches!(
            self,
            Self::Block {
                guard: shield::Guard::Sword(_),
                ..
            }
        )
    }

    pub(super) fn hand(&self) -> Hand {
        match self {
            Self::Consume(active) => active.hand(),
            Self::Spear(charge) => charge.hand,
            Self::Block { hand, .. }
            | Self::Forced { hand, .. }
            | Self::Spyglass { hand, .. }
            | Self::Horn { hand, .. }
            | Self::Brush { hand, .. }
            | Self::Bundle { hand, .. }
            | Self::Bow { hand, .. }
            | Self::Crossbow { hand, .. }
            | Self::Trident { hand, .. } => *hand,
        }
    }

    /// Release is sent only for the same item. A replacement by another
    /// item in this slot simply stops the previous use.
    pub(super) fn elapsed_for(&self, item: &Item) -> Option<i32> {
        match self {
            Self::Consume(active) => active.elapsed_for(item),
            Self::Forced { id, elapsed, .. } if item.id == *id => Some(*elapsed),
            Self::Spear(charge) if charge.matches(item) => Some(charge.charge_ticks),
            Self::Block { guard, elapsed, .. } if guard.equipped(Some(item)) => {
                Some(*elapsed as i32)
            }
            Self::Trident { elapsed, .. } if item.id == "minecraft:trident" => {
                Some(*elapsed as i32)
            }
            Self::Bow { elapsed, .. } if item.id == "minecraft:bow" => Some(*elapsed as i32),
            Self::Crossbow { elapsed, .. } if item.id == "minecraft:crossbow" => {
                Some(*elapsed as i32)
            }
            Self::Brush { elapsed, .. } if item.id == "minecraft:brush" => {
                Some(i32::from(*elapsed))
            }
            Self::Bundle { id, elapsed, .. } if item.id == *id => Some(i32::from(*elapsed)),
            Self::Spyglass { elapsed, .. } if item.id == instruments::SPYGLASS => {
                Some(i32::from(*elapsed))
            }
            Self::Horn { elapsed, .. } if item.id == Item::HORN => Some(*elapsed),
            _ => None,
        }
    }
}

fn request(mut data: &[u8]) -> io::Result<(Hand, i32, [f32; 2])> {
    let hand = match varint(&mut data, 5)? {
        0 => Hand::Main,
        1 => Hand::Off,
        _ => return Err(invalid("unknown item hand")),
    };
    let sequence = varint(&mut data, 5)? as i32;
    let mut rotation = [0.; 2];
    for angle in &mut rotation {
        let degrees = f32::from_be_bytes(read(&mut data)?);
        if !degrees.is_finite() {
            return Err(invalid("invalid item rotation"));
        }
        *angle = degrees % 360.;
        if *angle >= 180. {
            *angle -= 360.;
        }
        if *angle < -180. {
            *angle += 360.;
        }
    }
    // Entity.absSnapRotationTo clamps pitch after wrapping the packet angles.
    rotation[1] = rotation[1].clamp(-90., 90.);
    end(data)?;
    Ok((hand, sequence, rotation))
}

impl Player {
    pub(super) fn plugin_item_use(&self) -> Option<ItemUse> {
        let (active, _) = self.life.active.as_ref()?;
        let hand = active.hand();
        let held = self.inventory[self.hand_slot(hand)].as_ref()?;
        let duration = active.duration();
        let elapsed = active.elapsed_for(held)?;
        Some(ItemUse {
            offhand: hand == Hand::Off,
            duration,
            remaining: duration.saturating_sub(elapsed),
            block_delay: if self.has_transient_items() {
                None
            } else {
                shield::blocking_delay(active, held)
            },
        })
    }

    // startUsingItem bypasses right-click actions and their hunger/ammunition gates.
    // Release, cancellation and completion still operate on the ordinary active hand.
    pub(super) fn plugin_start_use(
        &mut self,
        session: &mut Session<'_>,
        request: ItemUse,
    ) -> io::Result<()> {
        if self.life.active.is_some() || self.dead() || self.has_transient_items()
            || self.abilities.mode == GameMode::Spectator
        {
            return Ok(());
        }
        let hand = if request.offhand { Hand::Off } else { Hand::Main };
        let slot = self.hand_slot(hand);
        let Some(stack) = self.inventory[slot].as_ref() else { return Ok(()) };
        if self.on_item_cooldown(stack) {
            return self.correct_item_cooldown(session, stack);
        }
        let active = match stack.id.as_str() {
            instruments::SPYGLASS | Item::HORN => return self.begin_instrument(session, hand, slot),
            "minecraft:bow" => Active::Bow { hand, elapsed: 0 },
            "minecraft:crossbow" => Active::Crossbow { hand, elapsed: 0 },
            "minecraft:trident" => Active::Trident { hand, elapsed: 0 },
            "minecraft:brush" => Active::Brush { hand, elapsed: 0 },
            _ if stack.is_bundle() => Active::Bundle { hand, elapsed: 0, id: stack.id.clone() },
            _ if let Some(charge) = spear::Charge::start(hand, stack) => Active::Spear(charge),
            _ if let Some(used) = session.consumables.and_then(|table| {
                table.start_with_brewing(hand, stack, 0, false, session.world.brewing().map(Arc::as_ref))
            }) => Active::Consume(Box::new(used)),
            _ if let Some(guard) = shield::Guard::for_item(
                stack,
                session.registry,
                session.world.combat_settings().imitate_sword_blocking,
            ) =>
            {
                Active::Block {
                    hand,
                    elapsed: 0,
                    guard,
                }
            }
            _ => Active::Forced {
                hand,
                id: stack.id.clone(),
                duration: request.duration,
                elapsed: 0,
            },
        };
        if active.sword() {
            self.sync_inventory_hand(session, slot, true)?;
        }
        self.life.active = Some((active, Instant::now()));
        self.use_flags(session, hand, true)
    }

    pub(super) fn plugin_remaining(&mut self, ticks: i32) {
        if let Some((active, started)) = &mut self.life.active {
            active.set_remaining(ticks);
            *started = Instant::now();
        }
    }

    pub(super) fn hand_slot(&self, hand: Hand) -> usize {
        match hand {
            Hand::Main => self.selected,
            Hand::Off => 40,
        }
    }

    fn use_flags(&mut self, session: &mut Session<'_>, hand: Hand, active: bool) -> io::Result<()> {
        self.life.flags = hand.living_flags(self.life.flags, active);
        session
            .conn
            .send(101, &flags_packet(session.slot.id, self.life.flags))?;
        if active {
            self.life.quiet_use = self.inventory[self.hand_slot(hand)]
                .as_ref()
                .is_some_and(|item| !crate::consumption::custom::use_vibrations(item));
        }
        if self.life.quiet_use {
            if !active {
                self.life.quiet_use = false;
            }
            return Ok(());
        }
        let event = if active {
            "minecraft:item_interact_start"
        } else {
            "minecraft:item_interact_finish"
        };
        session
            .world
            .player_game_event(session.slot.id, self.pose.pos, event)
    }

    pub(super) fn use_item(&mut self, session: &mut Session<'_>, data: &[u8]) -> io::Result<()> {
        let (hand, sequence, rotation) = request(data)?;
        if !self.client_load.ready() {
            return Ok(());
        }
        let slot = self.hand_slot(hand);
        if sequence < 0 {
            session
                .packet_diagnostics
                .rejected(PacketOutcome::Resync, "negative item sequence");
            return self.force_held_slot(session, slot);
        }
        if self.inventory[slot].is_some() {
            self.pose.rotation = rotation;
            let custom_use = self.inventory[slot].as_ref().is_some_and(|item| {
                item.components()
                    .get(crate::consumption::custom::USE)
                    .is_some()
            });
            if !self.dead()
                && self.allow_item_request(session, hand, slot)?
                && self.abilities.mode != GameMode::Spectator
                && !self.inventory[slot]
                    .as_ref()
                    .is_some_and(|item| self.on_item_cooldown(item))
                && !self.open_book(session, hand, slot)?
                && !self.use_empty_map(session, slot)?
                && !self.use_bucket(session, hand, slot)?
                && !self.use_liquid_spawn_egg(session, slot)?
                && !self.place_on_water(session, slot)?
                && !self.use_boat(session, slot)?
                && !self.use_firework(session, slot)?
                && !self.use_fishing_rod(session, slot)?
                && !self.use_throwable(session, slot)?
                && !self.use_steering_stick(session, slot)?
                && (custom_use || !self.use_equipment(session, slot)?)
                && let Some(stack) = self.inventory[slot].as_ref()
                && crate::drops::stack_limit(stack, session.registry).is_ok()
                && !self.has_transient_items()
                && self.life.active.is_none()
            {
                let active = if matches!(stack.id.as_str(), instruments::SPYGLASS | Item::HORN) {
                    self.begin_instrument(session, hand, slot)?;
                    None
                } else if stack.id.ends_with("_spear") && !self.waiting {
                    spear::Charge::start(hand, stack).map(Active::Spear)
                } else if stack.id == "minecraft:trident" {
                    self.can_draw_trident(session, stack)?
                        .then_some(Active::Trident { hand, elapsed: 0 })
                } else if stack.id == "minecraft:bow" {
                    (!self.waiting && self.ready_projectile(session, slot)?.is_some())
                        .then_some(Active::Bow { hand, elapsed: 0 })
                } else if stack.id == "minecraft:crossbow" {
                    self.use_crossbow(session, hand)?
                } else if stack.is_bundle() {
                    crate::drops::stack_limit(stack, session.registry)
                        .is_ok()
                        .then(|| Active::Bundle {
                            hand,
                            id: stack.id.clone(),
                            elapsed: 0,
                        })
                } else if !custom_use
                    && let Some(guard) = shield::Guard::for_item(
                        stack,
                        session.registry,
                        session.world.combat_settings().imitate_sword_blocking,
                    )
                {
                    Some(Active::Block {
                        hand,
                        elapsed: 0,
                        guard,
                    })
                } else {
                    session
                        .consumables
                        .and_then(|table| {
                            table.start_with_brewing(
                                hand,
                                stack,
                                self.life.state.food,
                                self.abilities.mode == GameMode::Creative,
                                session.world.brewing().map(Arc::as_ref),
                            )
                        })
                        .map(|used| Active::Consume(Box::new(used)))
                };
                if let Some(active) = active {
                    if active.sword() {
                        self.sync_inventory_hand(session, slot, true)?;
                    }
                    let instant =
                        matches!(&active, Active::Consume(use_item) if use_item.remaining() == 0);
                    self.life.active = Some((active, Instant::now()));
                    if instant {
                        self.tick_use(session)?;
                    } else {
                        self.use_flags(session, hand, true)?;
                    }
                }
            }
        } else if !self.dead() {
            self.pose.rotation = rotation;
            self.allow_item_request(session, hand, slot)?;
        }
        let mut ack = Vec::new();
        put_varint(&mut ack, sequence as usize);
        session.conn.send(4, &ack)
    }

    // Only the explicit RELEASE_USE_ITEM action discharges a drawn bow.
    // Inventory changes, death and world handoff only clear the use flags.
    pub(super) fn release_item(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let Some((mut active, _)) = self.life.active.take() else {
            return Ok(());
        };
        let slot = self.hand_slot(active.hand());
        if let Active::Consume(used) = &mut active
            && let (Some(table), Some(item)) = (session.consumables, self.inventory[slot].as_ref())
        {
            used.refresh_stack(table, item, session.world.brewing().map(Arc::as_ref));
        }
        let Some((item, elapsed)) = self.inventory[slot]
            .as_ref()
            .and_then(|item| active.elapsed_for(item).map(|elapsed| (item, elapsed)))
        else {
            return self.finish_use(session, &active);
        };
        self.life.quiet_use = !crate::consumption::custom::use_vibrations(item);
        if session.controls.is_some() {
            self.life_event(
                session,
                PlayerControl::StopUsingItem {
                    item: item.clone(),
                    elapsed,
                },
            )?;
        }
        // Crossbows load on the charge tick. Release must not retry a veto.
        if let Active::Bow { hand, elapsed } = active {
            self.release_bow(session, hand, elapsed)?
        } else if let Active::Trident { hand, elapsed } = active {
            self.release_trident(session, hand, elapsed)?
        } else if matches!(active, Active::Spyglass { .. }) {
            let item = item.clone();
            self.spyglass_sound(session, "minecraft:item.spyglass.stop_using")?;
            self.after_item_use(session, &item, None)?;
        }
        self.finish_use(session, &active)
    }

    pub(super) fn cancel_use(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if let Some((active, _)) = self.life.active.take() {
            self.finish_use(session, &active)?;
        }
        Ok(())
    }

    fn finish_use(&mut self, session: &mut Session<'_>, active: &Active) -> io::Result<()> {
        if active.sword() {
            self.sync_inventory_hand(session, self.hand_slot(active.hand()), false)?;
        }
        self.use_flags(session, active.hand(), false)
    }

    fn veto_consumption(&mut self, session: &mut Session<'_>, active: &Active) -> io::Result<()> {
        let hand = active.hand();
        // Consumable.cancelUsingItem bundles the active effects again,
        // including an empty bundle when there is nothing to restore.
        if let Active::Consume(active) = active {
            session.conn.send(0, &[])?;
            for kind in active.veto_removals() {
                session.conn.send(
                    crate::effects::REMOVE_MOB_EFFECT,
                    &kind.remove_packet(session.slot.id, session.registry)?,
                )?;
            }
            for effect in self.life.effects.iter() {
                let packet = effect.packet(session.slot.id, session.registry, false)?;
                session
                    .conn
                    .send(crate::effects::UPDATE_MOB_EFFECT, &packet)?;
            }
            session.conn.send(0, &[])?;
        }
        self.force_held_slot(session, self.hand_slot(hand))?;
        self.life.sent = None;
        self.sync_health(session)?;
        self.use_flags(session, hand, false)?;
        session.refresh(self)
    }

    /// A Saturation pulse has no source stack. Both routes use the same
    /// food-level event and resend health even when the change is vetoed.
    pub(super) fn add_food(
        &mut self,
        session: &mut Session<'_>,
        nutrition: i32,
        food: Option<(f32, Item)>,
    ) -> io::Result<()> {
        let old = self.life.state.food;
        let proposed = old.saturating_add(nutrition);
        let saturation = food.as_ref().map(|(points, _)| *points);
        let level = if session.controls.is_some() {
            let response = self.life_event(
                session,
                PlayerControl::Food {
                    level: proposed,
                    item: food.map(|(_, item)| item),
                },
            )?;
            match (response.cancelled, response.life) {
                (false, Some(LifeChange::Food(level))) => Some(level),
                (false, None) => Some(proposed),
                _ => None,
            }
        } else {
            Some(proposed)
        };
        if let Some(level) = level {
            let change = level.saturating_sub(old);
            // FoodData.eat(int, 1.0F) computes saturation before clamping
            // the level. FoodProperties supplies saturation directly.
            self.life
                .state
                .eat(change, saturation.unwrap_or(2. * change as f32));
        }
        self.life.sent = None;
        self.sync_health(session)
    }

    pub(super) fn tick_nearby_contacts(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if !self.vulnerable() || self.waiting {
            return Ok(());
        }
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let body = self.geometry().body(self.pose.pos);
        for hit in session
            .world
            .nearby_contacts(&session.view, session.slot.id, eye, body)?
        {
            self.command_damage(session, &hit)?;
            if self.dead() || self.waiting {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn tick_use(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.tick_nearby_contacts(session)?;
        self.advance_use(session, false)
    }

    pub(super) fn advance_use(&mut self, session: &mut Session<'_>, complete: bool) -> io::Result<()> {
        if self.dead() || (self.waiting && !complete) {
            return self.cancel_use(session);
        }
        let Some((mut active, start)) = self.life.active.take() else {
            return Ok(());
        };
        let hand = active.hand();
        let slot = self.hand_slot(hand);
        if matches!(active, Active::Spyglass { .. })
            && self.abilities.mode != GameMode::Spectator
            && !self.has_transient_items()
            && self.inventory[slot]
                .as_ref()
                .is_some_and(|item| item.id == instruments::SPYGLASS)
        {
            self.advance_spyglass(session)?;
        }
        let current = self.inventory[slot]
            .as_ref()
            .filter(|_| self.abilities.mode != GameMode::Spectator && !self.has_transient_items());
        let drawing_trident = matches!(active, Active::Trident { .. });
        let instant = !complete && matches!(&active, Active::Consume(used)
            if used.remaining() == 0 && used.consumable().ticks == 0);
        if let Some(item) = current {
            if let Active::Consume(used) = &mut active
                && let Some(table) = session.consumables
            {
                used.refresh_stack(table, item, session.world.brewing().map(Arc::as_ref));
            }
            if !instant && active.elapsed_for(item).is_some() {
                self.life.quiet_use = !crate::consumption::custom::use_vibrations(item);
            }
        }
        let prior_remaining = match &active {
            Active::Consume(used) => used.remaining(),
            _ => 0,
        };
        let state = match &mut active {
            used if complete || current.and_then(|item| used.elapsed_for(item))
                .is_some_and(|elapsed| elapsed >= used.duration()) =>
            {
                if current.is_none_or(|item| used.elapsed_for(item).is_none()) {
                    return self.finish_use(session, used);
                }
                used.set_remaining(0);
                match used {
                    Active::Consume(food) => food.tick(current),
                    _ => UseTick::Complete,
                }
            }
            Active::Forced { id, elapsed, duration, .. } => {
                if current.is_none_or(|item| item.id != *id) {
                    UseTick::Cancelled
                } else {
                    *elapsed += 1;
                    if *elapsed >= *duration {
                        UseTick::Complete
                    } else {
                        UseTick::Using { emit: false }
                    }
                }
            }
            Active::Spear(charge) => {
                if current.is_none_or(|item| !charge.matches(item)) || self.waiting || self.dead() {
                    UseTick::Cancelled
                } else {
                    self.tick_spear(session, charge)?
                }
            }
            Active::Consume(active) => active.tick_with_elapsed(current, start.elapsed()),
            Active::Bow { elapsed, .. } | Active::Trident { elapsed, .. } => {
                let expected = if drawing_trident {
                    "minecraft:trident"
                } else {
                    "minecraft:bow"
                };
                if current.is_none_or(|i| i.id != expected) {
                    UseTick::Cancelled
                } else {
                    *elapsed += 1;
                    if *elapsed >= 72000 {
                        UseTick::Complete
                    } else {
                        UseTick::Using { emit: false }
                    }
                }
            }
            Active::Crossbow { elapsed, .. } => {
                if current.is_none_or(|stack| stack.id != "minecraft:crossbow")
                    || self.tick_crossbow(session, slot, elapsed)?
                    || *elapsed >= 72000
                {
                    return self.finish_use(session, &active);
                }
                UseTick::Using { emit: false }
            }
            Active::Brush { elapsed, .. } => {
                if current.is_none_or(|stack| stack.id != "minecraft:brush") {
                    UseTick::Cancelled
                } else {
                    self.tick_brush(session, slot, elapsed)?
                }
            }
            Active::Bundle { id, elapsed, .. } => bundle::tick(id, elapsed, current),
            Active::Spyglass { elapsed, .. } => instruments::tick_spyglass(elapsed, current),
            Active::Horn {
                elapsed, duration, ..
            } => instruments::tick_horn(elapsed, *duration, current),
            Active::Block { guard, elapsed, .. } => guard.tick(elapsed, current),
        };
        match state {
            UseTick::Using { emit } => {
                if emit && matches!(active, Active::Bundle { .. }) {
                    self.drop_bundle_stack(session, slot)?;
                } else if emit && let Active::Consume(used) = &active {
                    let entry = used.consumable();
                    self.use_sound(
                        session,
                        entry.animation,
                        &entry.sound,
                        entry.has_particles,
                        5,
                    );
                }
                self.life.active = Some((active, start));
                return Ok(());
            }
            UseTick::Complete => {
                let current = self.inventory[slot].clone();
                // Lag compensation can complete food on a pulse tick.
                // Item.onUseTick still ran before the timeout check.
                if prior_remaining > 0
                    && let Active::Consume(used) = &active
                    && used.consumable().should_emit(prior_remaining)
                {
                    let entry = used.consumable();
                    self.use_sound(
                        session,
                        entry.animation,
                        &entry.sound,
                        entry.has_particles,
                        5,
                    );
                }
                // ServerPlayer sends USE_ITEM_COMPLETE to this client before
                // LivingEntity enters the cancellable consume event.
                if !instant {
                    let mut complete = session.slot.id.to_be_bytes().to_vec();
                    complete.push(9);
                    session.conn.send(34, &complete)?;
                    // Paper rebinds the held stack with startUsingItem(hand,
                    // true) immediately before PlayerItemConsumeEvent. The
                    // flags are already set, but the vibration fires again.
                    if !self.life.quiet_use {
                        session.world.player_game_event(
                            session.slot.id,
                            self.pose.pos,
                            "minecraft:item_interact_start",
                        )?;
                    }
                }
                let mut substitute = None;
                let mut replacement = None;
                // Zero-tick Consumable.startConsuming calls onConsume directly.
                if !instant && session.controls.is_some() {
                    let response = self.life_event(
                        session,
                        PlayerControl::Consume {
                            offhand: hand == Hand::Off,
                            item: current.ok_or_else(|| invalid("missing consumed item"))?,
                        },
                    )?;
                    if response.cancelled {
                        return self.veto_consumption(session, &active);
                    }
                    match response.life {
                        Some(LifeChange::Replace(item)) => replacement = Some(item),
                        Some(LifeChange::Consume {
                            item,
                            replacement: result,
                        }) => {
                            substitute = Some(item);
                            replacement = result;
                        }
                        _ => (),
                    }
                    if substitute
                        .iter()
                        .chain(&replacement)
                        .flatten()
                        .any(|item| crate::drops::stack_limit(item, session.registry).is_err())
                    {
                        return self.veto_consumption(session, &active);
                    }
                }
                let mut inventory = self.inventory.clone();
                let creative = self.abilities.mode == GameMode::Creative;
                if let Some(item) = substitute.as_ref() {
                    inventory[slot] = item.clone();
                }
                let sword = active.sword();
                let mut consumed = if inventory[slot]
                    .as_ref()
                    .is_some_and(|stack| stack.id == instruments::SPYGLASS)
                {
                    // SpyglassItem overrides finishUsingItem.
                    self.spyglass_sound(session, "minecraft:item.spyglass.stop_using")?;
                    None
                } else if substitute.is_some()
                    || (!matches!(active, Active::Consume(_))
                        && inventory[slot].as_ref().is_some_and(|stack| {
                            stack
                                .components()
                                .get(crate::consumption::custom::USE)
                                .is_some()
                        }))
                {
                    let table = session
                        .consumables
                        .ok_or_else(|| invalid("missing consumables"))?;
                    let Ok(result) = table.finish_substitute(
                        hand,
                        &mut inventory[slot],
                        creative,
                        session.world.brewing().map(Arc::as_ref),
                    ) else {
                        return self.veto_consumption(session, &active);
                    };
                    result
                } else if let Active::Consume(active) = active {
                    Some(
                        active
                            .finish(&mut inventory[slot], creative)
                            .ok_or_else(|| invalid("use no longer matches held item"))?,
                    )
                } else {
                    // Brushes, bundles and other long-running uses also
                    // finish, usually with no CONSUMABLE to consume.
                    None
                };
                let original = substitute.unwrap_or_else(|| self.inventory[slot].clone());
                if consumed.is_none()
                    && let Some(stack) = &original
                {
                    self.after_item_use(session, stack, None)?;
                }
                if let (Some(used), Some(stack)) = (&consumed, &original) {
                    self.use_sound(session, used.animation, &used.sound, used.has_particles, 16);
                    self.stats
                        .increment(session, statistics::USED, &stack.id, 1);
                    self.advance_item_event(session, crate::advancements::Event::Consume, stack)?;
                }
                // Consumable selects the cause for on_consume_effects from
                // the actual substitute, independently of component listeners.
                let cause = match original.as_ref().map(|item| item.id.as_str()) {
                    Some("minecraft:potion") => EffectCause::PotionDrink,
                    Some("minecraft:milk_bucket") => EffectCause::Milk,
                    _ => EffectCause::Food,
                };
                let mut deferred_damage = Vec::new();
                if let Some(used) = consumed.as_mut() {
                    use crate::consumption::Listener;
                    let effects = std::mem::take(&mut used.effects);
                    let mut remaining = effects.as_slice();
                    for listener in std::mem::take(&mut used.listeners) {
                        if listener == Listener::Food {
                            let item = original.clone()
                                .ok_or_else(|| invalid("missing consumed food"))?;
                            self.food_sound(session, &used.sound);
                            // Vetoing nutrition leaves the completed item use intact.
                            self.add_food(session, used.nutrition, Some((used.saturation, item)))?;
                            self.burp(session);
                            continue;
                        }
                        let (values, rest) = remaining.split_at(listener.effect_count());
                        remaining = rest;
                        let cause = if matches!(listener, Listener::Potion(_)) {
                            EffectCause::PotionDrink
                        } else {
                            EffectCause::Unknown
                        };
                        let mut events = self.potion_events(
                            session,
                            values,
                            crate::effects::Delivery::Drink,
                            None,
                            cause,
                        )?;
                        defer_harm(&mut events, &mut deferred_damage);
                        self.effect_events(session, events)?;
                    }
                }
                // Listeners observe the original hand until finishUsingItem
                // completes. Their individual vetoes do not undo consumption.
                let mut events = match &mut consumed {
                    Some(used) => self.consume_effects(session, used, cause)?,
                    None => Vec::new(),
                };
                if let Some(used) = &mut consumed
                    && !used.steps.is_empty()
                {
                    defer_harm(&mut events, &mut deferred_damage);
                    self.effect_events(session, std::mem::take(&mut events))?;
                    self.custom_consume_effects(session, &used.steps, cause)?;
                }
                // A slot write can fail before effect_events gets a chance
                // to clamp health after removing a Health Boost layer.
                if events.contains(&crate::effects::Event::Removed(
                    crate::effects::Kind::HealthBoost,
                )) {
                    self.life.state.health = self.life.state.health.min(self.max_health());
                }
                // OminousBottleAmplifier runs before the dispose sound and
                // both precede sending the updated hand to the client.
                if let Some(bottle) = consumed.as_ref().and_then(|used| used.ominous) {
                    self.effect_events(session, std::mem::take(&mut events))?;
                    session.world.effects.dispose_bottle(bottle, self.pose.pos);
                    session.flush_effects(true)?;
                }
                if let (Some(used), Some(stack)) = (&consumed, &original) {
                    if used.chorus {
                        self.eat_chorus(session)?;
                    }
                    let event = match used.animation {
                        crate::consumption::Animation::Drink => "minecraft:drink",
                        crate::consumption::Animation::Eat => "minecraft:eat",
                    };
                    session
                        .world
                        .player_game_event(session.slot.id, self.pose.pos, event)?;
                    let default = (stack.id == crate::consumption::chorus::CHORUS_FRUIT)
                        .then_some(i32::from(crate::consumption::chorus::COOLDOWN_TICKS));
                    self.after_item_use(session, stack, default)?;
                }
                let force_slot = replacement.is_some() || sword;
                let mut overflow = None;
                if let Some(mut extra) = consumed.as_mut().and_then(|entry| entry.remainder.take())
                {
                    let remaining = crate::drops::give(
                        &extra,
                        &mut inventory,
                        self.selected,
                        session.registry,
                    )?;
                    if remaining > 0 {
                        extra.count = remaining;
                        overflow = Some(extra);
                    }
                }
                if let Some(item) = replacement {
                    inventory[slot] = item;
                }
                let previous = std::mem::replace(&mut self.inventory, inventory);
                if let Some(extra) = overflow {
                    self.drop_container_result(session, extra)?;
                }
                for (index, old) in previous.iter().enumerate() {
                    if force_slot && index == slot {
                        self.force_held_slot(session, slot)?;
                    } else if *old != self.inventory[index] {
                        self.send_slot(session.conn, session.registry, index)?;
                    }
                }
                events.extend(deferred_damage);
                self.effect_events(session, events)?;
            }
            UseTick::Cancelled => {
                self.finish_use(session, &active)?;
                return session.refresh(self);
            }
        }
        if !instant {
            self.use_flags(session, hand, false)?;
        }
        session.refresh(self)
    }
}

// A fatal drink can clear the entire inventory. Never publish a pre-death
// inventory snapshot over the death drops when a custom food has listeners.
fn defer_harm(events: &mut Vec<crate::effects::Event>, deferred: &mut Vec<crate::effects::Event>) {
    events.retain(|event| {
        if matches!(event, crate::effects::Event::Harm(_)) {
            deferred.push(*event);
            false
        } else {
            true
        }
    });
}

#[cfg(test)]
mod stew_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugin_remaining_changes_native_guard_and_bow_charge() {
        let mut player = Player::default();
        player.inventory[40] = Some(Item::new("minecraft:shield", 1).unwrap());
        player.life.active = Some((
            Active::Block {
                hand: Hand::Off,
                guard: shield::Guard::Native("minecraft:shield".into()),
                elapsed: 0,
            },
            Instant::now(),
        ));
        let registry = crate::registry::component_test_registry();
        for (ticks, blocks) in [(71_996, false), (71_995, true), (72_000, false)] {
            player.plugin_remaining(ticks);
            assert_eq!(player.plugin_item_use().unwrap().remaining, ticks);
            assert_eq!(
                player
                    .blocking_item(&registry, "player_attack", Some(player.pose.pos), None, 0)
                    .is_some(),
                blocks
            );
        }
        player.inventory[40] = Some(Item::new("minecraft:bow", 1).unwrap());
        assert!(player.plugin_item_use().is_none());
        player.life.active = Some((Active::Bow { hand: Hand::Off, elapsed: 0 }, Instant::now()));
        player.plugin_remaining(71_980);
        assert!(matches!(player.life.active, Some((Active::Bow { elapsed: 20, .. }, _))));
    }

    #[test]
    fn use_item_decodes_signed_sequences_and_requires_known_hand_and_finite_angles() {
        let mut data = vec![1, 0x80, 1];
        data.extend(540f32.to_be_bytes());
        data.extend((-370f32).to_be_bytes());
        assert_eq!(request(&data).unwrap(), (Hand::Off, 128, [-180., -10.]));
        data[7..].copy_from_slice(&145f32.to_be_bytes());
        assert_eq!(request(&data).unwrap().2, [-180., 90.]);
        for n in 0..data.len() {
            assert!(request(&data[..n]).is_err());
        }
        data[0] = 2;
        assert!(request(&data).is_err());
        data[0] = 0;
        data[3..7].copy_from_slice(&f32::NAN.to_be_bytes());
        assert!(request(&data).is_err());
        data.splice(1..3, [255, 255, 255, 255, 15]);
        assert!(request(&data).is_err());
        data[6..10].copy_from_slice(&0f32.to_be_bytes());
        assert_eq!(request(&data).unwrap(), (Hand::Main, -1, [0., 90.]));
    }
}
