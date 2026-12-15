use super::{Dynamic, attributes, blocks, chunks, entities, misc, state};

/// A schema node accepted by a data fix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Node {
    Advancements,
    Biome,
    BlockEntity,
    BlockName,
    BlockState,
    Chunk,
    Components,
    DebugProfile,
    Entity,
    Hotbar,
    ItemName,
    ItemStack,
    Level,
    MapData,
    Player,
    PoiChunk,
    Structure,
    Tickets,
    VillagerTrade,
    WorldGenSettings,
}

pub type FieldGenerator = fn(&Dynamic) -> Dynamic;
pub type RecordTransform = fn(Vec<Dynamic>) -> Vec<Dynamic>;
pub type ComponentTransform = fn(Dynamic) -> Option<Dynamic>;

/// Constructor parameters for fix classes that are shared across versions or schema choices.
#[derive(Clone, Copy, Default)]
pub struct FixOptions<'a> {
    /// Named choice, advancement ID, or entity filter for the selected fix.
    pub choice: Option<&'a str>,
    pub field: Option<&'a str>,
    pub new_field: Option<&'a str>,
    pub path: &'a [&'a str],
    /// Old-to-new names for configurable key, ID, and field migrations.
    pub renames: &'a [(&'a str, &'a str)],
    pub flag: Option<bool>,
    /// Output schema choices for `AddNewChoices`.
    pub valid_choices: Option<&'a [&'a str]>,
    pub uuid_source: Option<UuidSource>,
    pub field_generator: Option<FieldGenerator>,
    /// Record-list transformation for `AbstractPoiSectionFix`.
    pub records: Option<RecordTransform>,
    /// Component transformation for `DataComponentRemainderFix`. Returning `None` removes the component.
    pub component: Option<ComponentTransform>,
    pub base_value: Option<fn(f64) -> f64>,
    pub old_component_format: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UuidSource {
    String,
    MostLeast,
    NestedMostLeast,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FixError {
    UnknownFix(String),
    MissingOption(&'static str),
    UnknownChoice(String),
    WrongNode { fix: &'static str, node: Node },
}

impl std::fmt::Display for FixError {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownFix(name) => write!(fmt, "unknown data fix {name}"),
            Self::MissingOption(option) => write!(fmt, "missing fix option {option}"),
            Self::UnknownChoice(id) => write!(fmt, "unknown schema choice {id}"),
            Self::WrongNode { fix, node } => write!(fmt, "{fix} does not accept {node:?}"),
        }
    }
}

impl std::error::Error for FixError {}

pub trait DataFix {
    fn name(&self) -> &'static str;
    fn nodes(&self) -> &'static [Node];
    fn apply_to(
        &self,
        node: Node,
        input: &mut Dynamic,
        options: &FixOptions<'_>,
    ) -> Result<(), FixError>;
}

type Transform = fn(Node, &mut Dynamic, &FixOptions<'_>) -> Result<(), FixError>;

pub struct Fix {
    name: &'static str,
    nodes: &'static [Node],
    transform: Transform,
}

impl DataFix for Fix {
    fn name(&self) -> &'static str {
        self.name
    }
    fn nodes(&self) -> &'static [Node] {
        self.nodes
    }
    fn apply_to(
        &self,
        node: Node,
        input: &mut Dynamic,
        options: &FixOptions<'_>,
    ) -> Result<(), FixError> {
        if !self.nodes.contains(&node) {
            return Err(FixError::WrongNode {
                fix: self.name,
                node,
            });
        }
        (self.transform)(node, input, options)
    }
}

pub struct Registry;

impl Registry {
    pub fn get(name: &str) -> Option<&'static Fix> {
        FIXES
            .binary_search_by_key(&name, |fix| fix.name)
            .ok()
            .and_then(|index| FIXES.get(index))
    }

    pub fn apply(
        name: &str,
        node: Node,
        input: &mut Dynamic,
        options: &FixOptions<'_>,
    ) -> Result<(), FixError> {
        Self::get(name)
            .ok_or_else(|| FixError::UnknownFix(name.into()))?
            .apply_to(node, input, options)
    }
}

macro_rules! fixes {
    ($($name:ident [$($node:ident),+] => $module:ident::$function:ident $([$($arg:ident),*])?;)*) => {
        pub static FIXES: &[Fix] = &[$(
            Fix {
                name: stringify!($name),
                nodes: &[$(Node::$node),+],
                transform: |node, input, options| {
                    let _ = (node, options);
                    fixes!(@call $module::$function, node, input, options $(; $($arg),*)?)
                },
            },
        )*];
    };
    (@call $module:ident::$function:ident, $node:ident, $input:ident, $options:ident) => {{
        $module::$function($input);
        Ok(())
    }};
    (@call $module:ident::$function:ident, $node:ident, $input:ident, $options:ident; options) => {
        $module::$function($input, $options)
    };
    (@call $module:ident::$function:ident, $node:ident, $input:ident, $options:ident; node) => {{
        $module::$function($node, $input);
        Ok(())
    }};
    (@call $module:ident::$function:ident, $node:ident, $input:ident, $options:ident; node, options) => {
        $module::$function($node, $input, $options)
    };
}

fixes! {
    AbstractArrowPickupFix [Entity] => entities::arrow_pickup;
    AbstractPoiSectionFix [PoiChunk] => misc::poi [options];
    AbstractUUIDFix [Entity, BlockEntity, Player, ItemStack, Level] => misc::uuid [options];
    AddFieldFix [Player, Entity, Level, WorldGenSettings, BlockEntity, ItemStack, Chunk, Components] => misc::add_field [options];
    AddFlagIfNotPresentFix [WorldGenSettings, Level, Entity, Player, Chunk, BlockEntity, ItemStack, Components] => misc::add_flag [options];
    AddNewChoices [Entity, BlockEntity] => misc::choices [options];
    AdvancementsFix [Advancements] => misc::advancements;
    AdvancementsRenameFix [Advancements] => misc::advancement_rename [options];
    AreaEffectCloudDurationScaleFix [Entity] => entities::cloud_duration;
    AreaEffectCloudPotionFix [Entity] => entities::cloud_potion;
    AttributeIdPrefixFix [Entity, Player, Components] => attributes::prefix [node];
    AttributeModifierIdFix [Entity, Player, ItemStack] => attributes::modifier_ids [node];
    AttributesRenameFix [Entity, Player, Components] => attributes::rename [node, options];
    AttributesRenameLegacy [Entity, Player, ItemStack] => attributes::rename_legacy [node, options];
    BannerEntityCustomNameToOverrideComponentFix [BlockEntity] => blocks::ominous_banner;
    BannerPatternFormatFix [BlockEntity] => blocks::banner_patterns;
    BedItemColorFix [ItemStack] => blocks::bed_item;
    BeehiveFieldRenameFix [BlockEntity] => blocks::beehive;
    BiomeFix [Biome] => misc::biomes;
    BitStorageAlignFix [Chunk] => chunks::align;
    BlendingDataFix [Chunk] => chunks::blending;
    BlendingDataNoValueHeightFix [Chunk] => chunks::blending_heights;
    BlendingDataRemoveFromNetherEndFix [Chunk] => chunks::blending_dimension;
    BlockEntityBannerColorFix [BlockEntity] => blocks::banner_color;
    BlockEntityBlockStateFix [BlockEntity] => blocks::piston_state;
    BlockEntityCustomNameToComponentFix [BlockEntity] => blocks::custom_name;
    BlockEntityFurnaceBurnTimeFix [BlockEntity] => blocks::furnace [options];
    BlockEntityIdFix [BlockEntity, ItemStack] => blocks::block_entity_id [node];
    BlockEntityJukeboxFix [BlockEntity] => blocks::jukebox;
    BlockEntityKeepPacked [BlockEntity] => blocks::keep_packed;
    BlockEntityRenameFix [BlockEntity] => blocks::block_entity_rename [options];
    BlockEntityShulkerBoxColorFix [BlockEntity] => blocks::shulker_color;
    BlockEntitySignDoubleSidedEditableTextFix [BlockEntity] => blocks::double_sign [options];
    BlockEntityUUIDFix [BlockEntity] => blocks::block_uuid;
    BlockNameFlatteningFix [BlockName] => blocks::block_name;
    BlockPosFormatAndRenamesFix [Entity, BlockEntity, ItemStack, MapData] => blocks::positions [node];
    BlockStateData [BlockState, BlockName] => blocks::state_data [node];
    BlockStateFieldNamesFix [BlockState] => blocks::state_fields;
    BlockStateStructureTemplateFix [BlockState] => state::upgrade_tag;
    BoatSplitFix [Entity] => entities::boat;
    CatTypeFix [Entity] => entities::cat_type;
    CauldronRenameFix [BlockState] => blocks::cauldron;
    CavesAndCliffsRenames [Biome] => misc::cliffs;
    ChestedHorsesInventoryZeroIndexingFix [Entity] => entities::horse_inventory;
    ChunkBedBlockEntityInjecterFix [Chunk] => chunks::beds;
    ChunkBiomeFix [Chunk] => chunks::biomes;
    ChunkDeleteIgnoredLightDataFix [Chunk] => chunks::delete_ignored_light;
    ChunkDeleteLightFix [Chunk] => chunks::delete_light;
    ChunkHeightAndBiomeFix [Chunk] => chunks::height_and_biome;
    ChunkLightRemoveFix [Chunk] => chunks::remove_light;
    ChunkPalettedStorageFix [Chunk] => chunks::paletted_storage;
    ChunkProtoTickListFix [Chunk] => chunks::proto_tick_list;
    ChunkRenamesFix [Chunk] => chunks::rename;
    ChunkStatusFix [Chunk] => chunks::status;
    ChunkStatusFix2 [Chunk] => chunks::status2;
    ChunkStructuresTemplateRenameFix [Structure] => chunks::structure_templates;
    ChunkTicketUnpackPosFix [Tickets] => chunks::tickets;
    ChunkToProtochunkFix [Chunk] => chunks::to_protochunk;
    ColorlessShulkerEntityFix [Entity] => entities::shulker;
    ContainerBlockEntityLockPredicateFix [BlockEntity] => blocks::lock;
    CopperGolemWeatherStateFix [Entity] => entities::copper_weather;
    CriteriaRenameFix [Advancements] => misc::criteria [options];
    CustomModelDataExpandFix [Components] => misc::custom_model;
    DataComponentRemainderFix [Components] => misc::component [options];
    DayTimeToClockFix [Level] => misc::clock;
    DebugProfileLookingAtSplitFix [DebugProfile] => misc::looking_at;
    DebugProfileOverlayReferenceFix [DebugProfile] => misc::overlay;
    DebugProfileRenameEntryFix [DebugProfile] => misc::debug_rename [options];
    DecoratedPotFieldRenameFix [BlockEntity] => blocks::pot_fields;
    DropChancesFormatFix [Entity] => entities::drop_chances;
    DropInvalidSignDataFix [BlockEntity] => blocks::clean_sign [options];
    DyeItemRenameFix [ItemName, ItemStack] => misc::dye [node];
    EffectDurationFix [Entity, Player, ItemStack] => entities::effects [node];
    EmptyItemInHotbarFix [Hotbar] => entities::empty_hotbar;
    EmptyItemInVillagerTradeFix [VillagerTrade] => entities::empty_trade;
    EntityArmorStandSilentFix [Entity] => entities::silent;
    EntityAttributeBaseValueFix [Entity] => attributes::base_value [options];
    EntityBlockStateFix [Entity] => entities::block_state;
    EntityBrushableBlockFieldsRenameFix [BlockEntity] => blocks::brushable;
    EntityCatSplitFix [Entity] => entities::cat_split;
    EntityCodSalmonFix [Entity, ItemName, ItemStack] => entities::cod_salmon [node];
    EntityCustomNameToComponentFix [Entity] => entities::custom_name;
    EntityElderGuardianSplitFix [Entity] => entities::guardian;
    EntityEquipmentToArmorAndHandFix [Entity] => entities::equipment;
    EntityFallDistanceFloatToDoubleFix [Entity, Player] => entities::fall_distance;
    EntityFieldsRenameFix [Entity] => entities::fields [options];
    EntityGoatMissingStateFix [Entity] => entities::goat;
    EntityHealthFix [Entity] => entities::health;
    EntityHorseSaddleFix [Entity] => entities::saddle;
    EntityHorseSplitFix [Entity] => entities::horse_split;
    EntityIdFix [Entity, ItemStack] => entities::entity_id [node];
    EntityItemFrameDirectionFix [Entity] => entities::frame_direction;
    EntityMinecartIdentifiersFix [Entity] => entities::minecart;
    EntityPaintingItemFrameDirectionFix [Entity] => entities::painting_direction;
}
