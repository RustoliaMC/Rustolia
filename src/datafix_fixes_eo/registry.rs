use super::{
    DataFix, Dynamic, Options, Target, chunk, components, entity, item, level, mob_effect, text,
};
use Target::*;

type Rewrite = fn(Rule, Target, &mut Dynamic, &Options<'_>);

#[derive(Clone, Copy)]
pub struct Fix {
    rule: Rule,
    name: &'static str,
    targets: &'static [Target],
    rewrite: Rewrite,
}

impl DataFix for Fix {
    fn name(&self) -> &'static str {
        self.name
    }
    fn targets(&self) -> &'static [Target] {
        self.targets
    }
    fn apply_with(&self, target: Target, tag: &mut Dynamic, options: &Options<'_>) {
        if self.targets.contains(&target) {
            (self.rewrite)(self.rule, target, tag, options);
        }
    }
}

pub fn find(name: &str) -> Option<&'static Fix> {
    let name = name.strip_suffix(".java").unwrap_or(name);
    FIXES
        .binary_search_by_key(&name, |fix| fix.name)
        .ok()
        .map(|index| &FIXES[index])
}

macro_rules! fixes {
    ($($name:ident => $group:ident [$($target:ident),+];)+) => {
        #[derive(Clone, Copy)]
        pub(super) enum Rule { $($name),+ }

        /// The 94 inventory entries in lexical order.
        pub static FIXES: &[Fix] =
            &[$(Fix { rule: Rule::$name, name: stringify!($name), targets: &[$($target),+], rewrite: $group::apply }),+];
    };
}

fixes! {
    EntityPaintingMotiveFix => entity [Entity];
    EntityProjectileOwnerFix => entity [Entity];
    EntityPufferfishRenameFix => entity [Entity];
    EntityRavagerRenameFix => entity [Entity];
    EntityRedundantChanceTagsFix => entity [Entity];
    EntityRenameFix => entity [Entity];
    EntityRidingToPassengersFix => entity [EntityTree, Player];
    EntitySalmonSizeFix => entity [Entity];
    EntityShulkerColorFix => entity [Entity];
    EntityShulkerRotationFix => entity [Entity];
    EntitySkeletonSplitFix => entity [Entity];
    EntitySpawnerItemVariantComponentFix => item [ItemStack];
    EntityStringUuidFix => entity [Entity];
    EntityTheRenameningFix => entity [Entity];
    EntityTippedArrowFix => entity [Entity];
    EntityUUIDFix => entity [Entity];
    EntityVariantFix => entity [Entity];
    EntityWolfColorFix => entity [Entity];
    EntityZombieSplitFix => entity [Entity];
    EntityZombieVillagerTypeFix => entity [Entity];
    EntityZombifiedPiglinRenameFix => entity [Entity];
    EquipmentFormatFix => entity [Equipment];
    EquippableAssetRenameFix => components [DataComponents];
    ExplorerMapItemFix => item [ItemStack];
    FeatureFlagRemoveFix => level [LightweightLevel];
    FilteredBooksFix => item [ItemStack];
    FilteredSignsFix => chunk [BlockEntity];
    FireResistantToDamageResistantComponentFix => components [DataComponents];
    FixProjectileStoredItem => entity [Entity];
    FixWolfHealth => entity [Entity];
    FoodToConsumableFix => components [DataComponents];
    ForcePoiRebuild => chunk [PoiChunk];
    ForcedChunkToTicketFix => chunk [Tickets];
    FurnaceRecipeFix => chunk [BlockEntity];
    GameRuleRegistryFix => level [Level];
    GoatHornIdFix => item [ItemStack];
    GossipUUIDFix => entity [Entity];
    HeightmapRenamingFix => chunk [Chunk];
    HorseBodyArmorItemFix => entity [Entity];
    IglooMetadataRemovalFix => chunk [StructureFeature];
    InlineBlockPosFormatFix => entity [Entity, Player];
    InvalidBlockEntityLockFix => chunk [BlockEntity];
    InvalidLockComponentFix => components [DataComponents];
    ItemBannerColorFix => item [ItemStack];
    ItemCustomNameToComponentFix => item [ItemStack];
    ItemIdFix => item [ItemStack];
    ItemLoreFix => item [ItemStack];
    ItemPotionFix => item [ItemStack];
    ItemRenameFix => item [ItemName];
    ItemShulkerBoxColorFix => item [ItemStack];
    ItemSpawnEggFix => item [ItemStack];
    ItemStackComponentizationFix => item [ItemStack];
    ItemStackCustomNameToOverrideComponentFix => item [ItemStack];
    ItemStackEnchantmentNamesFix => item [ItemStack];
    ItemStackMapIdFix => item [ItemStack];
    ItemStackSpawnEggFix => item [ItemStack];
    ItemStackTagFix => item [ItemStack];
    ItemStackTagRemainderFix => item [ItemStack];
    ItemStackTheFlatteningFix => item [ItemStack];
    ItemStackUUIDFix => item [ItemStack];
    ItemWaterPotionFix => item [ItemStack];
    JigsawPropertiesFix => chunk [BlockEntity];
    JukeboxTicksSinceSongStartedFix => chunk [BlockEntity];
    LeavesFix => chunk [Chunk];
    LegacyAbstractBlockPropertyFix => chunk [BlockState];
    LegacyBlockPropertyRenameAndFix => chunk [BlockState];
    LegacyBlockRenameFix => chunk [BlockName, BlockState, FlatBlockState];
    LegacyDimensionIdFix => level [Player, MapData];
    LegacyDragonFightFix => level [Level];
    LegacyHoverEventFix => text [TextComponent];
    LegacyJigsawRotationFix => chunk [BlockState];
    LegacyWorldBorderFix => level [Level];
    LevelDatDifficultyFix => level [LightweightLevel];
    LevelDatToSavedDataPreparationFix => level [Level];
    LevelDataGeneratorOptionsFix => level [Level];
    LevelFlatGeneratorInfoFix => level [Level];
    LevelLegacyWorldGenSettingsFix => level [Level];
    LevelUUIDFix => level [Level];
    LockComponentPredicateFix => components [DataComponents];
    LodestoneCompassComponentFix => components [DataComponents];
    MapBannerBlockPosFormatFix => chunk [MapData];
    MapColorComponentRemovalFix => components [DataComponents];
    MapIdFix => chunk [MapIndex];
    MemoryExpiryDataFix => entity [Entity];
    MergeTerrainChunkStatusFix => chunk [Chunk];
    MissingDimensionFix => level [WorldGenSettings];
    MobEffectIdFix => mob_effect [BlockEntity, Entity, Player, ItemStack];
    MobSpawnerEntityIdentifiersFix => chunk [Spawner];
    NamedEntityConvertUncheckedFix => entity [Entity, BlockEntity, Other];
    NamedEntityFix => entity [Entity, BlockEntity, Other];
    NamedEntityWriteReadFix => entity [Entity, BlockEntity, Other];
    NamespacedTypeRenameFix => level [ItemName, BlockName, EntityName, Recipe, Biome, GameEventName, MultiNoiseBiomeSourceParameterList, Other];
    NewVillageFix => chunk [Chunk, StructureFeature];
    ObjectiveRenderTypeFix => chunk [Objective];
}
