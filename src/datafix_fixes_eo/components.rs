use super::registry::Rule;
mod item_schema;

use super::{
    Dynamic as D, Options, Target, item,
    nbt::{dye, namespaced},
    text,
};

pub(super) fn apply(rule: Rule, _: Target, tag: &mut D, _: &Options<'_>) {
    match rule {
        Rule::EquippableAssetRenameFix => tag.update("minecraft:equippable", |equip| {
            equip.rename("model", "asset_id")
        }),
        Rule::FireResistantToDamageResistantComponentFix => {
            if tag.remove("minecraft:fire_resistant").is_some() {
                tag.set(
                    "minecraft:damage_resistant",
                    D::compound([("types", D::string("#minecraft:is_fire"))]),
                );
            }
        }
        Rule::FoodToConsumableFix => {
            if let Some(mut food) = tag.remove("minecraft:food") {
                let time = food.number("eat_seconds", 1.6_f32.into()) as f32;
                let effects = food
                    .list("effects")
                    .iter()
                    .map(|effect| {
                        D::compound([
                            ("type", D::string("minecraft:apply_effects")),
                            (
                                "effects",
                                D::List(effect.get("effect").cloned().into_iter().collect()),
                            ),
                            (
                                "probability",
                                D::float(effect.number("probability", 1.0) as f32),
                            ),
                        ])
                    })
                    .collect();
                food.move_field("using_converts_to", tag, "minecraft:use_remainder");
                food.remove_fields(&["eat_seconds", "effects"]);
                tag.set("minecraft:food", food);
                tag.set(
                    "minecraft:consumable",
                    D::compound([
                        ("consume_seconds", D::float(time)),
                        ("on_consume_effects", D::List(effects)),
                    ]),
                );
            }
        }
        Rule::InvalidLockComponentFix => remove_broken_lock(tag, "minecraft:lock"),
        Rule::LockComponentPredicateFix => {
            if let Some(lock) = tag.remove("minecraft:lock")
                && let Some(name) = lock.as_str().filter(|name| !name.is_empty())
            {
                let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
                tag.set(
                    "minecraft:lock",
                    D::compound([(
                        "components",
                        D::compound([(
                            "minecraft:custom_name",
                            D::string(format!("\"{escaped}\"")),
                        )]),
                    )]),
                );
            }
        }
        Rule::LodestoneCompassComponentFix => {
            if let Some(mut old) = tag.remove("minecraft:lodestone_target") {
                let pos = old.remove("pos");
                let dimension = old.remove("dimension");
                if let (Some(pos), Some(dimension)) = (pos, dimension) {
                    old.set(
                        "target",
                        D::compound([("pos", pos), ("dimension", dimension)]),
                    );
                }
                tag.set("minecraft:lodestone_tracker", old);
            }
        }
        Rule::MapColorComponentRemovalFix => {
            tag.remove("minecraft:map_color");
        }
        _ => {}
    }
}

pub(super) fn remove_broken_lock(tag: &mut D, field: &str) {
    let broken = tag
        .get(field)
        .and_then(D::as_map)
        .filter(|map| map.len() == 1)
        .and_then(|map| map.get("components"))
        .and_then(D::as_map)
        .filter(|map| map.len() == 1)
        .and_then(|map| map.get("minecraft:custom_name"))
        .and_then(D::as_str)
        == Some("\"\"");
    if broken {
        tag.remove(field);
    }
}

pub(super) fn spawner_variant(tag: &mut D, id: &str) {
    tag.update("components", |components| {
        if id == "minecraft:painting" {
            let Some(entity) = components.get_mut("minecraft:entity_data") else {
                return;
            };
            if entity.str("id") != "minecraft:painting" {
                return;
            }
            let variant = entity.remove("variant");
            if entity.as_map().is_some_and(|m| m.len() == 1) {
                components.remove("minecraft:entity_data");
            }
            if let Some(variant) = variant {
                components.set("minecraft:painting/variant", variant);
            }
            return;
        }
        let Some(bucket) = components.get_mut("minecraft:bucket_entity_data") else {
            return;
        };
        match id {
            "minecraft:salmon_bucket" => {
                if let Some(size) = bucket.remove("type") {
                    components.set("minecraft:salmon/size", size);
                }
            }
            "minecraft:axolotl_bucket" => {
                if let Some(n) = bucket.get("Variant").and_then(D::as_i32) {
                    bucket.remove("Variant");
                    let variant = match n {
                        1 => "wild",
                        2 => "gold",
                        3 => "cyan",
                        4 => "blue",
                        _ => "lucy",
                    };
                    components.set("minecraft:axolotl/variant", D::string(variant));
                }
            }
            "minecraft:tropical_fish_bucket" => {
                if let Some(n) = bucket.get("BucketVariantTag").and_then(D::as_i32) {
                    bucket.remove("BucketVariantTag");
                    let pattern = match n & 65535 {
                        1 => "flopper",
                        256 => "sunstreak",
                        257 => "stripey",
                        512 => "snooper",
                        513 => "glitter",
                        768 => "dasher",
                        769 => "blockfish",
                        1024 => "brinely",
                        1025 => "betty",
                        1280 => "spotty",
                        1281 => "clayfish",
                        _ => "kob",
                    };
                    components.set("minecraft:tropical_fish/pattern", D::string(pattern));
                    components.set(
                        "minecraft:tropical_fish/base_color",
                        D::string(dye((n >> 16) & 255)),
                    );
                    components.set(
                        "minecraft:tropical_fish/pattern_color",
                        D::string(dye((n >> 24) & 255)),
                    );
                }
            }
            _ => {}
        }
    });
}

fn nonempty_map(value: &D) -> bool {
    value.as_map().is_none_or(|map| !map.is_empty())
}

pub(super) fn componentize(stack: &mut D) {
    componentize_at(stack, 0);
}

fn componentize_at(stack: &mut D, depth: usize) {
    if depth >= 256 {
        return;
    }
    let nested = |value: &mut D| componentize_at(value, depth + 1);
    let (Some(id), Some(count)) = (
        stack.get("id").and_then(D::as_str),
        stack.get("Count").and_then(D::as_i32),
    ) else {
        return;
    };
    let id = namespaced(id).into_owned();
    let mut tag = stack.remove("tag").unwrap_or_else(D::empty_map);
    item_schema::visit(&mut tag, &id, nested);
    let mut components = D::empty_map();
    let flags = tag
        .remove("HideFlags")
        .and_then(|value| value.as_i32())
        .unwrap_or(0);

    for (old, new) in [
        ("Damage", "minecraft:damage"),
        ("RepairCost", "minecraft:repair_cost"),
    ] {
        if let Some(value) = tag.remove(old).filter(|v| *v != D::Int(0)) {
            components.set(new, value);
        }
    }
    tag.move_field(
        "CustomModelData",
        &mut components,
        "minecraft:custom_model_data",
    );
    if let Some(mut state) = tag.remove("BlockStateTag") {
        if let Some(map) = state.as_map_mut() {
            for (key, value) in map {
                if BOOL_PROPERTIES.contains(&key.as_str()) && value.as_f64().is_some() {
                    *value = D::string((value.as_f64().unwrap_or_default() != 0.0).to_string());
                } else if let Some(number) = text::number_string(value) {
                    *value = D::string(number);
                }
            }
        }
        components.set("minecraft:block_state", state);
    }
    tag.move_field("EntityTag", &mut components, "minecraft:entity_data");
    if let Some(mut block) = tag.remove("BlockEntityTag") {
        block_entity(&mut block, &mut components);
        if block
            .as_map()
            .is_none_or(|map| map.keys().any(|k| k != "id"))
        {
            components.set("minecraft:block_entity_data", block);
        }
    }
    if tag.flag("Unbreakable", false) {
        components.set(
            "minecraft:unbreakable",
            tooltip(D::empty_map(), flags & 4 != 0),
        );
    }
    tag.remove("Unbreakable");
    enchantments(
        &mut tag,
        &mut components,
        "Enchantments",
        "minecraft:enchantments",
        flags & 1 != 0,
    );
    if id == "minecraft:enchanted_book" {
        enchantments(
            &mut tag,
            &mut components,
            "StoredEnchantments",
            "minecraft:stored_enchantments",
            flags & 32 != 0,
        );
    }

    display(&mut tag, &mut components, &id, flags & 64 != 0);
    for (old, new, mask) in [
        ("CanDestroy", "minecraft:can_break", 8),
        ("CanPlaceOn", "minecraft:can_place_on", 16),
    ] {
        if let Some(raw) = tag.remove(old) {
            let predicates = raw
                .as_list()
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.as_str().map_or_else(|| entry.clone(), predicate))
                .collect();
            components.set(
                new,
                tooltip(
                    D::compound([("predicates", D::List(predicates))]),
                    flags & mask != 0,
                ),
            );
        }
    }
    if let Some(raw) = tag.remove("AttributeModifiers") {
        let modifiers = raw
            .as_list()
            .unwrap_or_default()
            .iter()
            .map(attribute_modifier)
            .collect();
        components.set(
            "minecraft:attribute_modifiers",
            tooltip(
                D::compound([("modifiers", D::List(modifiers))]),
                flags & 2 != 0,
            ),
        );
    }
    if let Some(trim) = tag.remove("Trim") {
        components.set("minecraft:trim", tooltip(trim, flags & 128 != 0));
    }
    if flags & 32 != 0 {
        components.set("minecraft:hide_additional_tooltip", D::empty_map());
    }

    match id.as_str() {
        "minecraft:crossbow" => {
            tag.remove("Charged");
            move_nonempty_list(
                &mut tag,
                &mut components,
                "ChargedProjectiles",
                "minecraft:charged_projectiles",
            );
        }
        "minecraft:bundle" => move_nonempty_list(
            &mut tag,
            &mut components,
            "Items",
            "minecraft:bundle_contents",
        ),
        "minecraft:filled_map" => map_decorations(&mut tag, &mut components),
        "minecraft:writable_book" | "minecraft:written_book" => {
            books(&mut tag, &mut components, id == "minecraft:written_book")
        }
        "minecraft:suspicious_stew" => tag.move_field(
            "effects",
            &mut components,
            "minecraft:suspicious_stew_effects",
        ),
        "minecraft:debug_stick" => tag.move_field(
            "DebugProperty",
            &mut components,
            "minecraft:debug_stick_state",
        ),
        "minecraft:pufferfish_bucket"
        | "minecraft:salmon_bucket"
        | "minecraft:cod_bucket"
        | "minecraft:tropical_fish_bucket"
        | "minecraft:axolotl_bucket"
        | "minecraft:tadpole_bucket" => {
            let mut data = D::empty_map();
            for key in [
                "NoAI",
                "Silent",
                "NoGravity",
                "Glowing",
                "Invulnerable",
                "Health",
                "Age",
                "Variant",
                "HuntingCooldown",
                "BucketVariantTag",
            ] {
                tag.move_field(key, &mut data, key);
            }
            if nonempty_map(&data) {
                components.set("minecraft:bucket_entity_data", data);
            }
        }
        "minecraft:goat_horn" => {
            tag.move_field("instrument", &mut components, "minecraft:instrument")
        }
        "minecraft:knowledge_book" => {
            tag.move_field("Recipes", &mut components, "minecraft:recipes")
        }
        "minecraft:compass" => lodestone(&mut tag, &mut components),
        "minecraft:firework_rocket" | "minecraft:firework_star" => {
            fireworks(&mut tag, &mut components, id == "minecraft:firework_rocket")
        }
        "minecraft:player_head" => {
            if let Some(owner) = tag.remove("SkullOwner") {
                components.set("minecraft:profile", profile(owner));
            }
        }
        _ if item::is_potion_holder(&id) => potion_contents(&mut tag, &mut components),
        _ => {}
    }
    if nonempty_map(&tag) {
        components.set("minecraft:custom_data", tag);
    }

    stack.remove("Count");
    stack.set("id", D::string(id));
    stack.set("count", D::Int(count));
    if nonempty_map(&components) {
        item_schema::unpack_component_stacks(&mut components);
        stack.set("components", components);
    }
}

fn tooltip(mut value: D, hide: bool) -> D {
    if hide {
        value.set("show_in_tooltip", D::boolean(false));
    }
    value
}

fn move_nonempty_list(tag: &mut D, components: &mut D, old: &str, new: &str) {
    if let Some(raw) = tag
        .remove(old)
        .filter(|v| v.as_list().is_none_or(|l| !l.is_empty()))
    {
        components.set(new, raw);
    }
}

fn block_entity(tag: &mut D, components: &mut D) {
    tag.move_field("Lock", components, "minecraft:lock");
    if let Some(table) = tag.remove("LootTable") {
        let mut loot = D::compound([("loot_table", table)]);
        let seed = tag
            .remove("LootTableSeed")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if seed != 0 {
            loot.set("seed", D::Long(seed));
        }
        components.set("minecraft:container_loot", loot);
    }
    let id = tag.str("id").to_owned();
    match namespaced(&id).as_ref() {
        "minecraft:skull" => {
            tag.move_field("note_block_sound", components, "minecraft:note_block_sound")
        }
        "minecraft:decorated_pot" => {
            tag.move_field("sherds", components, "minecraft:pot_decorations");
            if let Some(item) = tag.remove("item") {
                components.set(
                    "minecraft:container",
                    D::List(vec![D::compound([("slot", D::Int(0)), ("item", item)])]),
                );
            }
        }
        "minecraft:banner" => {
            tag.move_field("patterns", components, "minecraft:banner_patterns");
            if let Some(base) = tag.remove("Base").and_then(|v| v.as_i32()) {
                components.set("minecraft:base_color", D::string(dye(base)));
            }
        }
        "minecraft:shulker_box"
        | "minecraft:chest"
        | "minecraft:trapped_chest"
        | "minecraft:furnace"
        | "minecraft:ender_chest"
        | "minecraft:dispenser"
        | "minecraft:dropper"
        | "minecraft:brewing_stand"
        | "minecraft:hopper"
        | "minecraft:barrel"
        | "minecraft:smoker"
        | "minecraft:blast_furnace"
        | "minecraft:campfire"
        | "minecraft:chiseled_bookshelf"
        | "minecraft:crafter" => {
            if let Some(D::List(items)) = tag
                .remove("Items")
                .filter(|v| v.as_list().is_some_and(|l| !l.is_empty()))
            {
                components.set(
                    "minecraft:container",
                    D::List(
                        items
                            .into_iter()
                            .map(|mut item| {
                                let slot = item.int("Slot", 0) & 255;
                                item.remove("Slot");
                                D::compound([("slot", D::Int(slot)), ("item", item)])
                            })
                            .collect(),
                    ),
                );
            }
        }
        "minecraft:beehive" => tag.move_field("bees", components, "minecraft:bees"),
        _ => {}
    }
}

fn enchantments(tag: &mut D, components: &mut D, key: &str, name: &str, hide: bool) {
    let raw = tag.remove(key);
    let mut levels = D::empty_map();
    for entry in raw.as_ref().and_then(D::as_list).unwrap_or_default() {
        if let (Some(id), Some(level)) = (
            entry.get("id").and_then(D::as_str),
            entry.get("lvl").and_then(D::as_i32),
        ) && level > 0
        {
            levels.set(id, D::Int(level.min(255)));
        }
    }
    let empty = !nonempty_map(&levels);
    if !empty || hide {
        components.set(name, tooltip(D::compound([("levels", levels)]), hide));
    }
    if empty && raw.is_some() {
        components.set("minecraft:enchantment_glint_override", D::boolean(true));
    }
}

fn valid_text(value: &D) -> bool {
    value
        .as_str()
        .is_some_and(|s| text::parse_json(s, false).is_some())
}

fn display(tag: &mut D, components: &mut D, id: &str, hide_dye: bool) {
    let mut display = tag.remove("display").unwrap_or_else(D::empty_map);
    if let Some(name) = display.remove("Name").filter(valid_text) {
        components.set("minecraft:custom_name", name);
    }
    if let Some(lore) = display.remove("Lore") {
        components.set(
            "minecraft:lore",
            D::List(
                lore.as_list()
                    .unwrap_or_default()
                    .iter()
                    .filter(|value| valid_text(value))
                    .cloned()
                    .collect(),
            ),
        );
    }
    let color = display.remove("color").and_then(|v| v.as_i32());
    if color.is_some() || hide_dye {
        components.set(
            "minecraft:dyed_color",
            tooltip(
                D::compound([("rgb", D::Int(color.unwrap_or(10511680)))]),
                hide_dye,
            ),
        );
    }
    if let Some(D::String(key)) = display.remove("LocName") {
        components.set(
            "minecraft:item_name",
            D::string(format!("{{\"translate\":{}}}", text::quote(&key))),
        );
    }
    if id == "minecraft:filled_map" {
        display.move_field("MapColor", components, "minecraft:map_color");
    }
    if nonempty_map(&display) {
        tag.set("display", display);
    }
}

fn predicate(value: &str) -> D {
    let end = value.find(['[', '{']).unwrap_or(value.len());
    let mut result = D::compound([("blocks", D::string(namespaced(value[..end].trim())))]);
    if let (Some(open), Some(close)) = (value.find('['), value.find(']'))
        && let Some(raw) = value.get(open + 1..close)
    {
        let mut state = D::empty_map();
        for property in raw.split(',') {
            if let Some((key, value)) = property.split_once('=') {
                state.set(key.trim(), D::string(value.trim()));
            }
        }
        result.set("state", state);
    }
    if let (Some(open), Some(close)) = (value.find('{'), value.find('}'))
        && let Some(nbt) = value.get(open..=close)
    {
        result.set("nbt", D::string(nbt));
    }
    result
}

fn attribute_modifier(source: &D) -> D {
    let mut result = D::compound([
        ("name", D::string("")),
        ("amount", D::double(0.0)),
        ("operation", D::string("add_value")),
    ]);
    for (old, new) in [
        ("AttributeName", "type"),
        ("Slot", "slot"),
        ("UUID", "uuid"),
        ("Name", "name"),
        ("Amount", "amount"),
    ] {
        if let Some(value) = source.get(old) {
            result.set(new, value.clone());
        }
    }
    let operation = match source.int("Operation", 0) {
        1 => "add_multiplied_base",
        2 => "add_multiplied_total",
        _ => "add_value",
    };
    result.set("operation", D::string(operation));
    result
}

fn map_decorations(tag: &mut D, components: &mut D) {
    tag.move_field("map", components, "minecraft:map_id");
    if let Some(mut raw) = tag.remove("Decorations") {
        let mut decorations = super::MapTag::new();
        if let D::List(list) = &mut raw {
            for entry in list {
                let key = match entry.remove("id") {
                    None => String::new(),
                    Some(D::String(key)) => key,
                    _ => continue,
                };
                let kind = MAP_TYPES
                    .get(entry.int("type", 0) as usize)
                    .copied()
                    .unwrap_or("player");
                decorations.entry(key).or_insert_with(|| {
                    D::compound([
                        ("type", D::string(kind)),
                        ("x", D::double(entry.number("x", 0.0))),
                        ("z", D::double(entry.number("z", 0.0))),
                        ("rotation", D::float(entry.number("rot", 0.0) as f32)),
                    ])
                });
            }
        }
        if !decorations.is_empty() {
            components.set("minecraft:map_decorations", D::Compound(decorations));
        }
    }
}

fn potion_contents(tag: &mut D, components: &mut D) {
    let mut contents = D::empty_map();
    if let Some(D::String(potion)) = tag
        .remove("Potion")
        .filter(|v| v.as_str() != Some("minecraft:empty"))
    {
        contents.set("potion", D::string(potion));
    }
    tag.move_field("CustomPotionColor", &mut contents, "custom_color");
    tag.move_field("custom_potion_effects", &mut contents, "custom_effects");
    if nonempty_map(&contents) {
        components.set("minecraft:potion_contents", contents);
    }
}

fn filtered(raw: &str, filtered: Option<&str>) -> D {
    let mut result = D::compound([("raw", D::string(raw))]);
    if let Some(value) = filtered {
        result.set("filtered", D::string(value));
    }
    result
}

fn books(tag: &mut D, components: &mut D, written: bool) {
    let pages = tag.remove("pages");
    let filtered_pages = tag.remove("filtered_pages").unwrap_or_else(D::empty_map);
    let mut contents = D::empty_map();
    if let Some(D::List(pages)) = pages.filter(|v| v.as_list().is_some_and(|list| !list.is_empty()))
    {
        contents.set(
            "pages",
            D::List(
                pages
                    .iter()
                    .enumerate()
                    .map(|(i, page)| {
                        filtered(
                            page.as_str().unwrap_or_default(),
                            filtered_pages
                                .get(&i.to_string())
                                .map(|v| v.as_str().unwrap_or_default()),
                        )
                    })
                    .collect(),
            ),
        );
    }
    if written {
        let title = tag.remove("title");
        let filtered_title = tag.remove("filtered_title");
        contents.set(
            "title",
            filtered(
                title.as_ref().and_then(D::as_str).unwrap_or_default(),
                filtered_title.as_ref().and_then(D::as_str),
            ),
        );
        for key in ["author", "resolved", "generation"] {
            tag.move_field(key, &mut contents, key);
        }
        components.set("minecraft:written_book_content", contents);
    } else if nonempty_map(&contents) {
        components.set("minecraft:writable_book_content", contents);
    }
}

fn lodestone(tag: &mut D, components: &mut D) {
    let pos = tag.remove("LodestonePos");
    let dimension = tag.remove("LodestoneDimension");
    if pos.is_none() && dimension.is_none() {
        return;
    }
    let mut tracker = D::empty_map();
    if let (Some(pos), Some(dim)) = (pos, dimension) {
        tracker.set("target", D::compound([("pos", pos), ("dimension", dim)]));
    }
    if !tag.flag("LodestoneTracked", true) {
        tracker.set("tracked", D::boolean(false));
    }
    tag.remove("LodestoneTracked");
    components.set("minecraft:lodestone_tracker", tracker);
}

fn fireworks(tag: &mut D, components: &mut D, rocket: bool) {
    let key = if rocket { "Fireworks" } else { "Explosion" };
    let Some(mut data) = tag.remove(key) else {
        return;
    };
    if rocket {
        let flight = data.int("Flight", 0) as i8;
        let explosions = data
            .list("Explosions")
            .iter()
            .cloned()
            .map(explosion)
            .collect();
        components.set(
            "minecraft:fireworks",
            D::compound([
                ("explosions", D::List(explosions)),
                ("flight_duration", D::Byte(flight)),
            ]),
        );
        data.remove_fields(&["Explosions", "Flight"]);
    } else {
        components.set("minecraft:firework_explosion", explosion(data.clone()));
        data.remove_fields(&["Type", "Colors", "FadeColors", "Trail", "Flicker"]);
    }
    if nonempty_map(&data) {
        tag.set(key, data);
    }
}

fn explosion(mut data: D) -> D {
    let shape = match data.int("Type", 0) {
        1 => "large_ball",
        2 => "star",
        3 => "creeper",
        4 => "burst",
        _ => "small_ball",
    };
    data.set("shape", D::string(shape));
    data.remove("Type");
    data.renames(&[
        ("Colors", "colors"),
        ("FadeColors", "fade_colors"),
        ("Trail", "has_trail"),
        ("Flicker", "has_twinkle"),
    ]);
    data
}

fn profile(mut owner: D) -> D {
    let mut profile = D::empty_map();
    let name = owner.as_str().unwrap_or_else(|| owner.str("Name"));
    if name.len() <= 16 && name.bytes().all(|c| (33..127).contains(&c)) {
        profile.set("name", D::string(name));
    }
    owner.move_field("Id", &mut profile, "id");
    if let Some(D::Compound(properties)) = owner.remove("Properties").filter(nonempty_map) {
        let properties = properties
            .into_iter()
            .flat_map(|(name, list)| {
                let D::List(list) = list else {
                    return Vec::new();
                };
                list.into_iter()
                    .map(|property| {
                        let mut result = D::compound([
                            ("name", D::string(&name)),
                            ("value", D::string(property.str("Value"))),
                        ]);
                        if let Some(D::String(signature)) = property.get("Signature") {
                            result.set("signature", D::string(signature));
                        }
                        result
                    })
                    .collect()
            })
            .collect();
        profile.set("properties", D::List(properties));
    }
    profile
}

const BOOL_PROPERTIES: &[&str] = &[
    "attached",
    "bottom",
    "conditional",
    "disarmed",
    "drag",
    "enabled",
    "extended",
    "eye",
    "falling",
    "hanging",
    "has_bottle_0",
    "has_bottle_1",
    "has_bottle_2",
    "has_record",
    "has_book",
    "inverted",
    "in_wall",
    "lit",
    "locked",
    "occupied",
    "open",
    "persistent",
    "powered",
    "short",
    "signal_fire",
    "snowy",
    "triggered",
    "unstable",
    "waterlogged",
    "berries",
    "bloom",
    "shrieking",
    "can_summon",
    "up",
    "down",
    "north",
    "east",
    "south",
    "west",
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
    "cracked",
    "crafting",
];

const MAP_TYPES: &[&str] = &[
    "player",
    "frame",
    "red_marker",
    "blue_marker",
    "target_x",
    "target_point",
    "player_off_map",
    "player_off_limits",
    "mansion",
    "monument",
    "banner_white",
    "banner_orange",
    "banner_magenta",
    "banner_light_blue",
    "banner_yellow",
    "banner_lime",
    "banner_pink",
    "banner_gray",
    "banner_light_gray",
    "banner_cyan",
    "banner_purple",
    "banner_blue",
    "banner_brown",
    "banner_green",
    "banner_red",
    "banner_black",
    "red_x",
    "village_desert",
    "village_plains",
    "village_savanna",
    "village_snowy",
    "village_taiga",
    "jungle_temple",
    "swamp_hut",
];
