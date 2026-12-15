use super::*;
use DataTypeId::*;

pub(super) fn register(r: &mut VersionRegistry) {
    register!(r, 3818 {
        0 Converter Hotbar => on_map!(d, {
            for list in d.values_mut().filter_map(NbtValue::as_list_mut) {
                for value in list {
                    if value.as_map().is_some_and(|i| i.str("id") == "minecraft:air" || i.int("Count", 0) <= 0) {
                        *value = MapTag::new().into();
                    }
                }
            }
        });
        0 Converter TileEntity["minecraft:beehive"] => on_map!(d, { bees(d); });
        0 Walker TileEntity["minecraft:beehive"] => on_map!(d, c, { c.list_path(Entity, d, "bees", &["entity_data"]); });
        1 Converter TileEntity["minecraft:banner"] => on_map!(d, {
            for pattern in d.maps_mut("Patterns") {
                rename_string(pattern, "Pattern", |s| lookup(BANNER_PATTERNS, s).map(str::to_owned));
                pattern.rename("Pattern", "pattern");
                let dye = color(pattern.int("Color", 0));
                pattern.remove("Color");
                pattern.set("color", dye);
            }
            d.rename("Patterns", "patterns");
        });
        2 Converter Entity["minecraft:arrow"] => on_map!(d, {
            let potion = take(d, &[("Potion", "Potion"), ("custom_potion_effects", "custom_potion_effects"), ("Color", "CustomPotionColor")]);
            if !potion.is_empty() {
                if let Some(item) = d.map_mut("item") { edit_map(item, "tag", |tag| tag.extend(potion)); }
            }
        });
        3 Walker DataComponents => on_map!(d, c, { walk_components(d, c, 3818); });
        4 Converter Particle => |v, _| { if let Some(s) = v.as_str() { *v = legacy_item::particle(s).into(); } };
        4 Walker Particle => on_map!(d, c, { c.field(ItemStack, d, "item"); c.field(BlockState, d, "block_state"); });
        5 Converter ItemStack => on_map!(d, { legacy_item::convert(d); });
        5 Walker ItemStack => on_map!(d, c, { c.field(ItemName, d, "id"); c.field(DataComponents, d, "components"); });
        6 Converter Entity["minecraft:area_effect_cloud"] => on_map!(d, {
            let potion = take(d, &[("Color", "custom_color"), ("effects", "custom_effects"), ("Potion", "potion")]);
            if !potion.is_empty() { d.set("potion_contents", potion); }
        });
    });
    register!(r, 3820 {
        0 Converter TileEntity["minecraft:skull"] => on_map!(d, {
            let owner = d.remove("SkullOwner"); let extra = d.remove("ExtraType");
            if let Some(v) = owner.or(extra) { d.set("profile", legacy_item::profile(v)); }
        });
        0 Converter ItemStack => on_map!(d, {
            if let Some(c) = d.map_mut("components") {
                if c.map("minecraft:lodestone_target").is_some() {
                    c.rename("minecraft:lodestone_target", "minecraft:lodestone_tracker");
                    if let Some(target) = c.map_mut("minecraft:lodestone_tracker") {
                        if target.contains_key("pos") && target.contains_key("dimension") {
                            let inner = take(target, &[("pos", "pos"), ("dimension", "dimension")]);
                            target.set("target", inner);
                        }
                    }
                }
            }
        });
        0 Walker TileEntity["minecraft:skull"] => on_map!(d, c, { c.field(TextComponent, d, "custom_name"); });
    });
    register!(r, 3825 {
        0 Converter ItemStack => on_map!(d, {
            let expected = match d.str("id") {
                "minecraft:white_banner" => &["block.minecraft.ominous_banner"][..],
                "minecraft:filled_map" => MAP_NAMES,
                _ => &[],
            };
            if let Some(c) = d.map_mut("components") {
                if text::translation(c.str("minecraft:custom_name")).is_some_and(|s| expected.contains(&s.as_str())) {
                    c.rename("minecraft:custom_name", "minecraft:item_name");
                }
            }
        });
        0 Converter TileEntity["minecraft:banner"] => on_map!(d, {
            if text::translation(d.str("CustomName")).as_deref() == Some("block.minecraft.ominous_banner") {
                if let Some(name) = d.remove("CustomName") {
                    edit_map(d, "components", |c| {
                        c.set("minecraft:item_name", name);
                        c.set("minecraft:hide_additional_tooltip", MapTag::new());
                    });
                }
            }
        });
        0 Walker TileEntity["minecraft:trial_spawner"] => on_map!(d, c, {
            for key in ["normal_config", "ominous_config"] {
                if let Some(config) = d.map_mut(key) {
                    c.list_path(Entity, config, "spawn_potentials", &["data", "entity"]);
                }
            }
            c.path(Entity, d, &["spawn_data", "entity"]);
        });
        0 Converter TileEntity["minecraft:trial_spawner"] => on_map!(d, {
            let config: MapTag = ["spawn_range", "total_mobs", "simultaneous_mobs", "total_mobs_added_per_player",
                "simultaneous_mobs_added_per_player", "ticks_between_spawn", "spawn_potentials",
                "loot_tables_to_eject", "items_to_drop_when_ominous"].into_iter()
                .filter_map(|key| Some((key.to_owned(), d.remove(key)?))).collect();
            if !config.is_empty() { d.set("normal_config", config); }
        });
        0 Walker Entity["minecraft:ominous_item_spawner"] => on_map!(d, c, { c.field(ItemStack, d, "item"); });
    });
    register!(r, 3828 { 0 Converter VillagerTrade => on_map!(d, { remove_empty_item(d, "buyB"); }); });
    register!(r, 3833 { 0 Converter TileEntity["minecraft:brushable_block"] => on_map!(d, { remove_empty_item(d, "item"); }); });
}

const MAP_NAMES: &[&str] = &[
    "filled_map.buried_treasure",
    "filled_map.explorer_jungle",
    "filled_map.explorer_swamp",
    "filled_map.mansion",
    "filled_map.monument",
    "filled_map.trial_chambers",
    "filled_map.village_desert",
    "filled_map.village_plains",
    "filled_map.village_savanna",
    "filled_map.village_snowy",
    "filled_map.village_taiga",
];

pub(super) fn edit_map(d: &mut MapTag, key: &str, edit: impl FnOnce(&mut MapTag)) {
    match d.entry(key.to_owned()).or_default() {
        NbtValue::Compound(map) => edit(map),
        tag => {
            let mut map = MapTag::new();
            edit(&mut map);
            *tag = map.into();
        }
    }
}

pub(super) fn take(d: &mut MapTag, pairs: &[(&str, &str)]) -> MapTag {
    pairs
        .iter()
        .filter_map(|(old, new)| Some(((*new).to_owned(), d.remove(*old)?)))
        .collect()
}

pub(super) fn bees(d: &mut MapTag) {
    d.rename("Bees", "bees");
    for bee in d.maps_mut("bees") {
        bee.rename_all(&[
            ("EntityData", "entity_data"),
            ("TicksInHive", "ticks_in_hive"),
            ("MinOccupationTicks", "min_ticks_in_hive"),
        ]);
    }
}

pub(super) fn color(n: i32) -> &'static str {
    const COLORS: [&str; 16] = [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ];
    COLORS.get(n as usize).copied().unwrap_or("white")
}

fn remove_empty_item(d: &mut MapTag, key: &str) {
    if d.map(key).is_some_and(|m| {
        namespaced(
            m.get("id")
                .and_then(NbtValue::as_str)
                .unwrap_or("minecraft:air"),
        ) == "minecraft:air"
            || m.int("count", 0) <= 0
    }) {
        d.remove(key);
    }
}

pub(super) fn walk_components(d: &mut MapTag, c: Context<'_>, schema: i32) {
    c.list_path(Entity, d, "minecraft:bees", &["entity_data"]);
    c.field(TileEntity, d, "minecraft:block_entity_data");
    c.list(ItemStack, d, "minecraft:bundle_contents");
    for key in ["minecraft:can_break", "minecraft:can_place_on"] {
        if schema < 4307 {
            if let Some(rule) = d.map_mut(key) {
                for p in rule.maps_mut("predicates") {
                    block_predicate(p, c);
                }
                block_predicate(rule, c);
            }
        } else {
            if let Some(rule) = d.map_mut(key) {
                block_predicate(rule, c);
            }
            for rule in d.maps_mut(key) {
                block_predicate(rule, c);
            }
        }
    }
    c.list(ItemStack, d, "minecraft:charged_projectiles");
    c.list_path(ItemStack, d, "minecraft:container", &["item"]);
    c.field(Entity, d, "minecraft:entity_data");
    if schema < 4996 {
        c.list(ItemName, d, "minecraft:pot_decorations");
    } else {
        if let Some(pot) = d.map_mut("minecraft:pot_decorations") {
            c.fields(ItemStack, pot, &["back", "left", "right", "front"]);
        }
        c.field(ItemStack, d, "minecraft:sulfur_cube_content");
    }
    if schema == 3818 {
        c.path(ItemStack, d, &["minecraft:food", "using_converts_to"]);
    } else {
        c.field(ItemStack, d, "minecraft:use_remainder");
        if let Some(e) = d.map_mut("minecraft:equippable") {
            c.list(EntityName, e, "allowed_entities");
            c.field(EntityName, e, "allowed_entities");
        }
    }
    c.fields(
        TextComponent,
        d,
        &["minecraft:custom_name", "minecraft:item_name"],
    );
    c.list(TextComponent, d, "minecraft:lore");
    if let Some(pages) = d
        .map_mut("minecraft:written_book_content")
        .and_then(|b| b.list_mut("pages"))
    {
        for page in pages {
            let nbt = schema >= 4307 || (schema == 4059 && c.from >= Version::new(4290, 0));
            if let Some(filtered) = page
                .as_map_mut()
                .filter(|m| schema == 3818 || m.contains_key("raw") || m.contains_key("filtered"))
            {
                c.fields(TextComponent, filtered, &["raw", "filtered"]);
            } else if page.as_str().is_some()
                || nbt && matches!(page, NbtValue::Compound(_) | NbtValue::List(_))
            {
                c.convert(TextComponent, page);
            }
        }
    }
}

pub(super) fn block_predicate(d: &mut MapTag, c: Context<'_>) {
    c.field(BlockName, d, "blocks");
    c.list(BlockName, d, "blocks");
}

const BANNER_PATTERNS: &[(&str, &str)] = &[
    ("b", "minecraft:base"),
    ("bl", "minecraft:square_bottom_left"),
    ("br", "minecraft:square_bottom_right"),
    ("tl", "minecraft:square_top_left"),
    ("tr", "minecraft:square_top_right"),
    ("bs", "minecraft:stripe_bottom"),
    ("ts", "minecraft:stripe_top"),
    ("ls", "minecraft:stripe_left"),
    ("rs", "minecraft:stripe_right"),
    ("cs", "minecraft:stripe_center"),
    ("ms", "minecraft:stripe_middle"),
    ("drs", "minecraft:stripe_downright"),
    ("dls", "minecraft:stripe_downleft"),
    ("ss", "minecraft:small_stripes"),
    ("cr", "minecraft:cross"),
    ("sc", "minecraft:straight_cross"),
    ("bt", "minecraft:triangle_bottom"),
    ("tt", "minecraft:triangle_top"),
    ("bts", "minecraft:triangles_bottom"),
    ("tts", "minecraft:triangles_top"),
    ("ld", "minecraft:diagonal_left"),
    ("rd", "minecraft:diagonal_up_right"),
    ("lud", "minecraft:diagonal_up_left"),
    ("rud", "minecraft:diagonal_right"),
    ("mc", "minecraft:circle"),
    ("mr", "minecraft:rhombus"),
    ("vh", "minecraft:half_vertical"),
    ("hh", "minecraft:half_horizontal"),
    ("vhr", "minecraft:half_vertical_right"),
    ("hhb", "minecraft:half_horizontal_bottom"),
    ("bo", "minecraft:border"),
    ("cbo", "minecraft:curly_border"),
    ("gra", "minecraft:gradient"),
    ("gru", "minecraft:gradient_up"),
    ("bri", "minecraft:bricks"),
    ("glb", "minecraft:globe"),
    ("cre", "minecraft:creeper"),
    ("sku", "minecraft:skull"),
    ("flo", "minecraft:flower"),
    ("moj", "minecraft:mojang"),
    ("pig", "minecraft:piglin"),
];
