use super::*;
use ChoiceRegistry::{BlockEntity, Entity};
use TypeTemplate::*;
use std::collections::BTreeMap;
mod canvas;

fn at(major: u16, minor: u8) -> Schema {
    Schema::exact(SchemaVersion::new(major, minor)).unwrap()
}

fn ty(schema: Schema, name: &str) -> &TypeTemplate {
    &schema.type_registration(name).unwrap().template
}

#[test]
fn namespace_matches_canvas_identifiers() {
    for (input, normalized) in [
        ("", "minecraft:"),
        (":", "minecraft:"),
        (":stone", "minecraft:stone"),
        ("stone", "minecraft:stone"),
        ("minecraft:", "minecraft:"),
        ("other:", "other:"),
        ("mod.id:path/_a-9", "mod.id:path/_a-9"),
        ("Upper", "Upper"),
        ("M:lower", "M:lower"),
        ("a:b:c", "a:b:c"),
        ("a/b:c", "a/b:c"),
        ("a:b c", "a:b c"),
        ("é", "é"),
        ("a:☃", "a:☃"),
        ("..:x", "..:x"),
        (".:x", ".:x"),
        ("..", "minecraft:.."),
        ("a:..", "a:.."),
        ("/x//y", "minecraft:/x//y"),
        ("1", "minecraft:1"),
        ("a\tp", "a\tp"),
    ] {
        assert_eq!(ensure_namespaced(input), normalized, "{input:?}");
        assert_eq!(NAMESPACED_STRING_CODEC.read(input), normalized);
        assert_eq!(NAMESPACED_STRING_CODEC.write(input), input);
    }
}

#[test]
fn choice_lookup_uses_the_declaring_schema_policy() {
    let root = at(99, 0);
    assert!(root.entity("Item").is_some());
    assert!(root.entity("item").is_none());
    assert!(root.block_entity("Furnace").is_some());
    assert!(root.block_entity("furnace").is_none());

    let block_rename = at(704, 0);
    assert_eq!(
        block_rename.block_entity("furnace"),
        root.block_entity("Furnace")
    );
    assert_eq!(
        block_rename.block_entity(":command_block"),
        root.block_entity("Control")
    );
    assert!(block_rename.block_entity("Furnace").is_none());
    assert!(block_rename.entity("Item").is_some());

    let entity_rename = at(705, 0);
    assert_eq!(entity_rename.entity("item"), root.entity("Item"));
    assert!(entity_rename.entity("Item").is_none());
    assert!(entity_rename.entity("minecraft:parrot").is_some());

    let raw = at(1022, 0);
    assert!(raw.entity("item").is_none());
    assert!(raw.block_entity("furnace").is_none());
    assert!(raw.entity("minecraft:item").is_some());
    assert!(raw.block_entity("minecraft:furnace").is_some());
    assert!(at(1125, 0).block_entity("furnace").is_some());

    let dummy = at(1466, 0);
    assert_eq!(dummy.block_entity("DUMMY"), Some(&Remainder));
    assert!(dummy.block_entity("dummy").is_none());
    assert!(dummy.choice(Entity, "nonexistent:choice").is_none());
}

#[test]
fn root_and_flattening_layouts() {
    let root = at(99, 0);
    assert!(ty(root, "level").field("CustomBossEvents").is_some());
    assert_eq!(ty(root, "lightweight_level"), &Remainder);
    let Fields {
        optional: false, ..
    } = ty(root, "chunk")
    else {
        panic!("the chunk's Level field is required");
    };
    let level = ty(root, "chunk").field("Level").unwrap();
    assert_eq!(
        level.field("Entities"),
        Some(&List(Box::new(Ref("entity_tree"))))
    );
    assert_eq!(
        level.field("TileEntities"),
        Some(&List(Box::new(Or(
            Box::new(Ref("block_entity")),
            Box::new(Remainder)
        ))))
    );
    assert!(level.field("Sections").is_none());
    assert_eq!(
        ty(root, "entity_tree").field("Riding"),
        Some(&Ref("entity_tree"))
    );
    assert!(at(99, 0).type_registration("advancements").is_none());
    assert!(at(99, 0).type_registration("item_stack").unwrap().recursive);

    let Hook {
        template,
        before_read,
        after_write,
    } = ty(root, "item_stack")
    else {
        panic!("the root item stack has a read hook");
    };
    assert_eq!(*before_read, SchemaHook::AddItemNamesV99);
    assert_eq!(*after_write, SchemaHook::Identity);
    assert_eq!(
        template.field("id"),
        Some(&Or(Box::new(Int), Box::new(Ref("item_name"))))
    );
    let item_tag = template.field("tag").unwrap();
    assert_eq!(item_tag.field("EntityTag"), Some(&Ref("entity_tree")));
    assert_eq!(item_tag.field("BlockEntityTag"), Some(&Ref("block_entity")));
    assert_eq!(
        at(135, 0)
            .type_registration("entity_tree")
            .unwrap()
            .template
            .field("Passengers"),
        Some(&List(Box::new(Ref("entity_tree")))),
    );

    let flat = at(1460, 0);
    assert_eq!(ty(flat, "block_name"), &NamespacedString);
    assert_eq!(
        flat.entity("arrow").unwrap().field("inBlockState"),
        Some(&Ref("block_state"))
    );
    assert!(flat.entity("arrow").unwrap().field("inTile").is_none());
    assert!(flat.block_entity("flower_pot").is_none());
    let level = ty(flat, "chunk").field("Level").unwrap();
    assert!(level.field("Sections").is_some());
    assert!(level.field("Structures").is_none());
    assert!(
        ty(at(1466, 0), "chunk")
            .field("Level")
            .unwrap()
            .field("Structures")
            .is_some()
    );
    assert_eq!(flat.choices(Entity), at(1458, 0).choices(Entity));
    assert_eq!(flat.choices(BlockEntity), at(1458, 0).choices(BlockEntity));
    assert_eq!(flat.types(), at(1458, 0).types());
}

#[test]
fn inherited_renames_and_village_and_pillage_through_bees() {
    assert!(at(1483, 0).entity("puffer_fish").is_none());
    assert_eq!(
        at(1483, 0).entity("pufferfish"),
        at(1470, 0).entity("puffer_fish")
    );
    assert_eq!(at(1486, 0).entity("cod"), at(1470, 0).entity("cod_mob"));
    assert_eq!(
        at(1486, 0).entity("salmon"),
        at(1470, 0).entity("salmon_mob")
    );
    let old_cart = at(1488, 0).entity("commandblock_minecart").unwrap();
    assert_eq!(at(1510, 0).entity("command_block_minecart"), Some(old_cart));
    assert!(at(1510, 0).entity("commandblock_minecart").is_none());
    assert_eq!(at(1801, 0).entity("illager_beast"), Some(&Remainder));
    assert!(at(1928, 0).entity("illager_beast").is_none());

    let bee = at(2100, 0);
    for id in ["bee", "bee_stinger", "fox", "cat", "ravager"] {
        assert_eq!(bee.entity(id), Some(&Remainder), "{id}");
    }
    assert_eq!(bee.entity("command_block_minecart"), Some(old_cart));
    assert_eq!(
        bee.block_entity("lectern").unwrap().field("Book"),
        Some(&Ref("item_stack"))
    );
    assert_eq!(
        bee.block_entity("jigsaw").unwrap().field("final_state"),
        Some(&Ref("flat_block_state"))
    );
    let List(bees) = bee.block_entity("beehive").unwrap().field("Bees").unwrap() else {
        panic!("beehive data contains a list of bees");
    };
    assert_eq!(bees.field("EntityData"), Some(&Ref("entity_tree")));
    assert!(at(1963, 0).block_entity("beehive").is_none());
}

#[derive(Debug, PartialEq, Eq)]
enum Value {
    Map(BTreeMap<std::string::String, Self>),
    Text(std::string::String),
    Number(i32),
}

impl SchemaValue for Value {
    fn field(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Map(fields) => fields.get(name),
            _ => None,
        }
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut Self> {
        match self {
            Self::Map(fields) => fields.get_mut(name),
            _ => None,
        }
    }

    fn as_string(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    fn from_string(value: &str) -> Self {
        Self::Text(value.to_owned())
    }

    fn from_fields<const N: usize>(fields: [(&str, Self); N]) -> Self {
        Self::Map(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn set_field(&mut self, name: &str, value: Self) {
        if let Self::Map(fields) = self {
            fields.insert(name.to_owned(), value);
        }
    }

    fn remove_field(&mut self, name: &str) {
        if let Self::Map(fields) = self {
            fields.remove(name);
        }
    }
}

fn item(id: Value, tag: Value) -> Value {
    Value::from_fields([("id", id), ("tag", tag)])
}

fn block_item(id: Value) -> Value {
    item(
        id,
        Value::from_fields([(
            "BlockEntityTag",
            Value::from_fields([("id", Value::from_string("old"))]),
        )]),
    )
}

fn nested_tag_id<'a>(value: &'a Value, tag: &str) -> Option<&'a Value> {
    value.field("tag")?.field(tag)?.field("id")
}

#[test]
fn item_hooks_use_the_versioned_name_maps_and_preserve_existing_entity_id() {
    use SchemaHook::*;
    for (hook, id, expected) in [
        (AddItemNamesV99, ":lit_furnace", "Furnace"),
        (AddItemNamesV704, "lit_furnace", "minecraft:furnace"),
        (
            AddItemNamesV705,
            "light_gray_shulker_box",
            "minecraft:shulker_box",
        ),
        (AddItemNamesV99, "enhanting_table", "EnchantTable"),
        (AddItemNamesV704, "spawner", "minecraft:mob_spawner"),
    ] {
        let mut value = block_item(Value::from_string(id));
        assert_eq!(hook.apply(&mut value), None);
        assert_eq!(
            nested_tag_id(&value, "BlockEntityTag").and_then(Value::as_string),
            Some(expected)
        );
    }

    let mut value = block_item(Value::from_string("enchanting_table"));
    assert_eq!(
        AddItemNamesV99.apply(&mut value),
        Some(HookWarning::UnresolvedBlockEntity {
            item_id: "minecraft:enchanting_table".into()
        }),
    );
    assert_eq!(
        nested_tag_id(&value, "BlockEntityTag").and_then(Value::as_string),
        Some("old")
    );
    let mut numeric_id = block_item(Value::Number(61));
    assert_eq!(AddItemNamesV99.apply(&mut numeric_id), None);
    assert_eq!(
        nested_tag_id(&numeric_id, "BlockEntityTag").and_then(Value::as_string),
        Some("old")
    );
    assert_eq!(AddItemNamesV99.apply(&mut Value::Number(0)), None);

    for (hook, id, expected) in [
        (AddItemNamesV99, "armor_stand", "ArmorStand"),
        (AddItemNamesV704, "painting", "Painting"),
        (AddItemNamesV705, "boat", "minecraft:oak_boat"),
        (AddItemNamesV705, "bee_spawn_egg", "minecraft:bee"),
    ] {
        let mut value = item(
            Value::from_string(id),
            Value::from_fields([("EntityTag", Value::from_fields([]))]),
        );
        assert_eq!(hook.apply(&mut value), None);
        assert_eq!(
            nested_tag_id(&value, "EntityTag").and_then(Value::as_string),
            Some(expected)
        );
    }
    let mut entity_tag = item(
        Value::from_string("boat"),
        Value::from_fields([("EntityTag", Value::from_fields([("id", Value::Number(7))]))]),
    );
    AddItemNamesV705.apply(&mut entity_tag);
    assert_eq!(
        nested_tag_id(&entity_tag, "EntityTag"),
        Some(&Value::Number(7))
    );
}

#[test]
fn objective_hooks_unpack_and_repack_canvas_criteria() {
    use SchemaHook::*;
    for (original, ty, id, repacked) in [
        (
            "minecraft.mined:minecraft.stone",
            "minecraft:mined",
            "minecraft:stone",
            "minecraft.mined:minecraft.stone",
        ),
        (
            "mined:stone",
            "minecraft:mined",
            "minecraft:stone",
            "minecraft.mined:minecraft.stone",
        ),
        (
            "mod.used:abc.foo.bar",
            "mod:used",
            "abc:foo.bar",
            "mod.used:abc.foo.bar",
        ),
        ("dummy", "_special", "dummy", "dummy"),
        ("Mined:stone", "_special", "Mined:stone", "Mined:stone"),
        (
            "minecraft.mined:bad:value",
            "_special",
            "minecraft.mined:bad:value",
            "minecraft.mined:bad:value",
        ),
        (":", "minecraft:", "minecraft:", "minecraft.:minecraft."),
    ] {
        let mut value = Value::from_fields([("CriteriaName", Value::from_string(original))]);
        assert_eq!(UnpackObjectiveId.apply(&mut value), None);
        let criteria = value.field("CriteriaType").unwrap();
        assert_eq!(criteria.field("type").and_then(Value::as_string), Some(ty));
        assert_eq!(criteria.field("id").and_then(Value::as_string), Some(id));
        assert_eq!(
            value.field("CriteriaName").and_then(Value::as_string),
            Some(original)
        );
        assert_eq!(RepackObjectiveId.apply(&mut value), None);
        assert_eq!(
            value.field("CriteriaName").and_then(Value::as_string),
            Some(repacked)
        );
        assert!(value.field("CriteriaType").is_none());
    }

    let mut invalid = Value::from_fields([("CriteriaType", Value::Number(0))]);
    assert_eq!(RepackObjectiveId.apply(&mut invalid), None);
    assert_eq!(invalid.field("CriteriaType"), Some(&Value::Number(0)));
    assert_eq!(pack_namespaced_with_dot("..:foo"), "..:foo");
    assert_eq!(pack_namespaced_with_dot(":foo"), "minecraft.foo");
}
