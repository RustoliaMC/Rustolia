use super::*;
use NbtValue::{Compound, List};
use components::take;

pub(super) fn convert(d: &mut MapTag) {
    let Some(id) = d.get("id").and_then(NbtValue::as_str).map(str::to_owned) else {
        return;
    };
    if d.number("Count").is_none() {
        return;
    }
    let count = d.int("Count", 0);
    d.remove("Count");
    d.set("count", count);
    let mut tag = match d.remove("tag") {
        Some(Compound(map)) => map,
        _ => MapTag::new(),
    };
    let mut c = take(
        &mut tag,
        &[
            ("CustomModelData", "minecraft:custom_model_data"),
            ("EntityTag", "minecraft:entity_data"),
        ],
    );
    for (old, new) in [
        ("Damage", "minecraft:damage"),
        ("RepairCost", "minecraft:repair_cost"),
    ] {
        let n = tag.int(old, 0);
        tag.remove(old);
        if n != 0 {
            c.set(new, n);
        }
    }
    if let Some(Compound(mut state)) = tag.remove("BlockStateTag") {
        for (key, v) in &mut state {
            if let Some(n) = v.as_f64() {
                *v = if BOOL_BLOCK_PROPERTIES.contains(&key.as_str()) {
                    (n as i64 as i8 != 0).to_string().into()
                } else {
                    match v {
                        NbtValue::Float(f) => float_string(f32::from_bits(*f).to_string()),
                        NbtValue::Double(f) => float_string(f64::from_bits(*f).to_string()),
                        _ => v.as_i64().unwrap_or_default().to_string(),
                    }
                    .into()
                };
            }
        }
        c.set("minecraft:block_state", state);
    }
    if let Some(Compound(mut tile)) = tag.remove("BlockEntityTag") {
        tile_components(&mut tile, &mut c);
        if tile.len() > 1 || tile.len() == 1 && !tile.contains_key("id") {
            c.set("minecraft:block_entity_data", tile);
        }
    }
    let flags = tag.int("HideFlags", 0);
    tag.remove("HideFlags");
    let unbreakable = tag.int("Unbreakable", 0) != 0;
    tag.remove("Unbreakable");
    if unbreakable {
        c.set(
            "minecraft:unbreakable",
            visible(MapTag::new(), flags & 4 != 0),
        );
    }
    enchantments(
        &mut tag,
        &mut c,
        "Enchantments",
        "minecraft:enchantments",
        flags & 1 != 0,
    );
    display(&mut tag, &mut c, &id, flags);
    for (old, new, flag) in [
        ("CanDestroy", "minecraft:can_break", 8),
        ("CanPlaceOn", "minecraft:can_place_on", 16),
    ] {
        if let Some(List(list)) = tag.remove(old) {
            let predicates = list
                .into_iter()
                .map(|v| {
                    if let Some(s) = v.as_str() {
                        predicate(s).into()
                    } else {
                        v
                    }
                })
                .collect::<Vec<_>>();
            c.set(
                new,
                visible(compound!("predicates": predicates), flags & flag != 0),
            );
        }
    }
    if let Some(List(list)) = tag.remove("AttributeModifiers") {
        if !list.is_empty() {
            let modifiers: Vec<NbtValue> = list
                .into_iter()
                .map(|v| {
                    let mut attr =
                        compound!("name": "", "amount": 0.0f64, "operation": "add_value");
                    if let Compound(mut input) = v {
                        let op = match input.int("Operation", 0) {
                            1 => "add_multiplied_base",
                            2 => "add_multiplied_total",
                            _ => "add_value",
                        };
                        attr.extend(take(
                            &mut input,
                            &[
                                ("AttributeName", "type"),
                                ("Slot", "slot"),
                                ("UUID", "uuid"),
                                ("Name", "name"),
                                ("Amount", "amount"),
                            ],
                        ));
                        attr.set("operation", op);
                    }
                    attr.into()
                })
                .collect();
            c.set(
                "minecraft:attribute_modifiers",
                visible(compound!("modifiers": modifiers), flags & 2 != 0),
            );
        }
    }
    if let Some(mut trim) = tag.remove("Trim") {
        if flags & 128 != 0 {
            if let Some(m) = trim.as_map_mut() {
                m.set("show_in_tooltip", false);
            }
        }
        c.set("minecraft:trim", trim);
    }
    if flags & 32 != 0 {
        c.set("minecraft:hide_additional_tooltip", MapTag::new());
    }
    match id.as_str() {
        "minecraft:enchanted_book" => enchantments(
            &mut tag,
            &mut c,
            "StoredEnchantments",
            "minecraft:stored_enchantments",
            flags & 32 != 0,
        ),
        "minecraft:crossbow" => {
            tag.remove("Charged");
            move_nonempty(
                &mut tag,
                &mut c,
                "ChargedProjectiles",
                "minecraft:charged_projectiles",
            );
        }
        "minecraft:bundle" => move_nonempty(&mut tag, &mut c, "Items", "minecraft:bundle_contents"),
        "minecraft:filled_map" => map_components(&mut tag, &mut c),
        "minecraft:potion"
        | "minecraft:splash_potion"
        | "minecraft:lingering_potion"
        | "minecraft:tipped_arrow" => {
            let mut potion = take(
                &mut tag,
                &[
                    ("CustomPotionColor", "custom_color"),
                    ("custom_potion_effects", "custom_effects"),
                ],
            );
            if let Some(NbtValue::String(id)) = tag.remove("Potion") {
                if id != "minecraft:empty" {
                    potion.set("potion", id);
                }
            }
            if !potion.is_empty() {
                c.set("minecraft:potion_contents", potion);
            }
        }
        "minecraft:writable_book" | "minecraft:written_book" => {
            book(&mut tag, &mut c, id == "minecraft:written_book")
        }
        "minecraft:suspicious_stew" => c.extend(take(
            &mut tag,
            &[("effects", "minecraft:suspicious_stew_effects")],
        )),
        "minecraft:debug_stick" => c.extend(take(
            &mut tag,
            &[("DebugProperty", "minecraft:debug_stick_state")],
        )),
        "minecraft:pufferfish_bucket"
        | "minecraft:salmon_bucket"
        | "minecraft:cod_bucket"
        | "minecraft:tropical_fish_bucket"
        | "minecraft:axolotl_bucket"
        | "minecraft:tadpole_bucket" => {
            let data: MapTag = [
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
            ]
            .into_iter()
            .filter_map(|k| Some((k.to_owned(), tag.remove(k)?)))
            .collect();
            if !data.is_empty() {
                c.set("minecraft:bucket_entity_data", data);
            }
        }
        "minecraft:goat_horn" => {
            c.extend(take(&mut tag, &[("instrument", "minecraft:instrument")]))
        }
        "minecraft:knowledge_book" => c.extend(take(&mut tag, &[("Recipes", "minecraft:recipes")])),
        "minecraft:compass" => compass(&mut tag, &mut c),
        "minecraft:firework_rocket" => rocket(&mut tag, &mut c),
        "minecraft:firework_star" => star(&mut tag, &mut c),
        "minecraft:player_head" => {
            if let Some(owner) = tag.remove("SkullOwner") {
                c.set("minecraft:profile", profile(owner));
            }
        }
        _ => {}
    }
    if !tag.is_empty() {
        c.set("minecraft:custom_data", tag);
    }
    if !c.is_empty() {
        d.set("components", c);
    }
}

fn float_string(mut s: String) -> String {
    if !s.contains(['.', 'e', 'E']) && s.as_bytes().last().is_some_and(u8::is_ascii_digit) {
        s.push_str(".0");
    }
    s
}

fn tile_components(d: &mut MapTag, c: &mut MapTag) {
    c.extend(take(d, &[("Lock", "minecraft:lock")]));
    if let Some(loot) = d.remove("LootTable") {
        let mut data = compound!("loot_table": loot);
        if let Some(seed) = d
            .remove("LootTableSeed")
            .and_then(|v| v.as_i64())
            .filter(|n| *n != 0)
        {
            data.set("seed", seed);
        }
        c.set("minecraft:container_loot", data);
    }
    match namespaced(d.str("id")).as_ref() {
        "minecraft:skull" => c.extend(take(
            d,
            &[("note_block_sound", "minecraft:note_block_sound")],
        )),
        "minecraft:decorated_pot" => {
            c.extend(take(d, &[("sherds", "minecraft:pot_decorations")]));
            if let Some(item) = d.remove("item") {
                c.set(
                    "minecraft:container",
                    vec![NbtValue::from(compound!("slot": 0, "item": item))],
                );
            }
        }
        "minecraft:banner" => {
            c.extend(take(d, &[("patterns", "minecraft:banner_patterns")]));
            if d.number("Base").is_some() {
                c.set("minecraft:base_color", components::color(d.int("Base", 0)));
                d.remove("Base");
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
            if let Some(List(items)) = d.remove("Items") {
                let items: Vec<_> = items
                    .into_iter()
                    .filter_map(|v| {
                        let Compound(mut item) = v else {
                            return None;
                        };
                        let slot = i32::from(item.int("Slot", 0) as u8);
                        item.remove("Slot");
                        Some(NbtValue::from(compound!("slot": slot, "item": item)))
                    })
                    .collect();
                if !items.is_empty() {
                    c.set("minecraft:container", items);
                }
            }
        }
        "minecraft:beehive" => c.extend(take(d, &[("bees", "minecraft:bees")])),
        _ => {}
    }
}

fn visible(mut d: MapTag, hide: bool) -> MapTag {
    if hide {
        d.set("show_in_tooltip", false);
    }
    d
}

fn enchantments(tag: &mut MapTag, c: &mut MapTag, old: &str, new: &str, hide: bool) {
    let list = tag.remove(old);
    if matches!(&list, Some(List(list)) if list.is_empty()) {
        c.set("minecraft:enchantment_glint_override", true);
    }
    let mut levels = MapTag::new();
    if let Some(List(list)) = list {
        for v in &list {
            let Some(e) = v.as_map() else {
                continue;
            };
            if let Some(id) = e.get("id").and_then(NbtValue::as_str) {
                let level = e.int("lvl", 0).clamp(0, 255);
                if level > 0 {
                    levels.set(id, level);
                }
            }
        }
    }
    if !levels.is_empty() || hide {
        c.set(new, visible(compound!("levels": levels), hide));
    }
}

fn display(tag: &mut MapTag, c: &mut MapTag, id: &str, flags: i32) {
    let mut color = None;
    if let Some(d) = tag.map_mut("display") {
        if let Some(NbtValue::String(name)) = d
            .remove("Name")
            .filter(|v| v.as_str().is_some_and(|s| parse::json(s).is_some()))
        {
            c.set("minecraft:custom_name", name);
        }
        if let Some(List(list)) = d.remove("Lore") {
            c.set(
                "minecraft:lore",
                list.into_iter()
                    .filter(|v| v.as_str().is_some_and(|s| parse::json(s).is_some()))
                    .collect::<Vec<_>>(),
            );
        }
        if d.number("color").is_some() {
            color = Some(d.int("color", 0));
            d.remove("color");
        }
        if let Some(NbtValue::String(name)) = d.remove("LocName") {
            c.set("minecraft:item_name", text::translatable(&name));
        }
        if id == "minecraft:filled_map" {
            c.extend(take(d, &[("MapColor", "minecraft:map_color")]));
        }
        if d.is_empty() {
            tag.remove("display");
        }
    }
    let hide = flags & 64 != 0;
    if hide || color.is_some() {
        c.set(
            "minecraft:dyed_color",
            visible(compound!("rgb": color.unwrap_or(0xa06540)), hide),
        );
    }
}

pub(super) fn predicate(s: &str) -> MapTag {
    let stop = s.find(['[', '{']).unwrap_or(s.len());
    let mut ret = compound!("blocks": s[..stop].trim());
    if let Some((_, tail)) = s.split_once('[') {
        if let Some((props, _)) = tail.split_once(']') {
            let state = props
                .split(',')
                .filter_map(|p| {
                    let (k, v) = p.split_once('=')?;
                    Some((k.trim().to_owned(), NbtValue::from(v)))
                })
                .collect::<MapTag>();
            ret.set("state", state);
        }
    }
    if let Some(start) = s.find('{') {
        if let Some(end) = s[start..].find('}') {
            ret.set("nbt", &s[start..start + end + 1]);
        }
    }
    ret
}

fn move_nonempty(tag: &mut MapTag, c: &mut MapTag, old: &str, new: &str) {
    if let Some(v) = tag
        .remove(old)
        .filter(|v| !v.as_list().is_some_and(<[_]>::is_empty))
    {
        c.set(new, v);
    }
}

fn map_components(tag: &mut MapTag, c: &mut MapTag) {
    c.extend(take(tag, &[("map", "minecraft:map_id")]));
    if let Some(List(list)) = tag.remove("Decorations") {
        let mut decorations = MapTag::new();
        let empty = MapTag::new();
        for v in &list {
            let d = v.as_map().unwrap_or(&empty);
            let kind = MAP_DECORATIONS
                .get(d.int("type", 0) as usize)
                .copied()
                .unwrap_or("player");
            decorations.entry(d.str("id").to_owned()).or_insert_with(|| compound!(
                "type": kind, "x": d.number("x").unwrap_or_default(), "z": d.number("z").unwrap_or_default(),
                "rotation": d.number("rot").unwrap_or_default() as f32
            ).into());
        }
        if !decorations.is_empty() {
            c.set("minecraft:map_decorations", decorations);
        }
    }
}

fn filtered(raw: &str, filtered: Option<&str>) -> MapTag {
    let mut d = compound!("raw": raw);
    if let Some(filtered) = filtered {
        d.set("filtered", filtered);
    }
    d
}

fn book(tag: &mut MapTag, c: &mut MapTag, written: bool) {
    let pages = tag.remove("pages");
    let filters = tag.remove("filtered_pages");
    let mut book = MapTag::new();
    if let Some(List(pages)) = pages.filter(|v| v.as_list().is_some_and(|l| !l.is_empty())) {
        let list: Vec<_> = pages
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let filter = filters
                    .as_ref()
                    .and_then(NbtValue::as_map)
                    .and_then(|f| f.get(&i.to_string()))
                    .and_then(NbtValue::as_str);
                NbtValue::from(filtered(v.as_str().unwrap_or_default(), filter))
            })
            .collect();
        book.set("pages", list);
    }
    if written {
        let title = tag.remove("title");
        let filtered_title = tag.remove("filtered_title");
        book.set(
            "title",
            filtered(
                title
                    .as_ref()
                    .and_then(NbtValue::as_str)
                    .unwrap_or_default(),
                filtered_title.as_ref().and_then(NbtValue::as_str),
            ),
        );
        let author = tag.remove("author");
        book.set(
            "author",
            author
                .as_ref()
                .and_then(NbtValue::as_str)
                .unwrap_or_default(),
        );
        book.extend(take(
            tag,
            &[("resolved", "resolved"), ("generation", "generation")],
        ));
        c.set("minecraft:written_book_content", book);
    } else if !book.is_empty() {
        c.set("minecraft:writable_book_content", book);
    }
}

fn compass(tag: &mut MapTag, c: &mut MapTag) {
    let target = take(
        tag,
        &[("LodestonePos", "pos"), ("LodestoneDimension", "dimension")],
    );
    if target.is_empty() {
        return;
    }
    let mut tracker = MapTag::new();
    if target.len() == 2 {
        tracker.set("target", target);
    }
    if tag
        .remove("LodestoneTracked")
        .and_then(|v| v.as_i64())
        .is_some_and(|n| n as i8 == 0)
    {
        tracker.set("tracked", false);
    }
    c.set("minecraft:lodestone_tracker", tracker);
}

fn explosion(d: &mut MapTag) {
    d.rename_all(&[
        ("Colors", "colors"),
        ("FadeColors", "fade_colors"),
        ("Trail", "has_trail"),
        ("Flicker", "has_twinkle"),
    ]);
    let shape = ["small_ball", "large_ball", "star", "creeper", "burst"]
        .get(d.int("Type", 0) as usize)
        .copied()
        .unwrap_or("small_ball");
    d.remove("Type");
    d.set("shape", shape);
}

fn rocket(tag: &mut MapTag, c: &mut MapTag) {
    let Some(raw) = tag.get_mut("Fireworks") else {
        return;
    };
    let mut explosions = Vec::new();
    let mut flight = 0;
    if let Some(d) = raw.as_map_mut() {
        flight = d.int("Flight", 0) as i8;
        d.remove("Flight");
        if let Some(List(list)) = d.remove("Explosions") {
            explosions = list;
        }
        if d.is_empty() {
            tag.remove("Fireworks");
        }
    }
    for e in explosions.iter_mut().filter_map(NbtValue::as_map_mut) {
        explosion(e);
    }
    c.set(
        "minecraft:fireworks",
        compound!("explosions": explosions, "flight_duration": flight),
    );
}

fn star(tag: &mut MapTag, c: &mut MapTag) {
    let Some(raw) = tag.get_mut("Explosion") else {
        return;
    };
    let mut converted = raw.clone();
    if let (Some(old), Some(new)) = (raw.as_map_mut(), converted.as_map_mut()) {
        explosion(new);
        for key in ["Type", "Colors", "FadeColors", "Trail", "Flicker"] {
            old.remove(key);
        }
        if old.is_empty() {
            tag.remove("Explosion");
        }
    }
    c.set("minecraft:firework_explosion", converted);
}

pub(super) fn profile(v: NbtValue) -> MapTag {
    fn valid(s: &str) -> bool {
        s.len() <= 16 && s.bytes().all(|b| b > 32 && b < 127)
    }
    let mut out = MapTag::new();
    if let Some(name) = v.as_str() {
        if valid(name) {
            out.set("name", name);
        }
        return out;
    }
    let mut d = match v {
        Compound(d) => d,
        _ => MapTag::new(),
    };
    if valid(d.str("Name")) {
        out.set("name", d.str("Name"));
    }
    out.extend(take(&mut d, &[("Id", "id")]));
    if let Some(props) = d.map("Properties").filter(|p| !p.is_empty()) {
        let mut properties: Vec<NbtValue> = Vec::new();
        for key in props.keys() {
            for v in props.list(key) {
                let value = v.as_map().map_or("", |v| v.str("Value"));
                let mut prop = compound!("name": key.as_str(), "value": value);
                if let Some(sig) = v
                    .as_map()
                    .and_then(|d| d.get("Signature"))
                    .and_then(NbtValue::as_str)
                {
                    prop.set("signature", sig);
                }
                properties.push(prop.into());
            }
        }
        out.set("properties", properties);
    }
    out
}

pub(super) fn particle(s: &str) -> MapTag {
    let (id, data) = s
        .split_once(' ')
        .map_or((s, None), |(id, data)| (id, Some(data)));
    let id = namespaced(id);
    let mut out = compound!("type": id.as_ref());
    let Some(data) = data else {
        return out;
    };
    match id.as_ref() {
        "minecraft:item" => {
            let (name, nbt) = data
                .find('{')
                .map_or((data, None), |i| (&data[..i], parse::snbt(&data[i..])));
            let mut item = compound!("id": namespaced(name).as_ref(), "Count": 1);
            if let Some(nbt) = nbt {
                item.set("tag", nbt);
            }
            out.set("item", item);
        }
        "minecraft:block"
        | "minecraft:block_marker"
        | "minecraft:falling_dust"
        | "minecraft:dust_pillar" => {
            let start = data.find('[').unwrap_or(data.len());
            let mut block = compound!("Name": namespaced(&data[..start]).as_ref());
            if let Some(props) =
                parse::particle_properties(&data[start..]).filter(|props| !props.is_empty())
            {
                block.set("Properties", props);
            }
            out.set("block_state", block);
        }
        "minecraft:dust" | "minecraft:dust_color_transition" => {
            let mut fields = data.split(' ');
            let mut parsed = || fields.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
            let mut vector = || -> Option<Vec<NbtValue>> {
                Some(vec![parsed()?.into(), parsed()?.into(), parsed()?.into()])
            };
            let from = vector();
            let scale = parsed();
            if let (Some(from), Some(scale)) = (from, scale) {
                if id == "minecraft:dust" {
                    out.set("color", from);
                    out.set("scale", scale);
                } else if let (Some(r), Some(g), Some(b)) = (parsed(), parsed(), parsed()) {
                    out.set("from_color", from);
                    out.set("scale", scale);
                    out.set("to_color", vec![NbtValue::from(r), g.into(), b.into()]);
                }
            }
        }
        "minecraft:sculk_charge" => {
            if let Some(roll) = data
                .split(' ')
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
            {
                out.set("roll", roll);
            }
        }
        "minecraft:vibration" => {
            let mut fields = data.split(' ');
            let mut next = || fields.next()?.parse::<f64>().ok().filter(|n| n.is_finite());
            if let (Some(x), Some(y), Some(z)) = (next(), next(), next()) {
                if let Some(ticks) = fields.next().and_then(|s| s.parse::<i32>().ok()) {
                    let pos: Vec<_> = [x, y, z].map(|n| NbtValue::from(n.floor() as i32)).to_vec();
                    out.set("arrival_in_ticks", ticks);
                    out.set(
                        "destination",
                        compound!("type": "minecraft:block", "pos": pos),
                    );
                }
            }
        }
        "minecraft:shriek" => {
            if let Some(delay) = data.split(' ').next().and_then(|s| s.parse::<i32>().ok()) {
                out.set("delay", delay);
            }
        }
        _ => {}
    }
    out
}

const BOOL_BLOCK_PROPERTIES: &[&str] = &[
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

const MAP_DECORATIONS: &[&str] = &[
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
