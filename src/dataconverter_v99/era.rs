//! Pre-flattening entity, item, and options migrations.
use super::{
    DataTypeId::*,
    MapTag, NbtValue as Tag, VersionRegistration,
    legacy::{item_name, potion_name, spawn_name, table},
    names::lookup,
    registry::Context,
    text,
};

pub(super) const COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "silver",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

pub(super) fn convert(rule: VersionRegistration, value: &mut Tag, _: Context) {
    let version = rule.version.data_version;
    if rule.data_type == ItemName {
        if let Some(id) = value.java_int() {
            *value = item_name(id).unwrap_or("minecraft:air").into();
        }
        return;
    }
    let Some(data) = value.as_map_mut() else {
        return;
    };
    match (version, rule.data_type) {
        (100, _) => equipment(data),
        (101, TileEntity) => {
            for key in ["Text1", "Text2", "Text3", "Text4"] {
                text::rewrite(data, key, text::lenient);
            }
        }
        (101, Entity) => data.set("CanPickUpLoot", true),
        (102, _) if rule.id.is_none() => {
            if let Some(id) = data.integer("id") {
                data.set("id", item_name(id).unwrap_or("minecraft:air"));
            }
        }
        (102, _) => {
            let damage = take_damage(data);
            let tag = data.map_or_create("tag");
            if tag.get("Potion").and_then(Tag::as_str).is_none() {
                tag.set("Potion", potion_name(damage).unwrap_or("minecraft:water"));
                if damage & 16384 != 0 {
                    data.set("id", "minecraft:splash_potion");
                }
            }
        }
        (105, _) => {
            let damage = take_damage(data);
            if let Some(name) = spawn_name(damage)
                && data
                    .map("tag")
                    .and_then(|tag| tag.map("EntityTag"))
                    .and_then(|entity| entity.get("id"))
                    .and_then(Tag::as_str)
                    .is_none()
            {
                data.map_or_create("tag")
                    .map_or_create("EntityTag")
                    .set("id", name);
            }
        }
        (106, _) => spawner(data),
        (107, _) => split(
            data,
            "Type",
            &[
                "MinecartRideable",
                "MinecartChest",
                "MinecartFurnace",
                "MinecartTNT",
                "MinecartSpawner",
                "MinecartHopper",
                "MinecartCommandBlock",
            ],
        ),
        (108, _) => {
            if let Some(uuid) = data.string("UUID") {
                data.remove("UUID");
                if let Some((most, least)) = uuid_bits(&uuid) {
                    data.set("UUIDMost", most);
                    data.set("UUIDLeast", least);
                }
            }
        }
        (109, _) => {
            let health = data.number("HealF");
            if health.is_some() {
                data.remove("HealF");
            }
            if let Some(health) = health.or_else(|| data.number("Health")) {
                data.set("Health", health as f32);
            }
        }
        (110, _) => {
            if data.boolean("Saddle") && data.map("SaddleItem").is_none() {
                data.remove("Saddle");
                data.set(
                    "SaddleItem",
                    [
                        ("id", "minecraft:saddle".into()),
                        ("Count", Tag::Byte(1)),
                        ("Damage", Tag::Short(0)),
                    ]
                    .into_iter()
                    .collect::<MapTag>(),
                );
            }
        }
        (111, _) => rotation(data),
        (113, _) => {
            for (key, size) in [("HandDropChances", 2), ("ArmorDropChances", 4)] {
                if !data.list(key).is_some_and(|list| {
                    list.len() == size
                        && list.iter().all(|tag| matches!(tag, Tag::Float(_)))
                        && list.iter().any(|tag| tag.as_f64() != Some(0.0))
                }) {
                    data.remove(key);
                }
            }
        }
        (135, _) => {
            while data.map("Riding").is_some() {
                if let Some(Tag::Compound(mut riding)) = data.remove("Riding") {
                    riding.set("Passengers", vec![Tag::Compound(std::mem::take(data))]);
                    *data = riding;
                }
            }
        }
        (147, _) => {
            if data.boolean("Silent") && !data.boolean("Marker") {
                data.remove("Silent");
            }
        }
        (165, _) => {
            if data.str("id") == "minecraft:written_book"
                && let Some(tag) = data.map_mut("tag")
            {
                text::rewrite_list(tag, "pages", text::lenient);
            }
        }
        (502, Entity) => {
            if data.boolean("IsVillager") {
                data.remove("IsVillager");
                if !data.contains_key("ZombieType") {
                    let profession = data
                        .integer("VillagerProfession")
                        .filter(|p| (0..6).contains(p));
                    data.set("ZombieType", profession.unwrap_or_else(random_profession));
                }
            }
        }
        (505, _) => data.set("useVbo", "true"),
        (700, _) => {
            if data.boolean("Elder") {
                data.set("id", "ElderGuardian");
            }
            data.remove("Elder");
        }
        (701, _) => {
            match data.int("SkeletonType") {
                1 => data.set("id", "WitherSkeleton"),
                2 => data.set("id", "Stray"),
                _ => {}
            }
            data.remove("SkeletonType");
        }
        (702, _) => {
            let kind = data.int("ZombieType");
            data.remove("ZombieType");
            match kind {
                1..=5 => {
                    data.set("id", "ZombieVillager");
                    data.set("Profession", kind - 1);
                }
                6 => data.set("id", "Husk"),
                _ => {}
            }
        }
        (703, _) => split(
            data,
            "Type",
            &["Horse", "Donkey", "Mule", "ZombieHorse", "SkeletonHorse"],
        ),
        (804, _) => legacy_banner(data),
        (806, _) => {
            let tag = data.map_or_create("tag");
            if tag.get("Potion").and_then(Tag::as_str).is_none() {
                tag.set("Potion", "minecraft:water");
            }
        }
        (808, _) => {
            if data.number("Color").is_none() {
                data.set("Color", 10i8);
            }
        }
        (813, ItemStack) => {
            if let Some(block) = data
                .map_mut("tag")
                .and_then(|tag| tag.map_mut("BlockEntityTag"))
            {
                let color = block.int("Color").rem_euclid(16) as usize;
                block.remove("Color");
                data.set("id", format!("minecraft:{}_shulker_box", COLORS[color]));
            }
        }
        (813, TileEntity) => {
            data.remove("Color");
        }
        (816, _) => {
            if let Some(lang) = data.string("lang") {
                data.set("lang", lang.to_lowercase());
            }
        }
        (1125, Chunk) => add_beds(data),
        (1125, ItemStack) => {
            if data.int("Damage") as i16 == 0 {
                data.set("Damage", 14i16);
            }
        }
        (1344 | 1446, Options) => {
            for (_, value) in data.iter_mut().filter(|(key, _)| key.starts_with("key_")) {
                if let Some(old) = value.as_str() {
                    let new = if version == 1344 {
                        key_name(old)
                    } else {
                        keyboard_name(old)
                    };
                    if let Some(new) = new {
                        *value = new.into();
                    }
                }
            }
        }
        _ => {}
    }
}

fn take_damage(data: &mut MapTag) -> i16 {
    let damage = data.int("Damage") as i16;
    if damage != 0 {
        data.set("Damage", 0i16);
    }
    damage
}

fn equipment(data: &mut MapTag) {
    if let Some(Tag::List(equipment)) = data.remove("Equipment")
        && equipment.iter().all(|tag| tag.as_map().is_some())
    {
        if let Some(first) = equipment.first()
            && data.list("HandItems").is_none()
        {
            data.set("HandItems", vec![first.clone(), MapTag::new().into()]);
        }
        if equipment.len() > 1 && data.list("ArmorItems").is_none() {
            data.set(
                "ArmorItems",
                equipment.into_iter().skip(1).take(4).collect::<Vec<_>>(),
            );
        }
    }
    if let Some(Tag::List(chances)) = data.remove("DropChances")
        && chances.iter().all(|tag| matches!(tag, Tag::Float(_)))
    {
        let zero = Tag::Float(0);
        if data.list("HandDropChances").is_none() {
            data.set(
                "HandDropChances",
                vec![
                    chances.first().cloned().unwrap_or(zero.clone()),
                    zero.clone(),
                ],
            );
        }
        if data.list("ArmorDropChances").is_none() {
            data.set(
                "ArmorDropChances",
                (1..5)
                    .map(|i| chances.get(i).cloned().unwrap_or(zero.clone()))
                    .collect::<Vec<_>>(),
            );
        }
    }
}

fn spawner(data: &mut MapTag) {
    if let Some(id) = data.string("EntityId") {
        data.remove("EntityId");
        data.map_or_create("SpawnData")
            .set("id", if id.is_empty() { "Pig" } else { &id });
    }
    for spawn in data.maps_mut("SpawnPotentials") {
        if let Some(id) = spawn.string("Type") {
            spawn.remove("Type");
            let mut properties = match spawn.get("Properties") {
                Some(Tag::Compound(_)) => match spawn.remove("Properties") {
                    Some(Tag::Compound(map)) => map,
                    _ => MapTag::new(),
                },
                _ => MapTag::new(),
            };
            properties.set("id", id);
            spawn.set("Entity", properties);
        }
    }
}

fn split(data: &mut MapTag, key: &str, ids: &[&str]) {
    let kind = data.int(key) as usize;
    data.remove(key);
    if let Some(id) = ids.get(kind).or_else(|| ids.first()) {
        data.set("id", *id);
    }
}

fn uuid_bits(input: &str) -> Option<(i64, i64)> {
    if input.len() > 36 {
        return None;
    }
    let mut fields = input.split('-');
    let mut parse = || u64::from_str_radix(fields.next()?, 16).ok();
    let most = ((parse()? & 0xffff_ffff) << 32) | ((parse()? & 0xffff) << 16) | (parse()? & 0xffff);
    let least = ((parse()? & 0xffff) << 48) | (parse()? & 0xffff_ffff_ffff);
    fields
        .next()
        .is_none()
        .then_some((most as i64, least as i64))
}

fn rotation(data: &mut MapTag) {
    if data.number("Facing").is_some() {
        return;
    }
    let facing = if let Some(direction) = data.integer("Direction") {
        data.remove("Direction");
        let index = direction.rem_euclid(4) as usize;
        let (x, z) = [(0, 1), (-1, 0), (0, -1), (1, 0)][index];
        data.set("TileX", data.int("TileX").wrapping_add(x));
        data.set("TileY", data.int("TileY"));
        data.set("TileZ", data.int("TileZ").wrapping_add(z));
        if data.str("id") == "ItemFrame"
            && let Some(rotation) = data.integer("ItemRotation")
        {
            data.set("ItemRotation", (rotation as i8).wrapping_mul(2));
        }
        index as i8
    } else {
        let dir = data.int("Dir") as i8 % 4;
        data.remove("Dir");
        dir
    };
    data.set("Facing", facing);
}

fn random_profession() -> i32 {
    use std::hash::{BuildHasher, RandomState};
    let state = RandomState::new();
    for counter in 0u64.. {
        let hash = state.hash_one(counter);
        if hash < u64::MAX - u64::MAX % 6 {
            return (hash % 6) as i32;
        }
    }
    0
}

fn legacy_banner(data: &mut MapTag) {
    let Some(tag) = data.map("tag") else {
        return;
    };
    let Some(base) = tag
        .map("BlockEntityTag")
        .and_then(|block| block.integer("Base"))
    else {
        return;
    };
    let keep = tag
        .map("display")
        .and_then(|display| display.list("Lore"))
        .is_some_and(|lore| {
            lore.len() == 1 && lore.first().and_then(Tag::as_str) == Some("(+NBT)")
        });
    data.set("Damage", (base & 15) as i16);
    if keep {
        return;
    }
    if let Some(tag) = data.map_mut("tag") {
        if let Some(block) = tag.map_mut("BlockEntityTag") {
            block.remove("Base");
            if block.is_empty() {
                tag.remove("BlockEntityTag");
            }
        }
        if tag.is_empty() {
            data.remove("tag");
        }
    }
}

fn add_beds(data: &mut MapTag) {
    let Some(level) = data.map_mut("Level") else {
        return;
    };
    let Some(sections) = level.list("Sections") else {
        return;
    };
    let x = level.int("xPos") << 4;
    let z = level.int("zPos") << 4;
    let mut beds = Vec::new();
    for section in sections.iter().filter_map(Tag::as_map) {
        let y = i32::from(section.int("Y") as i8) << 4;
        if let Some(Tag::ByteArray(blocks)) = section.get("Blocks") {
            for (index, _) in blocks.iter().enumerate().filter(|&(_, &id)| id == 26) {
                beds.push(Tag::Compound(
                    [
                        ("id", "minecraft:bed".into()),
                        ("x", x.wrapping_add((index & 15) as i32).into()),
                        ("y", (y + ((index >> 8) & 15) as i32).into()),
                        ("z", z.wrapping_add(((index >> 4) & 15) as i32).into()),
                        ("color", 14i16.into()),
                    ]
                    .into_iter()
                    .collect(),
                ));
            }
        }
    }
    if let Some(tiles) = level.list_mut("TileEntities") {
        if tiles.iter().all(|tag| tag.as_map().is_some()) {
            tiles.extend(beds);
            return;
        }
    }
    level.set("TileEntities", beds);
}

fn key_name(old: &str) -> Option<String> {
    let code = old.parse::<i32>().ok()?;
    Some(match code {
        -100 => "key.mouse.left".into(),
        -99 => "key.mouse.right".into(),
        -98 => "key.mouse.middle".into(),
        ..=-1 => format!("key.mouse.{}", code + 101),
        _ => lookup(table!("keys_1344"), &code.to_string())
            .unwrap_or("key.unknown")
            .into(),
    })
}

fn keyboard_name(old: &str) -> Option<String> {
    if old.starts_with("key.mouse") || old.starts_with("scancode.") {
        return None;
    }
    Some(format!("key.keyboard.{}", old.get(4..)?))
}
