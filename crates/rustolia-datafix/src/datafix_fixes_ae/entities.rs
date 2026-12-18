use super::{Dynamic as D, FixError, FixOptions, Node, dynamic::namespaced, misc, state, tables};

pub(super) fn arrow_pickup(tag: &mut D) {
    if [
        "minecraft:arrow",
        "minecraft:spectral_arrow",
        "minecraft:trident",
    ]
    .iter()
    .any(|id| tag.id_is(id))
        && tag.get("pickup").is_none()
    {
        tag.set("pickup", tag.boolean("player", true).into());
        tag.remove("player");
    }
}

pub(super) fn cloud_duration(tag: &mut D) {
    if tag.id_is("minecraft:area_effect_cloud") {
        tag.set("potion_duration_scale", D::Float(0.25));
    }
}

pub(super) fn cloud_potion(tag: &mut D) {
    if !tag.id_is("minecraft:area_effect_cloud") {
        return;
    }
    let mut potion = D::compound([]);
    for (old, new) in [
        ("Color", "custom_color"),
        ("effects", "custom_effects"),
        ("Potion", "potion"),
    ] {
        if let Some(value) = tag.remove(old) {
            potion.set(new, value);
        }
    }
    if potion != D::compound([]) {
        tag.set("potion_contents", potion);
    }
}

pub(super) fn boat(tag: &mut D) {
    let chest = tag.id_is("minecraft:chest_boat");
    if !chest && !tag.id_is("minecraft:boat") {
        return;
    }
    let variant = match tag.string("Type") {
        wood @ ("spruce" | "birch" | "jungle" | "acacia" | "cherry" | "dark_oak" | "mangrove"
        | "bamboo") => wood,
        _ => "oak",
    };
    let vessel = if variant == "bamboo" { "raft" } else { "boat" };
    let cargo = if chest { "_chest" } else { "" };
    let id = format!("minecraft:{variant}{cargo}_{vessel}");
    tag.set("id", id.into());
    tag.remove("Type");
}

pub(super) fn cat_type(tag: &mut D) {
    if tag.id_is("minecraft:cat") && tag.int("CatType", 0) == 9 {
        tag.set("CatType", D::Int(10));
    }
}

pub(super) fn horse_inventory(tag: &mut D) {
    if [
        "minecraft:llama",
        "minecraft:trader_llama",
        "minecraft:mule",
        "minecraft:donkey",
    ]
    .iter()
    .any(|id| tag.id_is(id))
    {
        tag.update("Items", |items| {
            items.each(|item| {
                item.update("Slot", |slot| {
                    *slot = D::Byte(slot.as_i32().unwrap_or(2).wrapping_sub(2) as i8);
                })
            })
        });
    }
}

pub(super) fn shulker(tag: &mut D) {
    if tag.id_is("minecraft:shulker") && tag.int("Color", 0) == 10 {
        tag.set("Color", D::Byte(16));
    }
}
pub(super) fn copper_weather(tag: &mut D) {
    if tag.id_is("minecraft:copper_golem") {
        tag.update("weather_state", |state| {
            *state = match state.as_i32().unwrap_or_default() {
                1 => "exposed",
                2 => "weathered",
                3 => "oxidized",
                _ => "unaffected",
            }
            .into()
        });
    }
}

pub(super) fn drop_chances(tag: &mut D) {
    const DEFAULT: f32 = 0.085;
    let mut chances = D::compound([]);
    for (field, slots) in [
        ("ArmorDropChances", &["feet", "legs", "chest", "head"][..]),
        ("HandDropChances", &["mainhand", "offhand"][..]),
    ] {
        if let Some(D::List(values)) = tag.remove(field) {
            for (value, slot) in values.iter().zip(slots) {
                let chance = value.as_f64().map_or(DEFAULT, |v| v as f32);
                if chance != DEFAULT {
                    chances.set(slot, D::Float(chance));
                }
            }
        }
    }
    if let Some(chance) = tag
        .remove("body_armor_drop_chance")
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        && chance != DEFAULT
    {
        chances.set("body", D::Float(chance));
    }
    if chances != D::compound([]) {
        tag.set("drop_chances", chances);
    }
}

pub(super) fn effects(node: Node, tag: &mut D) {
    fn list(input: &mut D) {
        if input.as_list().is_none() {
            *input = D::List(Vec::new());
        }
        input.each(|effect| {
            let duration = effect.int("Duration", -1);
            effect.update("FactorCalculationData", |factor| {
                let active = factor
                    .int("effect_changed_timestamp", -1)
                    .wrapping_sub(duration);
                factor.remove("effect_changed_timestamp");
                factor.set("ticks_active", D::Int(active));
            });
        });
    }
    if node == Node::ItemStack {
        if [
            "minecraft:potion",
            "minecraft:splash_potion",
            "minecraft:lingering_potion",
            "minecraft:tipped_arrow",
        ]
        .iter()
        .any(|id| tag.id_is(id))
        {
            tag.update("tag", |tag| tag.update("CustomPotionEffects", list));
        }
    } else {
        for field in ["Effects", "ActiveEffects", "CustomPotionEffects"] {
            tag.update(field, list);
        }
    }
}

pub(super) fn empty_hotbar(tag: &mut D) {
    let clear = |bar: &mut D| {
        bar.each(|item| {
            if item.get("id").and_then(D::as_str).is_none()
                || item.id_is("minecraft:air")
                || item.int("Count", 0) <= 0
            {
                *item = D::compound([]);
            }
        })
    };
    if let Some(bars) = tag.as_map_mut() {
        bars.values_mut().for_each(clear);
    }
}

pub(super) fn empty_trade(tag: &mut D) {
    let valid = tag.get("buyB").is_some_and(|item| {
        item.get("id").and_then(D::as_str).is_some()
            && !item.id_is("minecraft:air")
            && item.int("count", 0) != 0
    });
    if !valid {
        tag.remove("buyB");
    }
}

pub(super) fn silent(tag: &mut D) {
    if tag.id_is("ArmorStand") && tag.boolean("Silent", false) && !tag.boolean("Marker", false) {
        tag.remove("Silent");
    }
}

pub(super) fn old_block_id(block: &D) -> Option<i32> {
    if let Some(name) = block.as_str() {
        let name = namespaced(name);
        return Some(
            tables::LEGACY_BLOCK_IDS
                .iter()
                .find_map(|&(key, id)| (key == name).then_some(id))
                .unwrap_or_default(),
        );
    }
    block.as_i32()
}

pub(super) fn block_state(tag: &mut D) {
    let (old, data, new) = match tag.string("id").trim_start_matches("minecraft:") {
        "falling_block" => {
            let block = tag
                .get("Block")
                .and_then(old_block_id)
                .or_else(|| tag.get("TileID").and_then(D::as_i32))
                .unwrap_or_else(|| tag.int("Tile", 0) & 0xff);
            let data = tag.int("Data", 0) & 15;
            for field in ["Block", "TileID", "Tile", "Data"] {
                tag.remove(field);
            }
            tag.set("BlockState", state::legacy_block_state((block << 4) | data));
            return;
        }
        "enderman" => ("carried", "carriedData", "carriedBlockState"),
        "arrow" | "spectral_arrow" => ("inTile", "inData", "inBlockState"),
        "egg" | "ender_pearl" | "fireball" | "potion" | "small_fireball" | "snowball"
        | "wither_skull" | "xp_bottle" => {
            if tag.get("inTile").and_then(old_block_id).is_some() {
                tag.remove("inTile");
            }
            return;
        }
        "commandblock_minecart"
        | "minecart"
        | "chest_minecart"
        | "furnace_minecart"
        | "tnt_minecart"
        | "hopper_minecart"
        | "spawner_minecart" => ("DisplayTile", "DisplayData", "DisplayState"),
        _ => return,
    };
    let metadata = tag.int(data, 0) & 15;
    tag.remove(data);
    if let Some(block) = tag.get(old).and_then(old_block_id) {
        tag.remove(old);
        tag.set(new, state::legacy_block_state((block << 4) | metadata));
    }
}

pub(super) fn cat_split(tag: &mut D) {
    if !tag.id_is("minecraft:ocelot") {
        return;
    }
    let cat_type = tag.int("CatType", 0);
    if (1..4).contains(&cat_type) {
        tag.set("CatType", D::Int(cat_type));
        tag.set("OwnerUUID", tag.string("OwnerUUID").to_owned().into());
        tag.set("id", "minecraft:cat".into());
    }
}

pub(super) fn cod_salmon(node: Node, tag: &mut D) {
    let (entities, eggs) = tables::COD_SALMON.split_at(2);
    match node {
        Node::Entity => misc::rename_id(tag, entities),
        Node::ItemName => misc::rename_value(tag, eggs),
        Node::ItemStack => misc::rename_id(tag, eggs),
        _ => {}
    }
}

pub(super) fn custom_name(tag: &mut D) {
    if let Some(name) = tag.get("CustomName").and_then(D::as_str) {
        if name.is_empty() {
            tag.remove("CustomName");
        } else if !tag.id_is("minecraft:commandblock_minecart") {
            tag.set("CustomName", misc::text_component(name));
        }
    }
}

pub(super) fn guardian(tag: &mut D) {
    if tag.id_is("Guardian") && tag.boolean("Elder", false) {
        tag.set("id", "ElderGuardian".into());
    }
}

pub(super) fn equipment(tag: &mut D) {
    if let Some(D::List(items)) = tag.remove("Equipment") {
        let mut items = items.into_iter();
        if let Some(hand) = items.next() {
            tag.set("HandItems", D::List(vec![hand, D::compound([])]));
        }
        let mut armor: Vec<_> = items.take(4).collect();
        if !armor.is_empty() {
            armor.resize(4, D::compound([]));
            tag.set("ArmorItems", D::List(armor));
        }
    }
    if let Some(D::List(chances)) = tag.remove("DropChances") {
        let mut chances = chances
            .iter()
            .map(|chance| D::Float(chance.as_f64().unwrap_or_default() as f32))
            .chain(std::iter::repeat(D::Float(0.0)));
        let hand = chances.by_ref().take(1).chain([D::Float(0.0)]).collect();
        if tag.get("HandDropChances").is_none() {
            tag.set("HandDropChances", D::List(hand));
        }
        if tag.get("ArmorDropChances").is_none() {
            tag.set("ArmorDropChances", D::List(chances.take(4).collect()));
        }
    }
}

pub(super) fn fall_distance(tag: &mut D) {
    tag.rename_with("FallDistance", "fall_distance", |value| {
        *value = D::Double((value.as_f64().unwrap_or_default() as f32).into());
    });
}

pub(super) fn fields(tag: &mut D, options: &FixOptions<'_>) -> Result<(), FixError> {
    if let Some(choice) = options.choice {
        if tag.id_is(choice) {
            tag.rename_fields(options.renames);
        }
    } else if tag.id_is("minecraft:painting") {
        tag.rename_fields(&[("Motive", "variant"), ("Facing", "facing")]);
    } else if tag.id_is("minecraft:tnt_minecart") {
        tag.rename("TNTFuse", "fuse");
    }
    Ok(())
}

pub(super) fn goat(tag: &mut D) {
    if tag.id_is("minecraft:goat") {
        tag.set("HasLeftHorn", true.into());
        tag.set("HasRightHorn", true.into());
    }
}

pub(super) fn health(tag: &mut D) {
    let health = tag.number("HealF");
    if health.is_some() {
        tag.remove("HealF");
    }
    if let Some(value) = health.or_else(|| tag.number("Health")) {
        tag.set("Health", D::Float(value as f32));
    }
}

pub(super) fn saddle(tag: &mut D) {
    if tag.id_is("EntityHorse")
        && tag.get("SaddleItem").and_then(D::as_map).is_none()
        && tag.boolean("Saddle", false)
    {
        tag.set(
            "SaddleItem",
            D::compound([
                ("id", "minecraft:saddle".into()),
                ("Count", D::Byte(1)),
                ("Damage", D::Short(0)),
            ]),
        );
    }
}

pub(super) fn horse_split(tag: &mut D) {
    if tag.id_is("EntityHorse") {
        let id = match tag.int("Type", 0) {
            1 => "Donkey",
            2 => "Mule",
            3 => "ZombieHorse",
            4 => "SkeletonHorse",
            _ => "Horse",
        };
        tag.set("id", id.into());
        tag.remove("Type");
    }
}

pub(super) fn entity_id(node: Node, tag: &mut D) {
    if node == Node::ItemStack {
        let item_id = namespaced(tag.string("id"));
        let expected = tables::ITEM_ENTITIES
            .iter()
            .find_map(|&(item, entity)| (item == item_id).then_some(entity));
        tag.update("tag", |tag| {
            tag.update("EntityTag", |entity| {
                if entity.get("id").is_none() {
                    if let Some(expected) = expected {
                        entity.set("id", expected.into());
                    }
                } else {
                    misc::rename_id(entity, tables::ENTITIES);
                }
            })
        });
    } else {
        misc::rename_id(tag, tables::ENTITIES);
    }
}

pub(super) fn frame_direction(tag: &mut D) {
    if tag.id_is("minecraft:item_frame") {
        let facing = match tag.int("Facing", 0) as i8 {
            0 => 3,
            1 => 4,
            3 => 5,
            _ => 2,
        };
        tag.set("Facing", D::Byte(facing));
    }
}

pub(super) fn minecart(tag: &mut D) {
    if tag.id_is("Minecart") {
        let id = match tag.int("Type", 0) {
            1 => "MinecartChest",
            2 => "MinecartFurnace",
            _ => "MinecartRideable",
        };
        tag.set("id", id.into());
        tag.remove("Type");
    }
}

pub(super) fn painting_direction(tag: &mut D) {
    let frame = tag.id_is("ItemFrame");
    if !(frame || tag.id_is("Painting")) || tag.number("Facing").is_some() {
        return;
    }
    let direction = if tag.number("Direction").is_some() {
        let direction = (tag.int("Direction", 0) as i8).rem_euclid(4);
        let offsets = [[0, 0, 1], [-1, 0, 0], [0, 0, -1], [1, 0, 0]];
        for (key, step) in ["TileX", "TileY", "TileZ"]
            .into_iter()
            .zip(offsets[direction as usize])
        {
            tag.set(key, D::Int(tag.int(key, 0).wrapping_add(step)));
        }
        tag.remove("Direction");
        if frame && tag.number("ItemRotation").is_some() {
            tag.set(
                "ItemRotation",
                D::Byte((tag.int("ItemRotation", 0) as i8).wrapping_mul(2)),
            );
        }
        direction
    } else {
        let direction = (tag.int("Dir", 0) as i8) % 4;
        tag.remove("Dir");
        direction
    };
    tag.set("Facing", D::Byte(direction));
}
