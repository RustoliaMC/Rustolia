use super::*;
use crate::auxiliary::EntityRecord;

pub(super) fn vehicle(name: &str) -> Option<&'static str> {
    Boat::for_item(name).or_else(|| Boat::cart_item(name))
}

fn int(fields: &mut Compound, key: &str, default: i32) -> io::Result<i32> {
    let Some(tag) = fields.remove(key) else {
        return Ok(default);
    };
    let n = number(&tag)?;
    if n.fract() != 0. || n < f64::from(i32::MIN) || n > f64::from(i32::MAX) {
        return Err(invalid("invalid entity integer"));
    }
    Ok(n as i32)
}

pub(super) fn item(mut raw: Compound, registry: &RegistrySnapshot) -> io::Result<Item> {
    if raw
        .iter()
        .any(|(k, _)| !matches!(k.to_string_lossy().as_str(), "id" | "count" | "components"))
    {
        return Err(invalid("unsupported summoned item fields"));
    }
    if let Some(Tag::String(name)) = raw.get_mut("id") {
        let id = name.to_string_lossy();
        if !id.contains(':') {
            *name = format!("minecraft:{id}").into();
        }
    }
    if let Some(Tag::Compound(fields)) = raw.get_mut("components") {
        *fields = crate::commands::normalize_item_components(fields)
            .ok_or_else(|| invalid("invalid summoned item components"))?;
    }
    let item = Item::parse(&raw)?;
    crate::drops::stack_limit(&item, registry)?;
    Ok(item)
}

pub(super) fn ground(
    ground: &ground::Ground,
    chunks: &Chunks,
    name: &str,
    pose: EntityPose,
    uuid: [u8; 16],
    mut fields: Compound,
) -> io::Result<i32> {
    let orb = name == "minecraft:experience_orb";
    let mut fixed = EntityRecord::create(name, uuid, pose)?;
    crate::auxiliary::EntityTags::read(&fields).write(&mut fixed);
    fields.remove("Tags");
    for key in ["NoGravity", "Invulnerable"] {
        if flag(&mut fields, key)? {
            fixed.insert(key, Tag::Byte(1));
        }
    }
    if orb {
        let value = int(&mut fields, "Value", 0)?;
        let count = int(&mut fields, "Count", 1)?;
        if value <= 0 || count <= 0 || count.checked_mul(value).is_none() {
            return Err(invalid("invalid summoned experience"));
        }
        fixed.insert("Value", Tag::Int(value));
        fixed.insert("Count", Tag::Int(count));
    } else {
        let Some(Tag::Compound(raw)) = fields.remove("Item") else {
            return Err(invalid("missing summoned item stack"));
        };
        let stack = item(raw, &ground.registry)?;
        fixed.insert("Item", stack.compound(None));
        for key in ["Owner", "Thrower"] {
            if let Some(tag) = fields.remove(key) {
                fixed.insert(key, tag);
            }
        }
    }
    for (key, default) in [
        ("Age", 0),
        ("Health", 5),
        (if orb { "Fire" } else { "PickupDelay" }, 0),
    ] {
        let value = int(&mut fields, key, default)?;
        if (key == "Health" && value <= 0) || (key == "PickupDelay" && value < 0) {
            return Err(invalid("invalid dropped entity state"));
        }
        fixed.insert(
            key,
            Tag::Short(
                i16::try_from(value).map_err(|_| invalid("invalid dropped entity counter"))?,
            ),
        );
    }
    if !fields.is_empty() {
        return Err(invalid("unsupported dropped entity fields"));
    }
    ground.summon(chunks, &fixed, orb)
}

pub(super) fn boat(
    sim: &Simulation,
    name: &'static str,
    pose: EntityPose,
    uuid: [u8; 16],
    fields: Compound,
) -> io::Result<Boat> {
    let mut boat = Boat::new(sim.allocate()?, uuid, name, pose);
    load_vehicle(sim, &mut boat, fields)?;
    Ok(boat)
}

pub(super) fn load_vehicle(
    sim: &Simulation,
    boat: &mut Boat,
    mut fields: Compound,
) -> io::Result<()> {
    let name = boat.kind;
    boat.name = Boat::read_name(fields.remove("CustomName").as_ref())?;
    boat.name_visible = flag(&mut fields, "CustomNameVisible")?;
    boat.fire_ticks = i16::try_from(int(&mut fields, "Fire", 0)?)
        .map_err(|_| invalid("invalid vehicle fire ticks"))?;
    boat.scoreboard_tags = crate::auxiliary::EntityTags::read(&fields);
    fields.remove("Tags");
    if boat.is_cart() {
        boat.flipped = flag(&mut fields, "FlippedRotation")?;
        boat.display_offset = int(&mut fields, "DisplayOffset", Boat::default_offset(name))?;
        boat.display = Boat::read_display(fields.remove("DisplayState").as_ref())?;
        if let Some(display) = &mut boat.display {
            let mut id = display.name().to_string_lossy();
            if !id.contains(':') {
                id = format!("minecraft:{id}");
            }
            let default = sim
                .registry
                .default_block_state(&id)
                .ok_or_else(|| invalid("unknown minecart display block"))?;
            let mut state = crate::chunk::BlockState::new(id);
            if let Some(props) = display.properties() {
                if let Some(entry) = sim.registry.block_state(default) {
                    for (key, value) in &entry.properties {
                        state = state.with_property(key.as_str(), value.as_str());
                    }
                }
                for (key, value) in props.iter() {
                    let Tag::String(value) = value else {
                        return Err(invalid("invalid minecart display property"));
                    };
                    state = state.with_property(key.clone(), value.clone());
                }
                if sim
                    .registry
                    .block_id(&state)
                    .ok_or_else(|| invalid("unknown minecart display state"))?
                    == default
                {
                    state = crate::chunk::BlockState::new(state.name().clone());
                }
            }
            *display = Arc::new(state);
        }
    } else if let Some(tag) = fields.remove("leash") {
        let link = crate::mobs::Leash::read(&tag, boat.uuid)?;
        if !boat.leash.is_some_and(|old| {
            old.post == link.post && (link.post.is_some() || old.uuid == link.uuid)
        }) {
            boat.leash = Some(link);
        }
    } else {
        boat.leash = None;
    }
    if name == Boat::HOPPER_CART && fields.get("Enabled").is_some() {
        boat.enabled = flag(&mut fields, "Enabled")?;
    }
    if name == Boat::TNT_CART {
        let mut state = Compound::new();
        state.insert("fuse", Tag::Int(int(&mut fields, "fuse", -1)?));
        for key in ["explosion_power", "explosion_speed_factor"] {
            if let Some(value) = fields.remove(key) {
                state.insert(key, Tag::Float((number(&value)? as f32).to_bits()));
            }
        }
        boat.load_charge(&state)?;
    }
    if name == Boat::FURNACE_CART {
        let mut engine = Compound::new();
        let fuel = i16::try_from(int(&mut fields, "Fuel", 0)?)
            .map_err(|_| invalid("invalid cart fuel"))?;
        engine.insert("Fuel", Tag::Short(fuel));
        for key in ["PushX", "PushZ"] {
            let push = fields
                .remove(key)
                .as_ref()
                .map(number)
                .transpose()?
                .unwrap_or(0.);
            engine.insert(key, Tag::Double(push.to_bits()));
        }
        boat.load_engine(&engine)?;
    }
    if let Some(slots) = &mut boat.chest {
        Arc::make_mut(slots).fill(None);
    }
    if let Some(slots) = &mut boat.chest
        && let Some(items) = fields.remove("Items")
    {
        let Tag::List(items) = items else {
            return Err(invalid("invalid vehicle inventory"));
        };
        let slots = Arc::make_mut(slots);
        if items.len() > slots.len() {
            return Err(invalid("invalid vehicle inventory size"));
        }
        for value in items {
            let Tag::Compound(mut raw) = value else {
                return Err(invalid("invalid vehicle item"));
            };
            let index = int(&mut raw, "Slot", -1)?;
            let slot = slots
                .get_mut(index as usize)
                .ok_or_else(|| invalid("invalid vehicle slot"))?;
            if slot.replace(item(raw, &sim.registry)?).is_some() {
                return Err(invalid("duplicate vehicle slot"));
            }
        }
    }
    if !fields.is_empty() {
        return Err(invalid("unsupported summoned vehicle fields"));
    }
    boat.saved_vehicle()?;
    Ok(())
}
