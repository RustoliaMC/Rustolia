use super::snbt;
use super::*;

type D = Dynamic;

fn nbt(source: &str) -> D {
    snbt::parse(source).unwrap_or_else(|| panic!("invalid SNBT fixture: {source}"))
}

fn run(name: &str, node: Node, mut input: D) -> D {
    find_fix(name)
        .unwrap()
        .apply_to(node, &mut input, &FixOptions::default())
        .unwrap();
    input
}

fn fixture(name: &str, node: Node, input: &str, output: &str) {
    assert_eq!(run(name, node, nbt(input)), nbt(output), "{name}");
}

#[test]
fn registry_matches_the_94_canvas_sources() {
    let expected = [
        "OminousBannerBlockEntityRenameFix.java",
        "OminousBannerRarityFix.java",
        "OminousBannerRenameFix.java",
        "OptionsAccessibilityOnboardFix.java",
        "OptionsAddTextBackgroundFix.java",
        "OptionsAmbientOcclusionFix.java",
        "OptionsFancyGraphicsToGraphicsModeFix.java",
        "OptionsForceDefaultGraphicsApiFix.java",
        "OptionsForceVBOFix.java",
        "OptionsGraphicsModeSplitFix.java",
        "OptionsKeyLwjgl3Fix.java",
        "OptionsKeyTranslationFix.java",
        "OptionsLowerCaseLanguageFix.java",
        "OptionsMenuBlurrinessFix.java",
        "OptionsMusicToastFix.java",
        "OptionsProgrammerArtFix.java",
        "OptionsRenameFieldFix.java",
        "OptionsSetGraphicsPresetToCustomFix.java",
        "OverreachingTickFix.java",
        "ParticleUnflatteningFix.java",
        "PlayerEquipmentFix.java",
        "PlayerHeadBlockProfileFix.java",
        "PlayerRespawnDataFix.java",
        "PlayerUUIDFix.java",
        "PoiTypeRemoveFix.java",
        "PoiTypeRenameFix.java",
        "PotDecorationsBlockEntityUnflatteningFix.java",
        "PotDecorationsComponentUnflatteningFix.java",
        "PrimedTntBlockStateFixer.java",
        "ProjectileStoredWeaponFix.java",
        "RaidRenamesDataFix.java",
        "RandomSequenceSettingsFix.java",
        "RecipesFix.java",
        "RecipesRenameningFix.java",
        "RedstoneWireConnectionsFix.java",
        "References.java",
        "RemapChunkStatusFix.java",
        "RemoveBlockEntityTagFix.java",
        "RemoveBlockTransformerComponentFix.java",
        "RemoveEmptyItemInBrushableBlockFix.java",
        "RemoveGolemGossipFix.java",
        "RenameEnchantmentsFix.java",
        "RenameNameplateToNameTagFix.java",
        "RenamedCoralFansFix.java",
        "RenamedCoralFix.java",
        "ReorganizePoi.java",
        "SaddleEquipmentSlotFix.java",
        "SavedDataFeaturePoolElementFix.java",
        "SavedDataUUIDFix.java",
        "ScoreboardDisplayNameFix.java",
        "ScoreboardDisplaySlotFix.java",
        "SignTextStrictJsonFix.java",
        "SignsOpFlagFix.java",
        "SimpleEntityRenameFix.java",
        "SimplestEntityRenameFix.java",
        "SpawnerDataFix.java",
        "StatsCounterFix.java",
        "StatsRenameFix.java",
        "StonecutterRecipeRenameFix.java",
        "StriderGravityFix.java",
        "StructureReferenceCountFix.java",
        "StructureSettingsFlattenFix.java",
        "StructuresBecomeConfiguredFix.java",
        "SwingAnimationComponentSplitFix.java",
        "TextComponentHoverAndClickEventFix.java",
        "TextComponentStringifiedFlagsFix.java",
        "ThrownPotionSplitFix.java",
        "TippedArrowPotionToItemFix.java",
        "TooltipDisplayComponentFix.java",
        "TrappedChestBlockEntityFix.java",
        "TrialSpawnerConfigFix.java",
        "TrialSpawnerConfigInRegistryFix.java",
        "TridentAnimationFix.java",
        "UnfilledBuriedTreasureMapFix.java",
        "UnflattenTextComponentFix.java",
        "VariantRenameFix.java",
        "VillagerDataFix.java",
        "VillagerFollowRangeFix.java",
        "VillagerRebuildLevelAndXpFix.java",
        "VillagerSetCanPickUpLootFix.java",
        "VillagerSetVillagerDataFinalized.java",
        "VillagerTradeFix.java",
        "WallPropertyFix.java",
        "WeaponSmithChestLootTableFix.java",
        "WorldBorderWarningTimeFix.java",
        "WorldGenSettingsDisallowOldCustomWorldsFix.java",
        "WorldGenSettingsFix.java",
        "WorldGenSettingsHeightAndBiomeFix.java",
        "WorldSpawnDataFix.java",
        "WriteAndReadFix.java",
        "WrittenBookPagesStrictJsonFix.java",
        "ZombieVillagerRebuildXpFix.java",
        "ZombieVillagerSetVillagerDataFinalized.java",
        "package-info.java",
    ];
    assert_eq!(FIXES.len(), 94);
    for (name, fix) in expected.into_iter().zip(FIXES) {
        assert!(std::ptr::eq(find_fix(name).unwrap(), fix));
        assert_eq!(format!("{}.java", fix.name()), name);
    }
    assert!(find_fix("not-a-fix").is_none());
    assert_eq!(
        find_fix("References").unwrap().kind(),
        SourceKind::References
    );
    assert_eq!(
        find_fix("package-info").unwrap().kind(),
        SourceKind::PackageMetadata
    );
}

#[test]
fn malformed_or_missing_fields_do_not_panic() {
    for fix in FIXES {
        for &node in fix
            .nodes()
            .iter()
            .chain(fix.nodes().is_empty().then_some(&Node::Chunk))
        {
            for input in [
                D::empty_map(),
                D::Int(13),
                D::List(vec![]),
                D::from(""),
                nbt(r#"{id: "minecraft:arrow", data: "bad", dimensions: {overworld: {}}}"#),
            ] {
                let result = fix.apply_to(node, &mut input.clone(), &FixOptions::default());
                assert!(
                    result.is_ok()
                        || matches!(
                            result,
                            Err(FixError::OldCustomWorld | FixError::MissingOption(_))
                        ),
                    "{} returned {result:?}",
                    fix.name()
                );
            }
        }
    }
    assert!(matches!(
        find_fix("PlayerUUIDFix").unwrap().apply_to(
            Node::Chunk,
            &mut D::empty_map(),
            &FixOptions::default()
        ),
        Err(FixError::WrongNode { .. })
    ));
}

#[test]
fn options_use_lwjgl_codes_and_all_historical_defaults() {
    fixture(
        "OptionsKeyLwjgl3Fix",
        Node::Options,
        r#"{key_jump:"57",key_button:"-100",key_middle:"-98",key_extra:"-96",key_enter:"156",key_invalid:"300",key_bad:"f",key_non_string:1,other:"57"}"#,
        r#"{key_jump:"key.space",key_button:"key.mouse.left",key_middle:"key.mouse.middle",key_extra:"key.mouse.5",key_enter:"key.keypad.enter",key_invalid:"key.unknown",key_bad:"f",key_non_string:1,other:"57"}"#,
    );
    fixture(
        "OptionsKeyTranslationFix",
        Node::Options,
        r#"{key_jump:"key.space",key_mouse:"key.mouse.left",key_scan:"scancode.42"}"#,
        r#"{key_jump:"key.keyboard.space",key_mouse:"key.mouse.left",key_scan:"scancode.42"}"#,
    );
    fixture(
        "OptionsGraphicsModeSplitFix",
        Node::Options,
        r#"{graphicsMode:"2"}"#,
        r#"{graphicsMode:"2",cutoutLeaves:"true",weatherRadius:"10",vignette:"true",improvedTransparency:"true"}"#,
    );
    fixture(
        "OptionsAddTextBackgroundFix",
        Node::Options,
        r#"{chatOpacity:"1.0"}"#,
        r#"{chatOpacity:"1.0",textBackgroundOpacity:"0.5"}"#,
    );
    fixture(
        "OptionsRenameFieldFix",
        Node::Options,
        r#"{"key_key.swapHands":"key.keyboard.f"}"#,
        r#"{"key_key.swapOffhand":"key.keyboard.f"}"#,
    );
}

#[test]
fn banner_rename_and_rarity_follow_the_matching_item_and_banner_choices() {
    fixture(
        "OminousBannerBlockEntityRenameFix",
        Node::BlockEntity,
        r#"{id:"minecraft:banner",CustomName:'{"translate":"block.minecraft.illager_banner"}'}"#,
        r#"{id:"minecraft:banner",CustomName:'{"translate":"block.minecraft.ominous_banner"}'}"#,
    );
    fixture(
        "OminousBannerRarityFix",
        Node::ItemStack,
        r#"{id:"minecraft:white_banner",components:{"minecraft:item_name":'{translate:"block.minecraft.ominous_banner",bold:true}',"minecraft:rarity":"common"}}"#,
        r#"{id:"minecraft:white_banner",components:{"minecraft:item_name":'{"translate":"block.minecraft.ominous_banner"}',"minecraft:rarity":"uncommon"}}"#,
    );
}

#[test]
fn particle_arguments_unflatten_to_typed_nbt() {
    assert_eq!(
        run(
            "ParticleUnflatteningFix",
            Node::Particle,
            D::from("dust_color_transition 1 .5 0 2 0 .25 1")
        ),
        nbt(
            r#"{type:"minecraft:dust_color_transition",from_color:[1f,0.5f,0f],scale:2f,to_color:[0f,0.25f,1f]}"#
        )
    );
    assert_eq!(
        run(
            "ParticleUnflatteningFix",
            Node::Particle,
            D::from("block oak_log[axis=y]")
        ),
        nbt(
            r#"{type:"minecraft:block",block_state:{Name:"minecraft:oak_log",Properties:{axis:y}}}"#
        )
    );
    assert_eq!(
        run(
            "ParticleUnflatteningFix",
            Node::Particle,
            D::from(r#"item minecraft:stick{CustomModelData:5}"#)
        ),
        nbt(
            r#"{type:"minecraft:item",item:{id:"minecraft:stick",Count:1,tag:{CustomModelData:5}}}"#
        )
    );
    assert_eq!(
        run(
            "ParticleUnflatteningFix",
            Node::Particle,
            D::from("vibration -1.1 2.9 3 7")
        ),
        nbt(
            r#"{type:"minecraft:vibration",destination:{type:"minecraft:block",pos:[I;-2,2,3]},arrival_in_ticks:7}"#
        )
    );
}

#[test]
fn player_equipment_head_profile_respawn_and_uuids_convert() {
    fixture(
        "PlayerEquipmentFix",
        Node::Player,
        r#"{Inventory:[{id:"minecraft:boots",Slot:100b},{id:"minecraft:shield",Slot:-106b},{id:"minecraft:stick",Slot:0b}]}"#,
        r#"{Inventory:[{id:"minecraft:stick",Slot:0b}],equipment:{feet:{id:"minecraft:boots"},offhand:{id:"minecraft:shield"}}}"#,
    );
    fixture(
        "PlayerHeadBlockProfileFix",
        Node::BlockEntity,
        r#"{id:"minecraft:skull",ExtraType:old,SkullOwner:{Name:Alex,Id:[I;1,2,3,4],Properties:{textures:[{Value:data,Signature:signed}]}}}"#,
        r#"{id:"minecraft:skull",profile:{name:Alex,id:[I;1,2,3,4],properties:[{name:textures,value:data,signature:signed}]}}"#,
    );
    fixture(
        "PlayerRespawnDataFix",
        Node::Player,
        r#"{respawn:{angle:12f,pos:[I;1,2,3]}}"#,
        r#"{respawn:{dimension:"minecraft:overworld",yaw:12f,pitch:0f,pos:[I;1,2,3]}}"#,
    );
    fixture(
        "PlayerUUIDFix",
        Node::Player,
        r#"{UUIDMost:4294967297L,UUIDLeast:-1L,RootVehicle:{AttachMost:2L,AttachLeast:3L},Attributes:[{Modifiers:[{UUIDMost:4L,UUIDLeast:5L}]}]}"#,
        r#"{UUID:[I;1,1,-1,-1],RootVehicle:{Attach:[I;0,2,0,3]},Attributes:[{Modifiers:[{UUID:[I;0,4,0,5]}]}]}"#,
    );
}

#[test]
fn poi_renaming_updates_records_in_sections_and_preserves_other_fields() {
    let old = r#"{Sections:{"-1":{Records:[{type:"minecraft:bee_hive",free_tickets:1},{type:"minecraft:nitwit"},{type:5},{}],Valid:1b},"0":{Records:bad}}}"#;
    let renamed = r#"{Sections:{"-1":{Records:[{type:"minecraft:beehive",free_tickets:1},{type:"minecraft:nitwit"},{type:5},{}],Valid:1b},"0":{Records:bad}}}"#;
    fixture("PoiTypeRenameFix", Node::PoiChunk, old, renamed);
    fixture(
        "PoiTypeRemoveFix",
        Node::PoiChunk,
        renamed,
        r#"{Sections:{"-1":{Records:[{type:"minecraft:beehive",free_tickets:1}],Valid:1b},"0":{Records:bad}}}"#,
    );
    fixture(
        "ReorganizePoi",
        Node::PoiChunk,
        r#"{"0":[{type:x}],"16":[{}]}"#,
        r#"{"16":[{}],Sections:{"0":{Records:[{type:x}]}}}"#,
    );
}

#[test]
fn raid_heroes_use_signed_uuid_words_and_preserve_invalid_entries() {
    let input = r#"{data:{Tick:10,Raids:[{CX:3,CY:64,CZ:-7,Id:2,BadOmenLevel:4,HeroesOfTheVillage:[{UUIDMost:4294967298L,UUIDLeast:-1L},{UUIDMost:0L,UUIDLeast:12L},{}]}]}}"#;
    let converted = r#"{data:{Tick:10,Raids:[{CX:3,CY:64,CZ:-7,Id:2,BadOmenLevel:4,HeroesOfTheVillage:[[I;1,2,-1,-1],{UUIDMost:0L,UUIDLeast:12L},{}]}]}}"#;
    fixture("SavedDataUUIDFix", Node::SavedDataRaids, input, converted);
    fixture(
        "RaidRenamesDataFix",
        Node::SavedDataRaids,
        converted,
        r#"{data:{tick:10,raids:[{center:[I;3,64,-7],id:2,raid_omen_level:4,heroes_of_the_village:[[I;1,2,-1,-1],{UUIDMost:0L,UUIDLeast:12L},{}]}]}}"#,
    );
    fixture(
        "RandomSequenceSettingsFix",
        Node::SavedDataRandomSequences,
        r#"{data:{key:[L;1,2]}}"#,
        r#"{data:{sequences:{key:[L;1,2]}}}"#,
    );
}

#[test]
fn recipe_reference_scoreboard_and_stat_keys_convert() {
    fixture(
        "RecipesFix",
        Node::Recipe,
        r#""minecraft:snow_layer""#,
        r#""minecraft:snow""#,
    );
    fixture(
        "RecipesRenameningFix",
        Node::Recipe,
        r#""minecraft:oak_bark""#,
        r#""minecraft:oak_wood""#,
    );
    fixture(
        "StonecutterRecipeRenameFix",
        Node::Advancements,
        r#"{"minecraft:recipes/building_blocks/quartz_slab_from_stonecutting":{done:1b}}"#,
        r#"{"minecraft:recipes/building_blocks/quartz_slab_from_quartz_block_stonecutting":{done:1b}}"#,
    );
    assert_eq!(
        Node::from_type_name("saved_data/scoreboard"),
        Some(Node::SavedDataScoreboard)
    );
    assert!(references().contains(&"multi_noise_biome_source_parameter_list"));
    fixture(
        "References",
        Node::Reference,
        r#""entity_tree""#,
        r#""@entity_tree""#,
    );
    fixture(
        "ScoreboardDisplaySlotFix",
        Node::SavedDataScoreboard,
        r#"{data:{DisplaySlots:{slot_0:main,slot_13:team,custom:preserved}}}"#,
        r#"{data:{DisplaySlots:{list:main,"sidebar.team.green":team,custom:preserved}}}"#,
    );
    fixture(
        "StatsCounterFix",
        Node::Stats,
        r#"{"stat.leaveGame":2,"stat.mineBlock.minecraft.grass":9L,"stat.useItem.minecraft.fish":4,"stat.killEntity.PigZombie":3,"stat.pickup.minecraft.spawn_egg":5,"stat.fake":6,"stat.jump":"bad"}"#,
        r#"{stats:{"minecraft:custom":{"minecraft:leave_game":2},"minecraft:mined":{"minecraft:grass_block":9L},"minecraft:used":{"minecraft:cod":4},"minecraft:killed":{"minecraft:zombie_pigman":3}}}"#,
    );
    fixture(
        "StatsCounterFix",
        Node::Objective,
        r#"{CriteriaName:"stat.craftItem.minecraft.boat"}"#,
        r#"{CriteriaName:"minecraft.crafted:minecraft.oak_boat"}"#,
    );
    fixture(
        "StatsRenameFix",
        Node::Objective,
        r#"{CriteriaName:"minecraft.custom:minecraft.play_one_minute"}"#,
        r#"{CriteriaName:"minecraft.custom:minecraft.play_time"}"#,
    );
}

#[test]
fn configured_structures_count_palette_occurrences_and_merge_reference_arrays() {
    fixture(
        "StructuresBecomeConfiguredFix",
        Node::Chunk,
        r#"{sections:[{biomes:{palette:["minecraft:taiga","minecraft:desert"]}},{biomes:{palette:["minecraft:desert"]}}],
             structures:{starts:{Village:{id:Village,ChunkX:1},mineshaft:{id:INVALID},EndCity:{id:EndCity},Unknown:{id:Unknown}},
                         References:{Village:[L;5],village:[L;5],Monument:[L;],EndCity:[L;10],fake:[L;2]}}}"#,
        r#"{sections:[{biomes:{palette:["minecraft:taiga","minecraft:desert"]}},{biomes:{palette:["minecraft:desert"]}}],
             structures:{starts:{"minecraft:village_desert":{id:"minecraft:village_desert",ChunkX:1},"minecraft:end_city":{id:"minecraft:end_city"}},
                         References:{"minecraft:village_desert":[L;5,5],"minecraft:end_city":[L;10]}}}"#,
    );
    fixture(
        "SavedDataFeaturePoolElementFix",
        Node::StructureFeature,
        r#"{Children:[{id:"minecraft:jigsaw",pool_element:{element_type:"minecraft:feature_pool_element",feature:{name:"minecraft:normal_tree",config:{foliage_placer:{type:"minecraft:pine_foliage_placer"}}}}}]}"#,
        r#"{Children:[{id:"minecraft:jigsaw",pool_element:{element_type:"minecraft:feature_pool_element",feature:"minecraft:pine"}}]}"#,
    );
}

#[test]
fn typed_entity_rename_callback_and_simple_id_rename_have_different_scope() {
    fn rename(name: &str, value: &mut D) -> String {
        assert!(value.get("id").is_none());
        assert!(value.get("Health").is_none());
        if name == "minecraft:guardian" && value.boolean("Elder", false) {
            value.remove("Elder");
            "minecraft:elder_guardian".into()
        } else {
            name.into()
        }
    }
    let mut entity = nbt(r#"{id:"minecraft:guardian",Elder:1b,Health:8f}"#);
    find_fix("SimpleEntityRenameFix")
        .unwrap()
        .apply_to(
            Node::Entity,
            &mut entity,
            &FixOptions {
                entity_renamer: Some(rename),
                entity_typed_fields: &["Health"],
                ..FixOptions::default()
            },
        )
        .unwrap();
    assert_eq!(entity, nbt(r#"{id:"minecraft:elder_guardian",Health:8f}"#));
    let mut name = D::from("minecraft:zombie_pigman");
    find_fix("SimplestEntityRenameFix")
        .unwrap()
        .apply_to(
            Node::EntityName,
            &mut name,
            &FixOptions {
                renames: Some(&[("minecraft:zombie_pigman", "minecraft:zombified_piglin")]),
                ..FixOptions::default()
            },
        )
        .unwrap();
    assert_eq!(name, D::from("minecraft:zombified_piglin"));
}

#[test]
fn redstone_potions_trident_and_weapon_data_use_canvas_field_names() {
    fixture(
        "RedstoneWireConnectionsFix",
        Node::BlockState,
        r#"{Name:"minecraft:redstone_wire",Properties:{east:none,west:none,north:up,south:none,power:"1"}}"#,
        r#"{Name:"minecraft:redstone_wire",Properties:{east:none,west:none,north:up,south:side,power:"1"}}"#,
    );
    fixture(
        "ThrownPotionSplitFix",
        Node::Entity,
        r#"{id:"minecraft:potion",Item:{id:"minecraft:lingering_potion"}}"#,
        r#"{id:"minecraft:lingering_potion",Item:{id:"minecraft:lingering_potion"}}"#,
    );
    fixture(
        "TippedArrowPotionToItemFix",
        Node::Entity,
        r#"{id:"minecraft:arrow",Potion:"minecraft:poison",Color:46,item:{id:"minecraft:tipped_arrow",tag:{own:1}}}"#,
        r#"{id:"minecraft:arrow",item:{id:"minecraft:tipped_arrow",tag:{own:1,Potion:"minecraft:poison",CustomPotionColor:46}}}"#,
    );
    fixture(
        "TridentAnimationFix",
        Node::DataComponents,
        r#"{"minecraft:consumable":{animation:spear}}"#,
        r#"{"minecraft:consumable":{animation:trident}}"#,
    );
    fixture(
        "WeaponSmithChestLootTableFix",
        Node::BlockEntity,
        r#"{id:"minecraft:chest",LootTable:"minecraft:chests/village_blacksmith"}"#,
        r#"{id:"minecraft:chest",LootTable:"minecraft:chests/village/village_weaponsmith"}"#,
    );
    fixture(
        "ProjectileStoredWeaponFix",
        Node::Entity,
        r#"{id:"minecraft:arrow",weapon:{id:"minecraft:bow",count:1}}"#,
        r#"{id:"minecraft:arrow",weapon:{id:"minecraft:bow",count:1}}"#,
    );
}

#[test]
fn legacy_json_text_and_books_keep_plain_text_and_stabilize_object_keys() {
    fixture(
        "SignTextStrictJsonFix",
        Node::BlockEntity,
        r#"{id:Sign,Text1:'"hello"',Text2:'{text:"hi",bold:true}',Text3:null,Text4:'oops'}"#,
        r#"{id:Sign,Text1:'{"text":"hello"}',Text2:'{"bold":true,"text":"hi"}',Text3:'{"text":""}',Text4:'{"text":"oops"}'}"#,
    );
    fixture(
        "WrittenBookPagesStrictJsonFix",
        Node::ItemStack,
        r#"{id:"minecraft:written_book",tag:{pages:['{text:"page"}',"literal"]}}"#,
        r#"{id:"minecraft:written_book",tag:{pages:['{"text":"page"}','{"text":"literal"}']}}"#,
    );
    fixture(
        "ScoreboardDisplayNameFix",
        Node::Team,
        r#"{DisplayName:"The Team"}"#,
        r#"{DisplayName:'{"text":"The Team"}'}"#,
    );
}

#[test]
fn text_flags_change_only_strings_and_events_convert_recursively() {
    fixture(
        "UnflattenTextComponentFix",
        Node::TextComponent,
        r#"'{text:"hello",bold:"TRUE",italic:false,extra:["!"]}'"#,
        r#"{text:hello,bold:"TRUE",italic:0b,extra:["!"]}"#,
    );
    fixture(
        "TextComponentStringifiedFlagsFix",
        Node::TextComponent,
        r#"{text:hello,bold:"TrUe",italic:"yes",underline:"true",underlined:2b,strikethrough:" true ",extra:[{obfuscated:"true"}]}"#,
        r#"{text:hello,bold:1b,italic:0b,underline:"true",underlined:2b,strikethrough:0b,extra:[{obfuscated:1b}]}"#,
    );
    fixture(
        "TextComponentHoverAndClickEventFix",
        Node::TextComponent,
        r#"{text:hello,clickEvent:{action:change_page,value:"0"},hoverEvent:{action:show_item,contents:{id:"minecraft:stone",count:5}},extra:[{clickEvent:{action:open_url,value:"file:/secret"}}]}"#,
        r#"{text:hello,click_event:{action:change_page,page:1},hover_event:{action:show_item,id:"minecraft:stone",count:5},extra:[{}]}"#,
    );
}

#[test]
fn tooltip_and_pot_components_unpack_nbt_fields() {
    fixture(
        "TooltipDisplayComponentFix",
        Node::DataComponents,
        r#"{"minecraft:dyed_color":{rgb:15,show_in_tooltip:0b},"minecraft:hide_additional_tooltip":{},"minecraft:instrument":x,"minecraft:can_break":{predicates:[{}],show_in_tooltip:0b}}"#,
        r#"{"minecraft:dyed_color":15,"minecraft:instrument":x,"minecraft:can_break":[{}],"minecraft:tooltip_display":{hide_tooltip:0b,hidden_components:["minecraft:instrument","minecraft:can_break","minecraft:dyed_color"]}}"#,
    );
    fixture(
        "PotDecorationsBlockEntityUnflatteningFix",
        Node::BlockEntity,
        r#"{id:"minecraft:decorated_pot",sherds:["minecraft:angler_pottery_sherd"]}"#,
        r#"{id:"minecraft:decorated_pot",sherds:{back:{id:"minecraft:angler_pottery_sherd"},left:{id:"minecraft:brick"},right:{id:"minecraft:brick"},front:{id:"minecraft:brick"}}}"#,
    );
}

#[test]
fn villager_trade_updates_buy_second_buy_and_sell_without_dropping_stack_data() {
    fixture(
        "VillagerTradeFix",
        Node::VillagerTrade,
        r#"{buy:{id:"minecraft:carved_pumpkin",Count:2b},buyB:{id:"minecraft:carved_pumpkin",tag:{keep:1}},sell:{id:"minecraft:carved_pumpkin",Count:3b},uses:2}"#,
        r#"{buy:{id:"minecraft:pumpkin",Count:2b},buyB:{id:"minecraft:pumpkin",tag:{keep:1}},sell:{id:"minecraft:pumpkin",Count:3b},uses:2}"#,
    );
    fixture(
        "VillagerRebuildLevelAndXpFix",
        Node::Entity,
        r#"{id:"minecraft:villager",VillagerData:{level:1},Offers:{Recipes:[{},{},{},{},{},{}]}}"#,
        r#"{id:"minecraft:villager",VillagerData:{level:3},Offers:{Recipes:[{},{},{},{},{},{}]},Xp:50}"#,
    );
    fixture(
        "VillagerDataFix",
        Node::Entity,
        r#"{id:"minecraft:villager",Profession:3,Career:2,CareerLevel:4}"#,
        r#"{id:"minecraft:villager",VillagerData:{type:"minecraft:plains",profession:"minecraft:weaponsmith",level:4}}"#,
    );
    fixture(
        "ZombieVillagerRebuildXpFix",
        Node::Entity,
        r#"{id:"minecraft:zombie_villager",VillagerData:{level:5}}"#,
        r#"{id:"minecraft:zombie_villager",VillagerData:{level:5},Xp:150}"#,
    );
}

#[test]
fn world_gen_settings_build_default_flat_buffet_and_customized_dimensions() {
    let flat = run(
        "WorldGenSettingsFix",
        Node::WorldGenSettings,
        nbt(r#"{RandomSeed:9007199254740993L,generatorName:FLAT,MapFeatures:0b,BonusChest:1b}"#),
    );
    assert_eq!(flat.get("seed"), Some(&D::Long(9007199254740993)));
    assert_eq!(flat.get("generate_features"), Some(&false.into()));
    assert_eq!(flat.get("bonus_chest"), Some(&true.into()));
    assert_eq!(
        flat.path(&["dimensions", "minecraft:overworld", "generator", "settings"]),
        Some(&nbt(
            r#"{layers:[{height:1,block:"minecraft:bedrock"},{height:2,block:"minecraft:dirt"},{height:1,block:"minecraft:grass_block"}],
             biome:"minecraft:plains",structures:{stronghold:{distance:32,spread:3,count:128},structures:{"minecraft:village":{spacing:32,separation:8,salt:10387312}}}}"#
        ))
    );
    assert_eq!(
        flat.path(&[
            "dimensions",
            "minecraft:the_nether",
            "generator",
            "biome_source",
            "preset"
        ]),
        Some(&"minecraft:nether".into())
    );
    assert_eq!(
        flat.path(&["dimensions", "minecraft:the_end", "generator", "settings"]),
        Some(&"minecraft:end".into())
    );
    let buffet = run(
        "WorldGenSettingsFix",
        Node::WorldGenSettings,
        nbt(
            r#"{generatorName:buffet,generatorOptions:{chunk_generator:{type:"minecraft:caves"},biome_source:{type:"minecraft:fixed",options:{biomes:["minecraft:forest"]}}}}"#,
        ),
    );
    assert_eq!(
        buffet.path(&["dimensions", "minecraft:overworld"]),
        Some(&nbt(
            r#"{type:"minecraft:overworld_caves",generator:{type:"minecraft:noise",seed:0L,settings:"minecraft:caves",biome_source:{type:"minecraft:fixed",biome:"minecraft:forest"}}}"#
        ))
    );
    let custom = run(
        "WorldGenSettingsFix",
        Node::WorldGenSettings,
        nbt(r#"{generatorName:customized,generatorOptions:"legacy config"}"#),
    );
    assert_eq!(
        custom.get("legacy_custom_options"),
        Some(&"legacy config".into())
    );
    assert_eq!(
        custom.path(&[
            "dimensions",
            "minecraft:overworld",
            "generator",
            "biome_source",
            "legacy_biome_init_layer"
        ]),
        None
    );
    let legacy = run(
        "WorldGenSettingsFix",
        Node::WorldGenSettings,
        nbt(r#"{generatorName:default,generatorVersion:0}"#),
    );
    assert_eq!(
        legacy.path(&[
            "dimensions",
            "minecraft:overworld",
            "generator",
            "biome_source",
            "legacy_biome_init_layer"
        ]),
        Some(&true.into())
    );
}

#[test]
fn world_gen_height_handles_experimental_noise_and_flat_layers() {
    fixture(
        "WorldGenSettingsHeightAndBiomeFix",
        Node::WorldGenSettings,
        r#"{dimensions:{"minecraft:overworld":{generator:{type:"minecraft:noise",settings:"minecraft:overworld",biome_source:{type:"minecraft:multi_noise",large_biomes:1b,seed:5L}}}}}"#,
        r#"{dimensions:{"minecraft:overworld":{generator:{type:"minecraft:noise",settings:"minecraft:large_biomes",biome_source:{type:"minecraft:multi_noise",preset:"minecraft:overworld"}}}}}"#,
    );
    fixture(
        "WorldGenSettingsHeightAndBiomeFix",
        Node::WorldGenSettings,
        r#"{has_increased_height_already:0b,dimensions:{"minecraft:overworld":{generator:{type:"minecraft:flat",settings:{layers:[{height:1,block:"minecraft:bedrock"}]}}}}}"#,
        r#"{dimensions:{"minecraft:overworld":{generator:{type:"minecraft:flat",settings:{layers:[{height:64,block:"minecraft:air"},{height:1,block:"minecraft:bedrock"}]}}}}}"#,
    );
    fixture(
        "WorldSpawnDataFix",
        Node::Level,
        r#"{SpawnX:5,SpawnY:70,SpawnZ:-2,SpawnAngle:15f}"#,
        r#"{spawn:{dimension:"minecraft:overworld",pos:[I;5,70,-2],yaw:15f,pitch:0f}}"#,
    );
    fixture(
        "WorldBorderWarningTimeFix",
        Node::SavedDataWorldBorder,
        r#"{data:{warning_time:15}}"#,
        r#"{data:{warning_time:300}}"#,
    );
    let mut bad = nbt(r#"{dimensions:{"custom:world":{generator:{}}}}"#);
    assert_eq!(
        find_fix("WorldGenSettingsDisallowOldCustomWorldsFix")
            .unwrap()
            .apply_to(Node::WorldGenSettings, &mut bad, &FixOptions::default()),
        Err(FixError::OldCustomWorld)
    );
}

#[test]
fn trial_spawner_registry_matches_every_vanilla_config_pair() {
    for &(id, normal, ominous) in super::tables::TRIAL_CONFIGS {
        let input = D::compound([
            ("id", "minecraft:trial_spawner".into()),
            ("normal_config", nbt(normal)),
            ("ominous_config", nbt(ominous)),
        ]);
        let output = run("TrialSpawnerConfigInRegistryFix", Node::BlockEntity, input);
        assert_eq!(
            output.get("normal_config"),
            Some(&format!("minecraft:{id}/normal").into())
        );
        assert_eq!(
            output.get("ominous_config"),
            Some(&format!("minecraft:{id}/ominous").into())
        );
    }
    fixture(
        "TrialSpawnerConfigFix",
        Node::BlockEntity,
        r#"{id:"minecraft:trial_spawner",spawn_range:4,total_mobs:6f,ominous_config:{spawn_range:2}}"#,
        r#"{id:"minecraft:trial_spawner",normal_config:{spawn_range:4,total_mobs:6f},ominous_config:{spawn_range:2}}"#,
    );
}

#[test]
fn trapped_chest_reads_old_contiguous_palette_and_tick_fix_keeps_source_lists() {
    let mut words = vec![0; 256];
    words[0] = 0x10;
    let mut section =
        nbt(r#"{Y:0b,Palette:[{Name:"minecraft:air"},{Name:"minecraft:trapped_chest"}]}"#);
    section.set("BlockStates", D::LongArray(words));
    let mut chunk = nbt(
        r#"{Level:{xPos:-1,zPos:2,TileEntities:[{id:"minecraft:chest",x:-15,y:0,z:32},{id:"minecraft:chest",x:-16,y:0,z:32}]}}"#,
    );
    chunk.update("Level", |level| {
        level.set("Sections", D::List(vec![section]))
    });
    let converted = run("TrappedChestBlockEntityFix", Node::Chunk, chunk);
    let entities = converted
        .path(&["Level", "TileEntities"])
        .and_then(D::as_list)
        .unwrap();
    assert_eq!(entities[0].string("id"), "minecraft:trapped_chest");
    assert_eq!(entities[1].string("id"), "minecraft:chest");
    fixture(
        "OverreachingTickFix",
        Node::Chunk,
        r#"{xPos:0,zPos:0,block_ticks:[{x:16,z:-1},{x:2,z:2},{x:32,z:0}],UpgradeData:{retained:1}}"#,
        r#"{xPos:0,zPos:0,block_ticks:[{x:16,z:-1},{x:2,z:2},{x:32,z:0}],UpgradeData:{retained:1,neighbor_block_ticks:[{x:16,z:-1}]}}"#,
    );
}

#[test]
fn flat_world_options_supply_placement_overrides_before_structure_flattening() {
    let old = nbt(
        r#"{generatorName:flat,generatorOptions:{biome:"minecraft:desert",layers:[],
        structures:{village:{distance:"3"},biome_1:{distance:"40"},stronghold:{distance:"0",spread:"5",count:"bad"},oceanmonument:{spacing:"50"}}}}"#,
    );
    let world = run("WorldGenSettingsFix", Node::WorldGenSettings, old);
    let world = run("StructureSettingsFlattenFix", Node::WorldGenSettings, world);
    let settings = world
        .path(&["dimensions", "minecraft:overworld", "generator", "settings"])
        .unwrap();
    assert_eq!(settings.string("biome"), "minecraft:desert");
    let structures = settings.get("structures").unwrap();
    assert_eq!(
        structures.get("minecraft:village"),
        Some(&nbt(
            r#"{type:"minecraft:random_spread",spacing:9,separation:8,salt:10387312}"#
        ))
    );
    assert_eq!(
        structures.get("minecraft:pillager_outpost"),
        Some(&nbt(
            r#"{type:"minecraft:random_spread",spacing:40,separation:8,salt:165745296}"#
        ))
    );
    assert_eq!(
        structures.get("minecraft:stronghold"),
        Some(&nbt(
            r#"{type:"minecraft:concentric_rings",distance:1,spread:5,count:128}"#
        ))
    );
    assert_eq!(
        structures.get("minecraft:monument"),
        Some(&nbt(
            r#"{type:"minecraft:random_spread",spacing:50,separation:5,salt:10387313}"#
        ))
    );
}

#[test]
fn schema_only_rules_offer_the_typed_reader_at_the_correct_boundary() {
    fn codec(node: Node, value: &D) -> Result<D, FixError> {
        if node == Node::Player {
            return Err(FixError::Schema("malformed player record".into()));
        }
        let mut value = value.clone();
        value.update("weapon", |weapon| weapon.set("count", D::Int(1)));
        Ok(value)
    }

    let opts = FixOptions {
        schema_round_trip: Some(codec),
        ..FixOptions::default()
    };
    let mut arrow = nbt(r#"{id:"minecraft:spectral_arrow",weapon:{id:"minecraft:bow"}}"#);
    find_fix("ProjectileStoredWeaponFix")
        .unwrap()
        .apply_to(Node::Entity, &mut arrow, &opts)
        .unwrap();
    assert_eq!(
        arrow,
        nbt(r#"{id:"minecraft:spectral_arrow",weapon:{id:"minecraft:bow",count:1}}"#)
    );
    let mut unchanged = nbt(r#"{id:"minecraft:skeleton",weapon:{id:"minecraft:bow"}}"#);
    let old = unchanged.clone();
    find_fix("ProjectileStoredWeaponFix")
        .unwrap()
        .apply_to(Node::Entity, &mut unchanged, &opts)
        .unwrap();
    assert_eq!(unchanged, old);
    assert!(matches!(
        find_fix("WriteAndReadFix")
            .unwrap()
            .apply_to(Node::Player, &mut unchanged, &opts),
        Err(FixError::Schema(_))
    ));
    assert_eq!(unchanged, old);
}

#[test]
fn remove_block_entity_tag_handles_legacy_items_and_paper_chunk_notifications() {
    use std::sync::OnceLock;
    type Removal = (String, String, [i32; 3], MapTag);
    static REMOVED: OnceLock<Removal> = OnceLock::new();
    fn notify(world: &str, id: &str, pos: [i32; 3], persistence: &MapTag) {
        REMOVED
            .set((world.into(), id.into(), pos, persistence.clone()))
            .unwrap();
    }

    let fix = find_fix("RemoveBlockEntityTagFix").unwrap();
    let mut old = nbt(
        r#"{id:"minecraft:flower_pot",tag:{BlockEntityTag:{id:"minecraft:flower_pot"},Keep:1}}"#,
    );
    fix.apply_to(
        Node::ItemStack,
        &mut old,
        &FixOptions {
            legacy: true,
            ..FixOptions::default()
        },
    )
    .unwrap();
    assert_eq!(old, nbt(r#"{id:"minecraft:flower_pot",tag:{Keep:1}}"#));
    let mut chunk = nbt(
        r#"{__context:{level_identifier:"minecraft:overworld"},block_entities:[
        {id:"minecraft:bed",x:8,y:64,z:-1,PublicBukkitValues:{"plugin:data":4}},
        {id:"minecraft:chest",x:8,y:65,z:-1}]}"#,
    );
    fix.apply_to(
        Node::Chunk,
        &mut chunk,
        &FixOptions {
            block_entity_removed: Some(notify),
            ..FixOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        chunk,
        nbt(
            r#"{__context:{level_identifier:"minecraft:overworld"},block_entities:[{id:"minecraft:chest",x:8,y:65,z:-1}]}"#
        )
    );
    let (world, id, pos, persistent) = REMOVED.get().unwrap();
    assert_eq!(
        (world.as_str(), id.as_str(), *pos),
        ("minecraft:overworld", "minecraft:bed", [8, 64, -1])
    );
    assert_eq!(persistent.get("plugin:data"), Some(&D::Int(4)));
}
