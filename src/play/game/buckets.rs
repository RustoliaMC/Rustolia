//! Buckets and bottles target the player's line of sight. For bucket changes
//! the region owner checks the clicked state and destination before events.
use super::*;
use crate::consumption::Hand;
use crate::fluids::containers::{self, CauldronUse, Reason, exchange};
use crate::targeting::{BucketProperties, Hit, Targeting};
mod breath;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    SulfurCube,
    GlassBottle,
    Empty,
    Water,
    Lava,
}

impl Content {
    fn of(item: &Item) -> Option<Self> {
        match item.id.as_str() {
            Item::SULFUR_BUCKET => Some(Self::SulfurCube),
            "minecraft:glass_bottle" => Some(Self::GlassBottle),
            "minecraft:bucket" => Some(Self::Empty),
            "minecraft:water_bucket" => Some(Self::Water),
            _ if item.fish_kind().is_some() => Some(Self::Water),
            "minecraft:lava_bucket" => Some(Self::Lava),
            _ => None,
        }
    }
}

struct Change {
    pos: [i32; 3],
    old: BlockState,
    new: BlockState,
    result: &'static str,
    drops: bool,
}

fn logged(registry: &RegistrySnapshot, id: u32, wet: bool) -> Option<BlockState> {
    let state = registry.block_state(id)?;
    if !state.pairs().any(|(k, _)| k == "waterlogged") {
        return None;
    }
    let block = state
        .pairs()
        .fold(BlockState::new(state.name.as_str()), |block, (k, v)| {
            block.with_property(
                k,
                if k == "waterlogged" {
                    if wet { "true" } else { "false" }
                } else if wet
                    && k == "lit"
                    && (world::farming::cake::candle(&state.name)
                        || crate::chunk::Campfire::named(&state.name))
                {
                    "false"
                } else {
                    v
                },
            )
        });
    registry.block_id(&block)?;
    Some(block)
}

fn collect(
    registry: &RegistrySnapshot,
    hit: Hit,
    old: BlockState,
    properties: BucketProperties,
) -> Option<Change> {
    if !properties.pickup
        || (registry.block_metadata(hit.state)?.has_block_entity
            && !crate::play::world::waterlogged_entity(&old))
    {
        return None;
    }
    let state = registry.block_state(hit.state)?;
    let air = BlockState::new("minecraft:air");
    let (new, result) = match state.name.as_str() {
        "minecraft:water" | "minecraft:lava" if state.pairs().any(|kv| kv == ("level", "0")) => (
            air,
            if state.name == "minecraft:water" {
                "minecraft:water_bucket"
            } else {
                "minecraft:lava_bucket"
            },
        ),
        crate::play::world::farming::bubble::COLUMN => (air, "minecraft:water_bucket"),
        "minecraft:powder_snow" => (air, "minecraft:powder_snow_bucket"),
        _ if properties.simple_waterlogged
            && state.pairs().any(|kv| kv == ("waterlogged", "true")) =>
        {
            (
                logged(registry, hit.state, false)?,
                "minecraft:water_bucket",
            )
        }
        _ => return None,
    };
    Some(Change {
        pos: hit.pos,
        old,
        new,
        result,
        drops: false,
    })
}

fn pour(
    session: &Session<'_>,
    table: &Targeting,
    hit: Hit,
    water: bool,
    shift: bool,
) -> Option<Change> {
    let registry = session.registry;
    let face = interaction::FACES[hit.face as usize];
    let adjacent = std::array::from_fn(|i| hit.pos[i] + face[i]);
    let inside = water && table.bucket_properties(hit.state)?.container;
    // The first try respects secondary use. The offset fallback has no
    // hit result, so it can replace a non-air cell even while crouched.
    for first in [true, false] {
        let pos = if first && inside { hit.pos } else { adjacent };
        let old = session.view.block(pos)?;
        let id = registry.block_id(&old)?;
        let properties = table.bucket_properties(id)?;
        let meta = registry.block_metadata(id)?;
        let replace = if water {
            properties.replace_water || properties.accepts_water
        } else {
            properties.replace_lava
        };
        if !meta.is_air && (!replace || (first && shift)) {
            continue;
        }
        let evaporates = water && session.world.water_evaporates();
        if meta.has_block_entity
            && !evaporates
            && !(water
                && properties.simple_waterlogged
                && properties.container
                && crate::play::world::waterlogged_entity(&old))
        {
            return None;
        }
        let container = properties.container && water;
        let new = if evaporates {
            // No block replacement or waterlogging, even for a container.
            old.clone()
        } else if container {
            if !properties.simple_waterlogged {
                return None;
            }
            logged(registry, id, true)?
        } else {
            BlockState::new(if water {
                "minecraft:water"
            } else {
                "minecraft:lava"
            })
            .with_property("level", "0")
        };
        registry.block_id(&new)?;
        return Some(Change {
            pos,
            old,
            new,
            result: "minecraft:bucket",
            drops: !evaporates && !container && !meta.is_air && !properties.liquid,
        });
    }
    None
}

impl Player {
    /// Returns false for items handled by a different use path.
    pub(super) fn use_bucket(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        slot: usize,
    ) -> io::Result<bool> {
        let Some(content) = self.inventory[slot].as_ref().and_then(Content::of) else {
            return Ok(false);
        };
        if content == Content::GlassBottle
            && session.world.dimension() == BuiltinDimension::End
            && !self.waiting
            && !self.dead()
            && !self.has_transient_items()
            && self.life.active.is_none()
            && self.bottle_breath(session, hand, slot)?
        {
            return Ok(true);
        }
        let Some(table) = session.targeting else {
            return Ok(true);
        };
        let creative = self.abilities.mode == GameMode::Creative;
        let [x, y, z] = self.pose.pos;
        let registry = session.registry;
        let hit = table.cast(
            [x, y + self.geometry().eye(), z],
            self.pose.rotation,
            self.block_range(),
            matches!(content, Content::Empty | Content::GlassBottle),
            |p| registry.block_id(&session.view.block(p)?),
        );
        if content == Content::Empty
            && !self.waiting
            && !self.dead()
            && !self.has_transient_items()
            && self.life.active.is_none()
        {
            let eye = [x, y + self.geometry().eye(), z];
            let direction = crate::targeting::view_vector(self.pose.rotation);
            let reach = self.block_range().min(if creative { 5. } else { 3. });
            let end = std::array::from_fn(|i| eye[i] + direction[i] * reach);
            let distance =
                |point: [f64; 3]| (0..3).map(|i| (point[i] - eye[i]).powi(2)).sum::<f64>();
            let target = session
                .world
                .mob_snapshot(session.view.center)
                .iter()
                .flat_map(|g| g.iter())
                .filter(|mob| mob.health > 0.)
                .filter_map(|mob| {
                    let point = crate::targeting::clip_entity(eye, end, mob.body(mob.pose.pos))?;
                    Some((distance(point), mob.id, mob.kind, mob.pose.pos))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((range, entity, crate::mobs::Kind::SulfurCube, pos)) = target
                && !session.spawn_protected(pos.map(|v| v.floor() as i32))
                && hit.as_ref().is_none_or(|h| range < distance(h.location))
            {
                return self.bucket_cube(session, slot, entity, eye, reach);
            }
        }
        let Some(hit) = hit else { return Ok(true) };
        let Some(clicked) = session
            .view
            .block(hit.pos)
            .filter(|s| registry.block_id(s) == Some(hit.state))
        else {
            session.correct(hit.pos)?;
            return Ok(true);
        };
        if self.waiting
            || self.has_transient_items()
            || self.life.active.is_some()
            || self.dead()
            || session.spawn_protected(hit.pos)
        {
            session.correct(hit.pos)?;
            self.send_slot(session.conn, registry, slot)?;
            return Ok(true);
        }
        if content == Content::SulfurCube {
            let face = interaction::FACES[hit.face as usize];
            let at = std::array::from_fn(|i| hit.pos[i] + face[i]);
            if self.abilities.mode.may_build()
                && !session.spawn_protected(at)
                && session.world.release_sulfur_cube(
                    &session.view,
                    session.slot,
                    at,
                    self.inventory[slot].as_ref().unwrap().clone(),
                )?
            {
                if let Some(id) = registry.id(
                    "minecraft:sound_event",
                    "minecraft:item.bucket.empty_sulfur_cube",
                ) {
                    session
                        .world
                        .effects
                        .block_sound(at, id, 1., 1., Some(session.slot.id));
                }
                return self.exchange_used_item(
                    session,
                    slot,
                    if creative {
                        None
                    } else {
                        Some(Item::new("minecraft:bucket", 1)?)
                    },
                );
            }
            self.send_slot(session.conn, registry, slot)?;
            return Ok(true);
        }
        if content == Content::GlassBottle {
            // BottleItem.use checks the water tag at the OUTLINE/SOURCE_ONLY
            // hit, including waterlogged blocks. It never drains the block or
            // requires the bucket's build permission.
            if !containers::submerged(registry, Some(&clicked))? {
                return Ok(true);
            }
            let result = containers::water_bottle(registry)?;
            let sound = registry
                .id("minecraft:sound_event", containers::BOTTLE_FILL)
                .ok_or_else(|| invalid("missing bottle fill sound"))?;
            session
                .world
                .effects
                .bottle_fill(self.pose.pos, sound, session.slot.id);
            return self.exchange_used_item(session, slot, Some(result));
        }
        let change = if !self.abilities.mode.may_build() {
            None
        } else if content == Content::Empty {
            collect(
                registry,
                hit,
                clicked.clone(),
                table.bucket_properties(hit.state).unwrap(),
            )
        } else {
            pour(
                session,
                table,
                hit,
                content == Content::Water,
                self.motion.shift,
            )
        };
        let Some(change) = change else {
            session.correct(hit.pos)?;
            self.send_slot(session.conn, registry, slot)?;
            return Ok(true);
        };
        // BucketItem rejects a protected hit before firing an event. For
        // a protected destination CraftEventFactory instead starts the
        // event cancelled and lets listeners override that decision.
        let initially_cancelled = change.pos != hit.pos && session.spawn_protected(change.pos);
        if initially_cancelled && session.world.bucket_events.is_none() {
            session.correct(change.pos)?;
            self.send_slot(session.conn, registry, slot)?;
            return Ok(true);
        }
        let result = Item::new(change.result, 1)?;
        let edit = events::BucketEdit {
            cauldron: None,
            initially_cancelled,
            clicked: hit.pos,
            clicked_state: clicked,
            face: hit.face,
            hand: u32::from(hand == Hand::Off),
            item: self.inventory[slot].as_ref().unwrap().clone(),
            result: result.clone(),
            drops: change.drops,
        };
        let fish = edit.item.fish_kind().is_some();
        let reply = session.world.use_bucket(
            &session.view,
            change.pos,
            change.old,
            change.new,
            session.slot,
            edit,
        )?;
        let result = match reply {
            BucketReply::Cancel => {
                session.correct(change.pos)?;
                self.send_slot(session.conn, registry, slot)?;
                return Ok(true);
            }
            BucketReply::Allow if creative && content != Content::Empty => None,
            BucketReply::Allow => Some(result),
            BucketReply::Replace(item) => item,
        };
        let sound = match content {
            Content::Empty => Some(match change.result {
                "minecraft:lava_bucket" => "minecraft:item.bucket.fill_lava",
                "minecraft:powder_snow_bucket" => "minecraft:item.bucket.fill_powder_snow",
                _ => "minecraft:item.bucket.fill",
            }),
            Content::Lava => Some("minecraft:item.bucket.empty_lava"),
            Content::Water if !fish && !session.world.water_evaporates() => {
                Some("minecraft:item.bucket.empty")
            }
            _ => None,
        };
        if let Some(id) = sound.and_then(|key| registry.id("minecraft:sound_event", key)) {
            if content == Content::Empty {
                session.world.effects.sound_at(
                    self.pose.pos,
                    id,
                    crate::protocol::sound::PLAYERS,
                    1.,
                    1.,
                    Some(session.slot.id),
                );
            } else {
                session
                    .world
                    .effects
                    .block_sound(change.pos, id, 1., 1., Some(session.slot.id));
            }
        }
        self.exchange_used_item(session, slot, result)
    }

    pub(super) fn bucket_cube(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
    ) -> io::Result<bool> {
        let Some(filled) =
            session
                .world
                .catch_sulfur_cube(&session.view, session.slot, entity, eye, reach)?
        else {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        };
        if let Some(id) = session.registry.id(
            "minecraft:sound_event",
            "minecraft:item.bucket.fill_sulfur_cube",
        ) {
            session.world.effects.sound_at(
                self.pose.pos,
                id,
                crate::protocol::sound::PLAYERS,
                1.,
                1.,
                Some(session.slot.id),
            );
        }
        self.swing_interaction(session, slot == 40, true)?;
        self.exchange_container(session, slot, Some(filled))
    }

    /// Cauldrons dispatch use-on-block for either hand before BucketItem.use.
    /// Only bucket actions fire the existing player bucket hooks.
    pub(super) fn use_cauldron(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        clicked: &BlockState,
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let slot = if hand == 0 { self.selected } else { 40 };
        let Some(item) = self.inventory[slot].as_ref() else {
            return Ok(false);
        };
        let [x, y, z] = pos;
        let above = if containers::needs_dry(item) && containers::is_cauldron(clicked) {
            session.view.block([x, y + 1, z])
        } else {
            None
        };
        let (reason, new, result, sound) =
            match containers::cauldron(session.registry, clicked, item, above.as_ref())? {
                CauldronUse::Pass => return Ok(false),
                CauldronUse::Consume => return Ok(true),
                CauldronUse::Exchange {
                    reason,
                    block,
                    result,
                    sound,
                } => (reason, block, result, Some(sound)),
                CauldronUse::Wash {
                    reason,
                    block,
                    result,
                } => (reason, block, result, None),
            };
        let reply = if self.has_transient_items() || self.life.active.is_some() || self.dead() {
            BucketReply::Cancel
        } else if matches!(reason, Reason::BucketFill | Reason::BucketEmpty) {
            session.world.use_bucket(
                &session.view,
                pos,
                clicked.clone(),
                new,
                session.slot,
                events::BucketEdit {
                    cauldron: Some(reason),
                    initially_cancelled: false,
                    clicked: pos,
                    clicked_state: clicked.clone(),
                    face: face as u32,
                    hand,
                    item: item.clone(),
                    result: result.clone(),
                    drops: false,
                },
            )?
        } else if session.world.use_bottle(
            &session.view,
            pos,
            clicked.clone(),
            new,
            session.slot,
            reason,
        )? {
            BucketReply::Allow
        } else {
            BucketReply::Cancel
        };
        let result = match reply {
            BucketReply::Cancel => {
                self.send_slot(session.conn, session.registry, slot)?;
                return Ok(true);
            }
            BucketReply::Allow => Some(result),
            BucketReply::Replace(item) => item,
        };
        self.swing_interaction(session, hand == 1, true)?;
        if let Some(sound) = sound {
            session.world.cauldron_sound(pos, sound);
            return self.exchange_container(session, slot, result);
        }
        let before = self.inventory.clone();
        let overflow = containers::wash_inventory(
            &mut self.inventory,
            slot,
            self.selected,
            reason,
            result.ok_or_else(|| invalid("missing wash result"))?,
            self.abilities.mode == GameMode::Creative,
            session.registry,
        )?;
        self.sync_container(session, &before, overflow)
    }

    /// ItemStack.use applies the held transform before the remainder.
    /// Entity milking or a cauldron interaction bypasses ItemStack.use.
    pub(super) fn exchange_used_item(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        result: Option<Item>,
    ) -> io::Result<bool> {
        let original = self.inventory[slot]
            .clone()
            .ok_or_else(|| invalid("missing used stack"))?;
        self.swing_interaction(session, slot == 40, true)?;
        self.exchange_container(session, slot, result)?;
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        let hand = self.inventory[slot].clone();
        self.complete_item_action(session, slot, &original, None)?;
        if self.inventory[slot] != hand {
            self.sync_inventory_hand(session, slot, false)?;
            session.refresh(self)?;
        }
        Ok(true)
    }

    pub(super) fn exchange_container(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        result: Option<Item>,
    ) -> io::Result<bool> {
        let registry = session.registry;
        let creative = self.abilities.mode == GameMode::Creative;
        let before = self.inventory.clone();
        let overflow = exchange(
            &mut self.inventory,
            slot,
            self.selected,
            result,
            creative,
            registry,
        )?;
        self.sync_container(session, &before, overflow)
    }

    pub(super) fn sync_container(
        &mut self,
        session: &mut Session<'_>,
        before: &crate::menu::Inventory,
        overflow: Option<Item>,
    ) -> io::Result<bool> {
        if let Some(extra) = overflow {
            self.drop_container_result(session, extra)?;
        }
        let registry = session.registry;
        session.flush()?;
        for (index, old) in before.iter().enumerate() {
            if old != &self.inventory[index] {
                self.send_slot(session.conn, registry, index)?;
            }
        }
        session.refresh(self)?;
        Ok(true)
    }

    pub(super) fn drop_container_result(
        &mut self,
        session: &mut Session<'_>,
        extra: Item,
    ) -> io::Result<()> {
        if session.player_details {
            session.slot.refresh_details(self.details());
        }
        let reply = session.world.drop_player_item(
            &session.view,
            session.slot,
            self.thrower(session),
            extra.clone(),
            session.controls,
            false,
        )?;
        if reply.cancelled {
            // LivingEntity.drop tries to return the event's final stack through
            // CraftInventory.addItem and discards any leftovers. The exchange
            // has already consumed the input and changed the cauldron.
            let refund = reply.ground_item.unwrap_or(extra);
            crate::drops::give_to_storage(&refund, &mut self.inventory, session.registry)?;
        }
        for message in reply.messages {
            session.message(&message)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
