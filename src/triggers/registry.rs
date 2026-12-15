use super::{
    combat::{
        EntityHurtPlayerTrigger, Hurt, KilledByArrowTrigger, KilledTrigger,
        PlayerHurtEntityTrigger, SpearMobsTrigger,
    },
    entities::{
        BredAnimalsTrigger, ChanneledLightningTrigger, CuredZombieVillagerTrigger,
        EffectsChangedTrigger, FishingCatch, FishingRodHookedTrigger, LightningStrikeTrigger,
        PickedUpItemTrigger, PlayerInteractTrigger, SummonedEntityTrigger, TameAnimalTrigger,
        TradeTrigger,
    },
    id, invalid,
    items::{
        BrewedPotionTrigger, ConsumeItemTrigger, EnchantedItemTrigger, FilledBucketTrigger,
        InventoryChange, InventoryChangeTrigger, ItemDurabilityTrigger, LootTableTrigger,
        RecipeCraftedTrigger, RecipeUnlockedTrigger, ShotCrossbowTrigger, UsedTotemTrigger,
        UsingItemTrigger,
    },
    loot::LootCondition,
    object,
    simple::{PlayerTrigger, StartRidingTrigger, TriggerContext},
    world::{
        AnyBlockInteractionTrigger, BeeNestDestroyedTrigger, ChangeDimensionTrigger,
        ConstructBeaconTrigger, DefaultBlockInteractionTrigger, DistanceTrigger, EnterBlockTrigger,
        FallAfterExplosionTrigger, ItemUsedOnLocationTrigger, LevitationTrigger,
        SlideDownBlockTrigger, TargetBlockTrigger, UsedEnderEyeTrigger,
    },
};
use crate::{
    components::{ComponentValueCodec, DataComponentGetter},
    predicates::{
        damage::DamageSourceView,
        entity::EntityView,
        item::ItemView,
        world::{BlockPos, Position},
    },
    registry::BlockState,
};
use serde_json::{Map, Value};
use std::{fmt, io, str::FromStr, sync::Arc};

/// Condition codec and common player test for a registered trigger type.
pub trait CriterionTrigger: Sized {
    fn from_json(conditions: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self>;
    fn player(&self) -> Option<&LootCondition>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ImpossibleTrigger;

impl CriterionTrigger for ImpossibleTrigger {
    fn from_json(conditions: &Value, _codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        object(conditions)?;
        Ok(Self)
    }

    fn player(&self) -> Option<&LootCondition> {
        None
    }
}

/// Built-in Canvas trigger types.
pub struct CriteriaTriggers;

// Keep IDs, condition schemas and event payloads in one registration table.
// Several IDs share a schema but have separate listeners and event variants.
macro_rules! registry {
    ($($name:ident => $id:literal, $conditions:ty $( { $($arg:ident: $payload:ty),+ $(,)? } )?;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum TriggerId {
            Impossible,
            $($name,)*
        }

        impl TriggerId {
            pub const ALL: &'static [Self] = &[Self::Impossible, $(Self::$name,)*];

            pub const fn as_str(self) -> &'static str {
                match self {
                    Self::Impossible => "minecraft:impossible",
                    $(Self::$name => concat!("minecraft:", $id),)*
                }
            }
        }

        impl FromStr for TriggerId {
            type Err = io::Error;

            fn from_str(raw: &str) -> io::Result<Self> {
                match raw.strip_prefix("minecraft:").unwrap_or(raw) {
                    "impossible" => Ok(Self::Impossible),
                    $($id => Ok(Self::$name),)*
                    _ => Err(invalid(format!("unknown criterion trigger {raw}"))),
                }
            }
        }

        impl fmt::Display for TriggerId {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        /// A registry key paired with its decoded conditions.
        #[derive(Clone, Debug)]
        pub enum Criterion {
            Impossible(ImpossibleTrigger),
            $($name(Arc<$conditions>),)*
        }

        impl Criterion {
            pub const fn id(&self) -> TriggerId {
                match self {
                    Self::Impossible(_) => TriggerId::Impossible,
                    $(Self::$name(_) => TriggerId::$name,)*
                }
            }

            pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
                let fields = object(value)?;
                let trigger = fields.get("trigger").ok_or_else(|| invalid("missing trigger"))?;
                let empty = Value::Object(Map::new());
                let conditions = fields.get("conditions").filter(|value| !value.is_null()).unwrap_or(&empty);
                CriteriaTriggers::decode(id(trigger)?.parse()?, conditions, codecs)
            }
        }

        /// Typed event data read on the owning player region's tick.
        pub enum TriggerEvent<'a> {
            $($name $( { $($arg: $payload),+ } )?,)*
        }

        impl TriggerEvent<'_> {
            pub const fn id(&self) -> TriggerId {
                match self {
                    $(Self::$name $( { $($arg: _,)+ } )? => TriggerId::$name,)*
                }
            }
        }

        impl CriteriaTriggers {
            pub fn decode(trigger: TriggerId, conditions: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Criterion> {
                Ok(match trigger {
                    TriggerId::Impossible => Criterion::Impossible(ImpossibleTrigger::from_json(conditions, codecs)?),
                    $(TriggerId::$name => Criterion::$name(Arc::new(<$conditions>::from_json(conditions, codecs)?)),)*
                })
            }

            pub fn matches(criterion: &Criterion, context: &TriggerContext<'_>, event: &TriggerEvent<'_>) -> bool {
                if context.disabled {
                    return false;
                }
                match (criterion, event) {
                    $((Criterion::$name(instance), TriggerEvent::$name $( { $($arg),+ } )?) => {
                        instance.matches(context $(, $(*$arg),+)?)
                            && instance.player().is_none_or(|player| {
                                player.matches(&super::loot::LootContext::for_entity(context, Some(context.player)), context.loot)
                            })
                    },)*
                    _ => false,
                }
            }
        }
    };
}

registry! {
    PlayerKilledEntity => "player_killed_entity", KilledTrigger { entity: &'a dyn EntityView, source: &'a DamageSourceView<'a> };
    EntityKilledPlayer => "entity_killed_player", KilledTrigger { entity: &'a dyn EntityView, source: &'a DamageSourceView<'a> };
    EnterBlock => "enter_block", EnterBlockTrigger { state: &'a BlockState };
    InventoryChanged => "inventory_changed", InventoryChangeTrigger { change: InventoryChange<'a> };
    RecipeUnlocked => "recipe_unlocked", RecipeUnlockedTrigger { recipe: &'a str };
    PlayerHurtEntity => "player_hurt_entity", PlayerHurtEntityTrigger { victim: &'a dyn EntityView, hurt: &'a Hurt<'a> };
    EntityHurtPlayer => "entity_hurt_player", EntityHurtPlayerTrigger { hurt: &'a Hurt<'a> };
    EnchantedItem => "enchanted_item", EnchantedItemTrigger { item: ItemView<'a>, levels: i32 };
    FilledBucket => "filled_bucket", FilledBucketTrigger { item: ItemView<'a> };
    BrewedPotion => "brewed_potion", BrewedPotionTrigger { potion: &'a dyn DataComponentGetter };
    ConstructBeacon => "construct_beacon", ConstructBeaconTrigger { levels: i32 };
    UsedEnderEye => "used_ender_eye", UsedEnderEyeTrigger { feature: BlockPos };
    SummonedEntity => "summoned_entity", SummonedEntityTrigger { entity: &'a dyn EntityView };
    BredAnimals => "bred_animals", BredAnimalsTrigger { parent: &'a dyn EntityView, partner: &'a dyn EntityView, child: Option<&'a dyn EntityView> };
    Location => "location", PlayerTrigger;
    SleptInBed => "slept_in_bed", PlayerTrigger;
    CuredZombieVillager => "cured_zombie_villager", CuredZombieVillagerTrigger { zombie: &'a dyn EntityView, villager: &'a dyn EntityView };
    VillagerTrade => "villager_trade", TradeTrigger { villager: &'a dyn EntityView, item: ItemView<'a> };
    ItemDurabilityChanged => "item_durability_changed", ItemDurabilityTrigger { item: ItemView<'a>, new_damage: i32 };
    Levitation => "levitation", LevitationTrigger { start: Position, duration: i32 };
    ChangedDimension => "changed_dimension", ChangeDimensionTrigger { from: &'a str, to: &'a str };
    Tick => "tick", PlayerTrigger;
    TameAnimal => "tame_animal", TameAnimalTrigger { entity: &'a dyn EntityView };
    PlacedBlock => "placed_block", ItemUsedOnLocationTrigger { pos: BlockPos, tool: ItemView<'a> };
    ConsumeItem => "consume_item", ConsumeItemTrigger { item: ItemView<'a> };
    EffectsChanged => "effects_changed", EffectsChangedTrigger { source: Option<&'a dyn EntityView> };
    UsedTotem => "used_totem", UsedTotemTrigger { item: ItemView<'a> };
    NetherTravel => "nether_travel", DistanceTrigger { start: Position };
    FishingRodHooked => "fishing_rod_hooked", FishingRodHookedTrigger { rod: ItemView<'a>, catch: FishingCatch<'a> };
    ChanneledLightning => "channeled_lightning", ChanneledLightningTrigger { victims: &'a [&'a dyn EntityView] };
    ShotCrossbow => "shot_crossbow", ShotCrossbowTrigger { item: ItemView<'a> };
    SpearMobs => "spear_mobs", SpearMobsTrigger { count: i32 };
    KilledByArrow => "killed_by_arrow", KilledByArrowTrigger { victims: &'a [&'a dyn EntityView], weapon: Option<ItemView<'a>> };
    HeroOfTheVillage => "hero_of_the_village", PlayerTrigger;
    VoluntaryExile => "voluntary_exile", PlayerTrigger;
    SlideDownBlock => "slide_down_block", SlideDownBlockTrigger { state: &'a BlockState };
    BeeNestDestroyed => "bee_nest_destroyed", BeeNestDestroyedTrigger { state: &'a BlockState, item: ItemView<'a>, bees: i32 };
    TargetHit => "target_hit", TargetBlockTrigger { projectile: &'a dyn EntityView, hit: Position, strength: i32 };
    ItemUsedOnBlock => "item_used_on_block", ItemUsedOnLocationTrigger { pos: BlockPos, tool: ItemView<'a> };
    DefaultBlockUse => "default_block_use", DefaultBlockInteractionTrigger { pos: BlockPos };
    AnyBlockUse => "any_block_use", AnyBlockInteractionTrigger { pos: BlockPos, tool: ItemView<'a> };
    PlayerGeneratesContainerLoot => "player_generates_container_loot", LootTableTrigger { table: &'a str };
    ThrownItemPickedUpByEntity => "thrown_item_picked_up_by_entity", PickedUpItemTrigger { item: ItemView<'a>, entity: Option<&'a dyn EntityView> };
    ThrownItemPickedUpByPlayer => "thrown_item_picked_up_by_player", PickedUpItemTrigger { item: ItemView<'a>, entity: Option<&'a dyn EntityView> };
    PlayerInteractedWithEntity => "player_interacted_with_entity", PlayerInteractTrigger { item: ItemView<'a>, entity: &'a dyn EntityView };
    PlayerShearedEquipment => "player_sheared_equipment", PlayerInteractTrigger { item: ItemView<'a>, entity: &'a dyn EntityView };
    StartedRiding => "started_riding", StartRidingTrigger;
    LightningStrike => "lightning_strike", LightningStrikeTrigger { lightning: &'a dyn EntityView, bystanders: &'a [&'a dyn EntityView] };
    UsingItem => "using_item", UsingItemTrigger { item: ItemView<'a> };
    FallFromHeight => "fall_from_height", DistanceTrigger { start: Position };
    RideEntityInLava => "ride_entity_in_lava", DistanceTrigger { start: Position };
    KillMobNearSculkCatalyst => "kill_mob_near_sculk_catalyst", KilledTrigger { entity: &'a dyn EntityView, source: &'a DamageSourceView<'a> };
    AllayDropItemOnBlock => "allay_drop_item_on_block", ItemUsedOnLocationTrigger { pos: BlockPos, tool: ItemView<'a> };
    AvoidVibration => "avoid_vibration", PlayerTrigger;
    RecipeCrafted => "recipe_crafted", RecipeCraftedTrigger { recipe: &'a str, used: &'a [ItemView<'a>] };
    CrafterRecipeCrafted => "crafter_recipe_crafted", RecipeCraftedTrigger { recipe: &'a str, used: &'a [ItemView<'a>] };
    FallAfterExplosion => "fall_after_explosion", FallAfterExplosionTrigger { start: Position, cause: Option<&'a dyn EntityView> };
}
