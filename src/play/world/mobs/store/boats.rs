//! Vanilla boat and raft entity types encode the material in their ID.
//! AbstractBoat saves a leash holder UUID or knot position. Its player
//! seats belong to the live connections.
use super::super::displays;
use super::*;
use crate::auxiliary::EntityRecord;
use crate::loot::treasure::ChestRoll;
use crate::player_data::Item;
use crate::registry::RegistrySnapshot;

const MINESHAFT: &str = "minecraft:chests/abandoned_mineshaft";

impl Boat {
    pub(in crate::play::world::mobs) fn resolve_display(
        &mut self,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.display = self
            .display_tag
            .as_deref()
            .map(|tag| displays::block_state(tag, registry).map(|(state, _)| Arc::new(state)))
            .transpose()?;
        Ok(())
    }

    pub(in crate::play::world::mobs) fn cart_loot(fields: &Compound) -> io::Result<ChestRoll<String>> {
        let roll = Self::vehicle_loot(fields)?;
        if roll.table != MINESHAFT {
            return Err(invalid("invalid mineshaft cart loot"));
        }
        Ok(roll)
    }

    fn vehicle_loot(fields: &Compound) -> io::Result<ChestRoll<String>> {
        let Some(Tag::String(id)) = fields.get("LootTable") else {
            return Err(invalid("invalid vehicle loot table"));
        };
        let table = crate::data_core::Identifier::parse(&id.to_string_lossy())?.to_string();
        let seed = match fields.get("LootTableSeed") {
            Some(&Tag::Long(seed)) => seed,
            None => 0,
            _ => return Err(invalid("invalid vehicle loot seed")),
        };
        Ok(ChestRoll { table, seed })
    }

    pub(in crate::play::world::mobs) fn saved_kind(name: &str) -> Option<&'static str> {
        Self::cart_item(name).or_else(|| Self::for_item(name))
    }

    pub(in crate::play::world::mobs) fn from_record(
        id: i32,
        fields: &Compound,
        java: bool,
    ) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        let kind = Boat::saved_kind(&record.id).ok_or_else(|| invalid("unsupported boat type"))?;
        // Recreate transient paddle, bubble and damage state at defaults.
        let mut boat = Boat::new(id, record.uuid, kind, record.pose);
        if kind != Boat::COMMAND_CART {
            if let Some(name) = fields.get("CustomName") {
                boat.set_name_tag(name)?;
            }
        }
        if matches!(kind, Boat::COMMAND_CART | Boat::SPAWNER_CART) {
            let mut special = fields.clone();
            boat.load_command_cart(&mut special)?;
            boat.load_spawner_cart(&mut special)?;
        }
        boat.name_visible = record.state.custom_name_visible;
        boat.invulnerable = record.state.invulnerable;
        boat.no_gravity = record.state.no_gravity;
        boat.fire_ticks = i16::try_from(record.state.fire_ticks)
            .map_err(|_| invalid("invalid vehicle fire ticks"))?;
        if fields.get("LootTable").is_some() {
            if boat.chest.is_none() {
                return Err(invalid("loot table on a vehicle without storage"));
            }
            let roll = Boat::vehicle_loot(fields)?;
            match fields.get("Paper.LootableData") {
                Some(Tag::Compound(data)) if matches!(data.get("lastFill"), Some(Tag::Long(t)) if *t >= 0) =>
                {
                    boat.loot_refill = Some((roll, Arc::new(data.clone())));
                }
                _ => boat.loot = Some(roll),
            }
        }
        boat.scoreboard_tags = crate::auxiliary::EntityTags::read(fields);
        boat.persistent_data = crate::auxiliary::PersistentData::read(fields, "BukkitValues");
        boat.ticks = record.ticks_lived;
        boat.portal_cooldown = record.state.portal_cooldown;
        if let Some(link) = fields.get("leash") {
            boat.leash = Some(crate::mobs::Leash::read(link, boat.uuid)?);
        }
        if !java
            || ["Fuel", "PushX", "PushZ"]
                .iter()
                .any(|key| fields.get(key).is_some())
        {
            boat.load_engine(fields)?;
        }
        if !java
            || ["fuse", "explosion_power", "explosion_speed_factor"]
                .iter()
                .any(|key| fields.get(key).is_some())
        {
            boat.load_charge(fields)?;
        }
        if boat.is_cart() {
            boat.display_tag = fields.get("DisplayState").cloned().map(Arc::new);
            if let Some(&Tag::Int(offset)) = fields.get("DisplayOffset") {
                boat.display_offset = offset;
            }
            boat.flipped = fields.get("FlippedRotation") == Some(&Tag::Byte(1));
            if java {
                boat.java_has_ticked = Some(match fields.get("HasTicked") {
                    Some(Tag::Byte(n @ (0 | 1))) => *n == 1,
                    None => false,
                    _ => return Err(invalid("invalid minecart tick state")),
                });
            }
        }
        if boat.kind == Boat::HOPPER_CART {
            boat.enabled = fields
                .get("Enabled")
                .map_or(java, |flag| flag == &Tag::Byte(1));
        }
        if let Some(chest) = &mut boat.chest {
            let malformed = || invalid("invalid chest boat inventory");
            let items = match fields.get("Items") {
                Some(Tag::List(items)) => items.as_slice(),
                None if java => &[],
                _ => return Err(malformed()),
            };
            if items.len() > chest.len() {
                return Err(malformed());
            }
            let slots = Arc::make_mut(chest);
            for entry in items {
                let Tag::Compound(item) = entry else {
                    return Err(malformed());
                };
                let Some(&Tag::Byte(index)) = item.get("Slot") else {
                    return Err(malformed());
                };
                let slot = slots.get_mut(index as usize).ok_or_else(malformed)?;
                if slot.replace(Item::parse(item)?).is_some() {
                    return Err(malformed());
                }
            }
        }

        Ok(boat)
    }

    pub(in crate::play) fn saved_vehicle(&self) -> io::Result<Compound> {
        save(self)
    }
}

fn save(boat: &Boat) -> io::Result<Compound> {
    if boat.id <= 0
        || (boat.java_has_ticked.is_none() && (boat.uuid[6] >> 4 != 4 || boat.uuid[8] >> 6 != 2))
        || boat.ticks < 0
        || Boat::saved_kind(boat.kind) != Some(boat.kind)
        || Boat::container_size(boat.kind) != boat.chest.as_ref().map(|s| s.len())
    {
        return Err(invalid("invalid native boat"));
    }
    let mut fields = EntityRecord::create(boat.kind, boat.uuid, boat.pose)?;
    if boat.no_gravity {
        fields.insert("NoGravity", Tag::Byte(1));
    }
    boat.scoreboard_tags.write(&mut fields);
    boat.persistent_data.write(&mut fields, "BukkitValues");
    if let Some(name) = boat.name_tag() {
        fields.insert("CustomName", name);
    }
    if boat.name_visible {
        fields.insert("CustomNameVisible", Tag::Byte(1));
    }
    if boat.fire_ticks != 0 {
        fields.insert("Fire", Tag::Short(boat.fire_ticks));
    }
    if boat.invulnerable {
        fields.insert("Invulnerable", Tag::Byte(1));
    }
    fields.insert("Spigot.ticksLived", Tag::Int(boat.ticks));
    if boat.portal_cooldown != 0 {
        fields.insert("PortalCooldown", Tag::Int(boat.portal_cooldown));
    }
    if let Some(link) = boat.leash {
        if boat.is_cart() {
            return Err(invalid("invalid minecart leash"));
        }
        link.save(&mut fields);
    }
    if boat.is_cart() {
        if let Some(display) = boat.display_tag.as_deref() {
            fields.insert("DisplayState", display.clone());
        }
        if boat.display_offset != Boat::default_offset(boat.kind) {
            fields.insert("DisplayOffset", Tag::Int(boat.display_offset));
        }
        fields.insert("FlippedRotation", Tag::Byte(i8::from(boat.flipped)));
        fields.insert(
            "HasTicked",
            Tag::Byte(i8::from(boat.java_has_ticked.unwrap_or(boat.ticks == 0))),
        );
    }
    if boat.kind == Boat::HOPPER_CART {
        fields.insert("Enabled", Tag::Byte(i8::from(boat.enabled)));
    }
    boat.save_engine(&mut fields)?;
    boat.save_charge(&mut fields)?;
    boat.save_command_cart(&mut fields);
    boat.save_spawner_cart(&mut fields);
    if let Some(loot) = boat
        .loot.as_ref()
        .or_else(|| boat.loot_refill.as_ref().map(|(roll, _)| roll))
    {
        if boat.chest.is_none() {
            return Err(invalid("loot table on a vehicle without storage"));
        }
        fields.insert("LootTable", Tag::String(loot.table.as_str().into()));
        if loot.seed != 0 {
            fields.insert("LootTableSeed", Tag::Long(loot.seed));
        }
    }
    if let Some((_, data)) = &boat.loot_refill {
        fields.insert("Paper.LootableData", Tag::Compound((**data).clone()));
    }
    // Paper's ContainerEntity writes Items even with a deferred loot table.
    if let Some(chest) = &boat.chest {
        let items = chest
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| slot.as_ref().map(|item| item.compound(Some(index))))
            .collect();
        fields.insert("Items", Tag::List(items));
    }
    boat.java_nbt.apply(&mut fields);
    Ok(fields)
}

pub(super) fn write(
    root: &mut Compound,
    mut boats: Vec<Boat>,
    mobs: &[Mob],
    nested: &HashSet<i32>,
) -> io::Result<()> {
    if !boats.is_empty() {
        boats.sort_unstable_by_key(|boat| boat.uuid);
        let mut tags = boats.iter().map(save).collect::<io::Result<Vec<_>>>()?;
        // Passengers already contain their descendants. Move each direct
        // rider into its vehicle in seat order.
        let Some(Tag::List(entities)) = root.get_mut("Entities") else {
            return Err(invalid("missing resident list"));
        };
        if entities.len() + nested.len() != mobs.len() {
            return Err(invalid("resident count changed during checkpoint"));
        }
        let unmounted = mobs.iter().filter(|mob| !nested.contains(&mob.id));
        let seated: std::collections::HashMap<_, _> = unmounted.enumerate()
            .filter_map(|(index, mob)| Some(((mob.brain.cart?, mob.id, mob.uuid), (index, mob))))
            .collect();
        let mut records: Vec<_> = std::mem::take(entities).into_iter().map(Some).collect();
        for (boat, fields) in boats.iter().zip(&mut tags) {
            let mut passengers = Vec::new();
            for (id, actor) in boat.mob_seats() {
                if let Some(&(index, mob)) = seated.get(&(boat.id, *id, actor.uuid))
                    && passenger_nearby(boat, mob)
                    && let Some(tag) = records[index].take()
                {
                    passengers.push(tag);
                }
            }
            if !passengers.is_empty() {
                fields.insert("Passengers", Tag::List(passengers));
            }
        }
        entities.extend(records.into_iter().flatten());
        root.insert(
            "Boats",
            Tag::List(tags.into_iter().map(Tag::Compound).collect()),
        );
    }
    Ok(())
}

fn passenger_nearby(boat: &Boat, mob: &Mob) -> bool {
    if boat.is_cart() {
        mob.pose.chunk() == boat.pose.chunk()
    } else {
        // A rear attachment can be across the edge of the vehicle's column.
        [0, 2]
            .into_iter()
            .all(|i| (mob.pose.pos[i] - boat.pose.pos[i]).abs() <= 1.)
    }
}

pub(super) fn read(
    boats: Option<&Tag>,
    mobs: &mut Vec<Mob>,
    uuids: &mut HashSet<[u8; 16]>,
    allocate: &mut impl FnMut() -> io::Result<i32>,
) -> io::Result<Vec<Boat>> {
    let Some(boats) = boats else {
        return Ok(Vec::new());
    };
    let Tag::List(entries) = boats else {
        return Err(invalid("invalid checkpoint boat list"));
    };
    let mut restored = Vec::new();
    for entry in entries {
        let Tag::Compound(fields) = entry else {
            return Err(invalid("invalid boat record"));
        };
        let mut boat = Boat::from_record(allocate()?, fields, false)?;
        let kind = boat.kind;
        if !uuids.insert(boat.uuid) {
            return Err(invalid("duplicate boat or entity UUID"));
        }
        let mut canonical = save(&boat)?;
        if let Some(Tag::List(passengers)) = fields.get("Passengers") {
            let max_seats = if boat.is_cart() || boat.chest.is_some() { 1 } else { 2 };
            if passengers.is_empty() || passengers.len() > max_seats
                || boat.is_cart() && kind != Boat::CART
            {
                return Err(invalid("invalid vehicle passenger list"));
            }
            for (seat, rider) in passengers.iter().enumerate() {
                let Tag::Compound(fields) = rider else {
                    return Err(invalid("invalid vehicle rider"));
                };
                let index = mobs.len();
                super::ravagers::read_tree(fields, allocate, uuids, mobs, 0)?;
                let mob = &mut mobs[index];
                if mob.kind == crate::mobs::Kind::Shulker || !passenger_nearby(&boat, mob) {
                    return Err(invalid("invalid vehicle rider"));
                }
                boat.link_java_rider(mob, seat);
            }
            canonical.insert("Passengers", Tag::List(passengers.clone()));
        }
        if &canonical != fields {
            return Err(invalid("noncanonical boat record"));
        }
        boat.pose.motion = boat.pose.loaded_motion();
        restored.push(boat);
    }
    Ok(restored)
}

#[test]
fn vehicle_checkpoint_preserves_nested_mob_riders() -> io::Result<()> {
    use crate::auxiliary::EntityPose;
    use crate::mobs::Kind;

    let mut uuid = [1; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    let mut boat = Boat::new(1, uuid, "minecraft:oak_boat", EntityPose::default());
    let mut camel = Mob::new(2, Kind::Camel, EntityPose::default(), true)?;
    let mut villager = Mob::new(3, Kind::Villager, EntityPose::default(), true)?;
    boat.seat_mob(&mut camel);
    camel.link_java_rider(&mut villager, 0);
    villager.ride_jockey(&camel);
    let expected = [camel.uuid, villager.uuid];
    let mobs = [camel, villager];
    let mut root = Compound::new();
    root.insert("Entities", Tag::List(mobs.iter().map(|mob| Tag::Compound(mob.save())).collect()));
    let nested = super::ravagers::write(&mut root, &mobs)?;
    write(&mut root, vec![boat], &mobs, &nested)?;
    assert_eq!(root.get("Entities"), Some(&Tag::List(Vec::new())));

    let mut next = 10;
    let mut residents = Vec::new();
    let boats = read(root.get("Boats"), &mut residents, &mut HashSet::new(), &mut || {
        next += 1;
        Ok(next)
    })?;
    assert_eq!(boats[0].uuid, uuid);
    assert_eq!(residents.iter().map(|mob| mob.uuid).collect::<Vec<_>>(), expected);
    assert_eq!(residents[0].brain.cart, Some(boats[0].id));
    assert_eq!(residents[0].mob_passenger(), Some(residents[1].id));
    assert_eq!(residents[1].brain.mob_mount, Some(residents[0].id));
    Ok(())
}

impl super::super::World {
    #[cfg(test)]
    pub(in crate::play) fn edit_command_cart(
        &self,
        view: &super::super::View,
        eye: [f64; 3],
        packet: crate::protocol_game::ServerboundSetCommandMinecartPacket,
    ) -> io::Result<crate::play::world::OperatorUpdate> {
        use crate::play::world::OperatorUpdate;
        if self.staged_copy() || packet.command.encode_utf16().count() > 32767 {
            return Ok(OperatorUpdate::None);
        }
        let Some(target) = self
            .boat_snapshot(view.center)
            .into_iter()
            .find(|b| b.id == packet.entity_id && b.kind == Boat::COMMAND_CART)
        else {
            return Ok(OperatorUpdate::None);
        };
        let key = target.pose.chunk();
        if view.chunk(key).is_none() {
            return Ok(OperatorUpdate::None);
        }
        let mobs = self.mobs.clone();
        let live = self.live.clone();
        self.call(view.center, move |chunks| {
            let Some(sim) = mobs.get() else {
                return Ok(OperatorUpdate::None);
            };
            if !live.owns(key)
                || chunks
                    .get(&key)
                    .is_none_or(|c| !sim.gameplay_editable(c) || c.writing.strong_count() != 0)
            {
                return Ok(OperatorUpdate::None);
            }
            let _publication = sim.rewards.read().unwrap();
            let mut boats = sim.boats.lock().unwrap();
            let Some(cart) = boats.get_mut(&key).into_iter().flatten().find(|b| {
                b.id == target.id
                    && b.uuid == target.uuid
                    && b.kind == Boat::COMMAND_CART
                    && b.pose.chunk() == key
                    && crate::play::roster::combat::reachable(eye, &b.body(), 8.)
            }) else {
                return Ok(OperatorUpdate::None);
            };
            // Replacing the command state detaches queued worker completions
            // from the newly edited command without waiting on the worker.
            let mut fields = Compound::new();
            cart.save_command_cart(&mut fields);
            fields.insert("Command", Tag::String(packet.command.as_str().into()));
            fields.insert("TrackOutput", Tag::Byte(packet.track_output.into()));
            if !packet.track_output {
                fields.remove("LastOutput");
            }
            cart.load_command_cart(&mut fields)?;
            Ok(OperatorUpdate::Message(
                "advMode.setCommand.success",
                Some(packet.command),
            ))
        })?
    }
}

#[test]
fn filled_mineshaft_cart_keeps_its_refill_and_inventory_in_the_checkpoint() -> io::Result<()> {
    let mut uuid = [1; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    let mut cart = Boat::new(1, uuid, Boat::CHEST_CART, Default::default());
    let roll = ChestRoll { table: MINESHAFT.into(), seed: 123 };
    let state: Compound = [
        ("lastFill", Tag::Long(10)),
        ("nextRefill", Tag::Long(20)),
        ("numRefills", Tag::Int(1)),
    ]
    .into_iter()
    .collect();
    cart.loot_refill = Some((roll, Arc::new(state)));
    Arc::make_mut(cart.chest.as_mut().unwrap())[1] = Some(Item::new("stone", 3)?);

    let saved = cart.saved_vehicle()?;
    let restored = Boat::from_record(2, &saved, false)?;
    assert!(restored.loot.is_none());
    assert_eq!(restored.loot_refill, cart.loot_refill);
    assert_eq!(restored.chest, cart.chest);
    assert_eq!(restored.saved_vehicle()?, saved);
    Ok(())
}
