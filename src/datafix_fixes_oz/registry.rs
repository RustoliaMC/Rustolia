use super::dynamic::{lookup, namespaced};
use super::{
    Dynamic as D, MapTag, blocks, entities, options, particle, saved, stats, tables, text, worldgen,
};

macro_rules! nodes {
    ($($node:ident => $name:literal),+ $(,)?) => {
        /// A typed data-fixer reference, represented by its serialized NBT.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Node { $($node),+ }

        impl Node {
            pub fn type_name(self) -> &'static str {
                match self { $(Self::$node => $name),+ }
            }

            pub fn from_type_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$node)),+, _ => None }
            }
        }
    };
}

pub type EntityRenamer = fn(&str, &mut D) -> String;
pub type NameRenamer = fn(&str) -> String;
pub type SchemaRoundTrip = fn(Node, &D) -> Result<D, FixError>;
pub type BlockEntityRemoved = fn(&str, &str, [i32; 3], &MapTag);

/// Parameters corresponding to the Java constructors and schema callbacks.
/// An explicit empty rename or ID table overrides the historical defaults.
#[derive(Clone, Copy, Default)]
pub struct FixOptions<'a> {
    pub renames: Option<&'a [(&'a str, &'a str)]>,
    pub renamer: Option<NameRenamer>,
    /// Called with the old choice and its remainder. The registry handles the ID.
    pub entity_renamer: Option<EntityRenamer>,
    /// Recognized fields of the entity choice, excluded from the remainder callback.
    pub entity_typed_fields: &'a [&'a str],
    pub predicate: Option<fn(&str) -> bool>,
    pub choice: Option<&'a str>,
    pub fields: Option<(&'a str, &'a str)>,
    pub graphics_split: Option<(&'a str, [&'a str; 3])>,
    pub ids: Option<&'a [&'a str]>,
    pub legacy: bool,
    /// Output schema reader/writer for a typed caller.
    pub schema_round_trip: Option<SchemaRoundTrip>,
    /// Paper removal notification for chunk block entities with world context and coordinates.
    pub block_entity_removed: Option<BlockEntityRemoved>,
}

impl FixOptions<'_> {
    pub(super) fn rename<'a>(
        &'a self,
        key: &'a str,
        default: &'a [(&'a str, &'a str)],
    ) -> std::borrow::Cow<'a, str> {
        match self.renamer {
            Some(rename) => std::borrow::Cow::Owned(rename(key)),
            None => std::borrow::Cow::Borrowed(lookup(key, self.renames.unwrap_or(default))),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceKind {
    Transform,
    AbstractFix,
    SchemaTransition,
    RenameTable,
    References,
    PackageMetadata,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FixError {
    WrongNode { fix: &'static str, node: Node },
    MissingOption(&'static str),
    OldCustomWorld,
    Schema(String),
}

impl std::fmt::Display for FixError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongNode { fix, node } => {
                write!(f, "{fix} does not accept {}", node.type_name())
            }
            Self::MissingOption(option) => write!(f, "missing fix option {option}"),
            Self::OldCustomWorld => f.write_str("Unable load old custom worlds."),
            Self::Schema(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for FixError {}

pub trait DataFix {
    fn name(&self) -> &'static str;
    fn kind(&self) -> SourceKind;
    /// An empty slice means the caller supplies the schema reference.
    fn nodes(&self) -> &'static [Node];
    fn apply_to(&self, node: Node, value: &mut D, options: &FixOptions<'_>)
    -> Result<(), FixError>;
}

type Transform = fn(Node, &mut D, &FixOptions<'_>) -> Result<(), FixError>;

pub struct Fix {
    name: &'static str,
    nodes: &'static [Node],
    kind: SourceKind,
    transform: Transform,
}

impl DataFix for Fix {
    fn name(&self) -> &'static str {
        self.name
    }
    fn kind(&self) -> SourceKind {
        self.kind
    }
    fn nodes(&self) -> &'static [Node] {
        self.nodes
    }

    fn apply_to(
        &self,
        node: Node,
        value: &mut D,
        options: &FixOptions<'_>,
    ) -> Result<(), FixError> {
        if !self.nodes.is_empty() && !self.nodes.contains(&node) {
            return Err(FixError::WrongNode {
                fix: self.name,
                node,
            });
        }
        (self.transform)(node, value, options)
    }
}

pub fn find_fix(source_name: &str) -> Option<&'static Fix> {
    let name = source_name.strip_suffix(".java").unwrap_or(source_name);
    FIXES
        .binary_search_by_key(&name, |fix| fix.name)
        .ok()
        .map(|index| &FIXES[index])
}

/// Type names from Canvas's References class, in declaration order.
pub fn references() -> &'static [&'static str] {
    tables::REFERENCES
}

fn reference(_: Node, value: &mut D, _: &FixOptions<'_>) {
    value.edit_string(|name| format!("@{name}"));
}

// These rules change the schema interpretation of an existing NBT value.
// A serialized value already has the correct shape. A caller with typed
// schemas can supply its output reader/writer at this boundary.
fn round_trip(node: Node, value: &mut D, opts: &FixOptions<'_>) -> Result<(), FixError> {
    if let Some(codec) = opts.schema_round_trip {
        *value = codec(node, value)?;
    }
    Ok(())
}

fn projectile_weapon(node: Node, value: &mut D, opts: &FixOptions<'_>) -> Result<(), FixError> {
    if value.id_is("minecraft:arrow") || value.id_is("minecraft:spectral_arrow") {
        round_trip(node, value, opts)?;
    }
    Ok(())
}

macro_rules! infallible {
    ($f:expr) => {
        |node, value, options| {
            let transform: fn(Node, &mut D, &FixOptions<'_>) = $f;
            transform(node, value, options);
            Ok(())
        }
    };
}
nodes! {
    Level => "level",
    LightweightLevel => "lightweight_level",
    Player => "player",
    Chunk => "chunk",
    Hotbar => "hotbar",
    Options => "options",
    Structure => "structure",
    Stats => "stats",
    SavedDataCommandStorage => "saved_data/command_storage",
    SavedDataCustomBossEvents => "saved_data/custom_boss_events",
    SavedDataEnderDragonFight => "saved_data/ender_dragon_fight",
    SavedDataGameRules => "saved_data/game_rules",
    SavedDataTickets => "saved_data/tickets",
    SavedDataMapData => "saved_data/map_data",
    SavedDataIdcounts => "saved_data/idcounts",
    SavedDataRaids => "saved_data/raids",
    SavedDataRandomSequences => "saved_data/random_sequences",
    SavedDataScheduledEvents => "saved_data/scheduled_events",
    SavedDataScoreboard => "saved_data/scoreboard",
    SavedDataStopwatches => "saved_data/stopwatches",
    SavedDataStructureFeatureIndices => "saved_data/structure_feature_indices",
    SavedDataWanderingTrader => "saved_data/wandering_trader",
    SavedDataWeather => "saved_data/weather",
    SavedDataWorldBorder => "saved_data/world_border",
    SavedDataWorldClocks => "saved_data/world_clocks",
    SavedDataWorldGenSettings => "saved_data/world_gen_settings",
    Advancements => "advancements",
    PoiChunk => "poi_chunk",
    EntityChunk => "entity_chunk",
    DebugProfile => "debug_profile",
    BlockEntity => "block_entity",
    ItemStack => "item_stack",
    BlockState => "block_state",
    FlatBlockState => "flat_block_state",
    DataComponents => "data_components",
    VillagerTrade => "villager_trade",
    Particle => "particle",
    TextComponent => "text_component",
    EntityEquipment => "entity_equipment",
    EntityName => "entity_name",
    EntityTree => "entity_tree",
    Entity => "entity",
    BlockName => "block_name",
    ItemName => "item_name",
    GameEventName => "game_event_name",
    UntaggedSpawner => "untagged_spawner",
    StructureFeature => "structure_feature",
    Objective => "objective",
    Team => "team",
    Recipe => "recipe",
    Biome => "biome",
    MultiNoiseBiomeSourceParameterList => "multi_noise_biome_source_parameter_list",
    WorldGenSettings => "world_gen_settings",
    Reference => "@reference",
    Package => "@package",
}

pub static FIXES: &[Fix] = &[
    Fix {
        name: "OminousBannerBlockEntityRenameFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::banner_block(v)),
    },
    Fix {
        name: "OminousBannerRarityFix",
        nodes: &[Node::BlockEntity, Node::ItemStack],
        kind: SourceKind::Transform,
        transform: infallible!(|n, v, _| text::banner_rarity(
            v,
            if n == Node::BlockEntity {
                "minecraft:banner"
            } else {
                "minecraft:white_banner"
            }
        )),
    },
    Fix {
        name: "OminousBannerRenameFix",
        nodes: &[Node::ItemStack],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::banner_item(v)),
    },
    Fix {
        name: "OptionsAccessibilityOnboardFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.set("onboardAccessibility", "false".into())),
    },
    Fix {
        name: "OptionsAddTextBackgroundFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::background(v)),
    },
    Fix {
        name: "OptionsAmbientOcclusionFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::ambient(v)),
    },
    Fix {
        name: "OptionsFancyGraphicsToGraphicsModeFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::fancy(v)),
    },
    Fix {
        name: "OptionsForceDefaultGraphicsApiFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.set("preferredGraphicsBackend", "default".into())),
    },
    Fix {
        name: "OptionsForceVBOFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.set("useVbo", "true".into())),
    },
    Fix {
        name: "OptionsGraphicsModeSplitFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| options::graphics_split(v, o)),
    },
    Fix {
        name: "OptionsKeyLwjgl3Fix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::lwjgl(v)),
    },
    Fix {
        name: "OptionsKeyTranslationFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::key_translation(v)),
    },
    Fix {
        name: "OptionsLowerCaseLanguageFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.update("lang", |s| s.edit_string(str::to_lowercase))),
    },
    Fix {
        name: "OptionsMenuBlurrinessFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::blurriness(v)),
    },
    Fix {
        name: "OptionsMusicToastFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::music(v)),
    },
    Fix {
        name: "OptionsProgrammerArtFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| options::programmer_art(v)),
    },
    Fix {
        name: "OptionsRenameFieldFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| options::rename(v, o)),
    },
    Fix {
        name: "OptionsSetGraphicsPresetToCustomFix",
        nodes: &[Node::Options],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.set("graphicsPreset", "custom".into())),
    },
    Fix {
        name: "OverreachingTickFix",
        nodes: &[Node::Chunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::overreaching_ticks(v)),
    },
    Fix {
        name: "ParticleUnflatteningFix",
        nodes: &[Node::Particle],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| particle::unflatten(v)),
    },
    Fix {
        name: "PlayerEquipmentFix",
        nodes: &[Node::Player],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::player_equipment(v)),
    },
    Fix {
        name: "PlayerHeadBlockProfileFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::head_profile(v)),
    },
    Fix {
        name: "PlayerRespawnDataFix",
        nodes: &[Node::Player],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::player_respawn(v)),
    },
    Fix {
        name: "PlayerUUIDFix",
        nodes: &[Node::Player],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::player_uuid(v)),
    },
    Fix {
        name: "PoiTypeRemoveFix",
        nodes: &[Node::PoiChunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| saved::poi_remove(v, o)),
    },
    Fix {
        name: "PoiTypeRenameFix",
        nodes: &[Node::PoiChunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| saved::poi_rename(v, o)),
    },
    Fix {
        name: "PotDecorationsBlockEntityUnflatteningFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::pot_block(v)),
    },
    Fix {
        name: "PotDecorationsComponentUnflatteningFix",
        nodes: &[Node::DataComponents],
        kind: SourceKind::Transform,
        transform: infallible!(
            |_, v, _| v.update("minecraft:pot_decorations", blocks::unpack_sherds)
        ),
    },
    Fix {
        name: "PrimedTntBlockStateFixer",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::tnt(v)),
    },
    Fix {
        name: "ProjectileStoredWeaponFix",
        nodes: &[Node::Entity],
        kind: SourceKind::SchemaTransition,
        transform: projectile_weapon,
    },
    Fix {
        name: "RaidRenamesDataFix",
        nodes: &[Node::SavedDataRaids],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| saved::raid_renames(v)),
    },
    Fix {
        name: "RandomSequenceSettingsFix",
        nodes: &[Node::SavedDataRandomSequences],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.update("data", |data| *data =
            D::compound([("sequences", std::mem::replace(data, D::empty_map()))]))),
    },
    Fix {
        name: "RecipesFix",
        nodes: &[Node::Recipe],
        kind: SourceKind::RenameTable,
        transform: infallible!(|_, v, _| v.edit_string(|id| lookup(
            &namespaced(id),
            tables::RECIPES
        )
        .into())),
    },
    Fix {
        name: "RecipesRenameningFix",
        nodes: &[Node::Recipe],
        kind: SourceKind::RenameTable,
        transform: infallible!(|_, v, _| v.edit_string(|id| lookup(
            &namespaced(id),
            tables::RECIPE_RENAMES
        )
        .into())),
    },
    Fix {
        name: "RedstoneWireConnectionsFix",
        nodes: &[Node::BlockState],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::redstone(v)),
    },
    Fix {
        name: "References",
        nodes: &[Node::Reference],
        kind: SourceKind::References,
        transform: infallible!(reference),
    },
    Fix {
        name: "RemapChunkStatusFix",
        nodes: &[Node::Chunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| blocks::remap_status(v, o)),
    },
    Fix {
        name: "RemoveBlockEntityTagFix",
        nodes: &[Node::ItemStack, Node::Entity, Node::Structure, Node::Chunk],
        kind: SourceKind::Transform,
        transform: infallible!(blocks::remove_block_entity),
    },
    Fix {
        name: "RemoveBlockTransformerComponentFix",
        nodes: &[Node::DataComponents],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| {
            v.remove("minecraft:block_transformer");
        }),
    },
    Fix {
        name: "RemoveEmptyItemInBrushableBlockFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::empty_brushable(v)),
    },
    Fix {
        name: "RemoveGolemGossipFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::golem_gossip(v)),
    },
    Fix {
        name: "RenameEnchantmentsFix",
        nodes: &[Node::ItemStack],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| blocks::rename_enchantments(v, o)),
    },
    Fix {
        name: "RenameNameplateToNameTagFix",
        nodes: &[Node::DataComponents, Node::Entity, Node::Player],
        kind: SourceKind::Transform,
        transform: infallible!(|n, v, _| entities::nameplate(n, v)),
    },
    Fix {
        name: "RenamedCoralFansFix",
        nodes: &[Node::BlockName, Node::BlockState, Node::FlatBlockState],
        kind: SourceKind::RenameTable,
        transform: infallible!(|n, v, _| blocks::rename_legacy_block(n, v, tables::CORAL_FANS)),
    },
    Fix {
        name: "RenamedCoralFix",
        nodes: &[
            Node::BlockName,
            Node::BlockState,
            Node::FlatBlockState,
            Node::ItemName,
        ],
        kind: SourceKind::RenameTable,
        transform: infallible!(|n, v, _| if n == Node::ItemName {
            v.edit_string(|id| lookup(&namespaced(id), tables::CORAL).into());
        } else {
            blocks::rename_legacy_block(n, v, tables::CORAL);
        }),
    },
    Fix {
        name: "ReorganizePoi",
        nodes: &[Node::PoiChunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| saved::reorganize_poi(v)),
    },
    Fix {
        name: "SaddleEquipmentSlotFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::saddle(v)),
    },
    Fix {
        name: "SavedDataFeaturePoolElementFix",
        nodes: &[Node::StructureFeature],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| saved::feature_pool(v)),
    },
    Fix {
        name: "SavedDataUUIDFix",
        nodes: &[Node::SavedDataRaids],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| saved::raid_uuid(v)),
    },
    Fix {
        name: "ScoreboardDisplayNameFix",
        nodes: &[Node::Objective, Node::Team],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::scoreboard_name(v)),
    },
    Fix {
        name: "ScoreboardDisplaySlotFix",
        nodes: &[Node::SavedDataScoreboard],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| saved::display_slots(v)),
    },
    Fix {
        name: "SignTextStrictJsonFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::sign_strict(v)),
    },
    Fix {
        name: "SignsOpFlagFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| if v.id_is("minecraft:sign")
            || v.id_is("minecraft:hanging_sign")
        {
            v.set("allow_op_features", true.into());
        }),
    },
    Fix {
        name: "SimpleEntityRenameFix",
        nodes: &[Node::Entity],
        kind: SourceKind::AbstractFix,
        transform: |_, v, o| entities::simple_entity(v, o),
    },
    Fix {
        name: "SimplestEntityRenameFix",
        nodes: &[Node::Entity, Node::EntityName],
        kind: SourceKind::AbstractFix,
        transform: entities::simplest_entity,
    },
    Fix {
        name: "SpawnerDataFix",
        nodes: &[Node::UntaggedSpawner],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::spawner(v)),
    },
    Fix {
        name: "StatsCounterFix",
        nodes: &[Node::Stats, Node::Objective],
        kind: SourceKind::Transform,
        transform: infallible!(|n, v, _| stats::count(n, v)),
    },
    Fix {
        name: "StatsRenameFix",
        nodes: &[Node::Stats, Node::Objective],
        kind: SourceKind::Transform,
        transform: infallible!(stats::rename),
    },
    Fix {
        name: "StonecutterRecipeRenameFix",
        nodes: &[Node::Recipe, Node::Advancements],
        kind: SourceKind::RenameTable,
        transform: infallible!(|n, v, _| if n == Node::Recipe {
            v.edit_string(|id| lookup(&namespaced(id), tables::STONECUTTER_RECIPES).into());
        } else {
            v.rewrite_keys(|id| lookup(id, tables::STONECUTTER_ADVANCEMENTS).into());
        }),
    },
    Fix {
        name: "StriderGravityFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::strider(v)),
    },
    Fix {
        name: "StructureReferenceCountFix",
        nodes: &[Node::StructureFeature],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v.update("references", |r| *r =
            D::Int(r.as_i32().unwrap_or(1).max(1)))),
    },
    Fix {
        name: "StructureSettingsFlattenFix",
        nodes: &[Node::WorldGenSettings],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| worldgen::flatten_structures(v)),
    },
    Fix {
        name: "StructuresBecomeConfiguredFix",
        nodes: &[Node::Chunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::configured_structures(v)),
    },
    Fix {
        name: "SwingAnimationComponentSplitFix",
        nodes: &[Node::DataComponents],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::swing(v)),
    },
    Fix {
        name: "TextComponentHoverAndClickEventFix",
        nodes: &[Node::TextComponent],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::events(v)),
    },
    Fix {
        name: "TextComponentStringifiedFlagsFix",
        nodes: &[Node::TextComponent],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::flags(v)),
    },
    Fix {
        name: "ThrownPotionSplitFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::thrown_potion(v)),
    },
    Fix {
        name: "TippedArrowPotionToItemFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::tipped_arrow(v)),
    },
    Fix {
        name: "TooltipDisplayComponentFix",
        nodes: &[Node::DataComponents],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::tooltip(v)),
    },
    Fix {
        name: "TrappedChestBlockEntityFix",
        nodes: &[Node::Chunk],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::trapped_chest(v)),
    },
    Fix {
        name: "TrialSpawnerConfigFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::trial_config(v)),
    },
    Fix {
        name: "TrialSpawnerConfigInRegistryFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::trial_registry(v)),
    },
    Fix {
        name: "TridentAnimationFix",
        nodes: &[Node::DataComponents],
        kind: SourceKind::Transform,
        transform: infallible!(
            |_, v, _| v.update("minecraft:consumable", |consumable| consumable.update(
                "animation",
                |a| {
                    if a.as_str() == Some("spear") {
                        *a = "trident".into();
                    }
                }
            ))
        ),
    },
    Fix {
        name: "UnfilledBuriedTreasureMapFix",
        nodes: &[Node::ItemStack],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::buried_map(v)),
    },
    Fix {
        name: "UnflattenTextComponentFix",
        nodes: &[Node::TextComponent],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::unflatten(v)),
    },
    Fix {
        name: "VariantRenameFix",
        nodes: &[Node::Entity, Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| entities::variant(v, o)),
    },
    Fix {
        name: "VillagerDataFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, o| entities::villager_data(v, o)),
    },
    Fix {
        name: "VillagerFollowRangeFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::villager_range(v)),
    },
    Fix {
        name: "VillagerRebuildLevelAndXpFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::villager_level(v)),
    },
    Fix {
        name: "VillagerSetCanPickUpLootFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| if v.string("id") == "Villager" {
            v.set("CanPickUpLoot", true.into());
        }),
    },
    Fix {
        name: "VillagerSetVillagerDataFinalized",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| if v.id_is("minecraft:villager") {
            v.set("VillagerDataFinalized", true.into());
        }),
    },
    Fix {
        name: "VillagerTradeFix",
        nodes: &[Node::VillagerTrade],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::villager_trade(v)),
    },
    Fix {
        name: "WallPropertyFix",
        nodes: &[Node::BlockState],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| blocks::wall(v)),
    },
    Fix {
        name: "WeaponSmithChestLootTableFix",
        nodes: &[Node::BlockEntity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| if v.id_is("minecraft:chest")
            && v.string("LootTable") == "minecraft:chests/village_blacksmith"
        {
            v.set(
                "LootTable",
                "minecraft:chests/village/village_weaponsmith".into(),
            );
        }),
    },
    Fix {
        name: "WorldBorderWarningTimeFix",
        nodes: &[Node::SavedDataWorldBorder],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| v
            .update("data", |data| data.update("warning_time", |t| *t =
                D::Int(t.as_i32().unwrap_or(15).wrapping_mul(20))))),
    },
    Fix {
        name: "WorldGenSettingsDisallowOldCustomWorldsFix",
        nodes: &[Node::WorldGenSettings],
        kind: SourceKind::Transform,
        transform: |_, v, _| worldgen::disallow_custom(v),
    },
    Fix {
        name: "WorldGenSettingsFix",
        nodes: &[Node::WorldGenSettings],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| worldgen::settings(v)),
    },
    Fix {
        name: "WorldGenSettingsHeightAndBiomeFix",
        nodes: &[Node::WorldGenSettings],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| worldgen::height_and_biome(v)),
    },
    Fix {
        name: "WorldSpawnDataFix",
        nodes: &[Node::Level],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| worldgen::spawn(v)),
    },
    Fix {
        name: "WriteAndReadFix",
        nodes: &[],
        kind: SourceKind::SchemaTransition,
        transform: round_trip,
    },
    Fix {
        name: "WrittenBookPagesStrictJsonFix",
        nodes: &[Node::ItemStack],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| text::book_strict(v)),
    },
    Fix {
        name: "ZombieVillagerRebuildXpFix",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| entities::zombie_xp(v)),
    },
    Fix {
        name: "ZombieVillagerSetVillagerDataFinalized",
        nodes: &[Node::Entity],
        kind: SourceKind::Transform,
        transform: infallible!(|_, v, _| if v.id_is("minecraft:zombie_villager") {
            v.set("VillagerDataFinalized", true.into());
        }),
    },
    Fix {
        name: "package-info",
        nodes: &[Node::Package],
        kind: SourceKind::PackageMetadata,
        transform: infallible!(|_, _, _| {}),
    },
];
