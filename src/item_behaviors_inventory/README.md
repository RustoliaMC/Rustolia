# Canvas 26.3 item and inventory rules

The standalone root is `mod.rs`. To run its tests from the repository root:

```sh
rustc --edition 2024 --test src/item_behaviors_inventory/mod.rs -o /tmp/item-inventory-tests
/tmp/item-inventory-tests
```

The built-in registry tables come from bootstrapping the Canvas sources pinned
at `0cb80d2c` with the bundled Minecraft 26.3 data. The item table holds
protocol IDs by row, default components, block aliases, and the patches
applied by `Item::default_instance`. The creative table preserves display and
search order, with the operator category filtered by permissions. Component
patch values use compact codec JSON with object keys in sorted order.

World interactions take the relevant world state and expose mutations through
callbacks or spawn data. The caller supplies entity insertion, random samples,
enchantment adjustments, event handling, and inventory synchronization.

## Canvas source map

Paths are relative to `net.minecraft.world`.

| Java source | Rust implementation |
| --- | --- |
| `inventory/AbstractCraftingMenu.java` | [`inventory.rs`](inventory.rs) |
| `inventory/ArmorSlot.java` | [`inventory.rs`](inventory.rs) |
| `inventory/ContainerLevelAccess.java` | [`inventory.rs`](inventory.rs) |
| `inventory/ContainerListener.java` | [`inventory.rs`](inventory.rs) |
| `inventory/CraftingContainer.java` | [`inventory.rs`](inventory.rs) |
| `inventory/ItemCombinerMenuSlotDefinition.java` | [`inventory.rs`](inventory.rs) |
| `inventory/MenuConstructor.java` | [`inventory.rs`](inventory.rs) |
| `inventory/RecipeBookType.java` | [`inventory.rs`](inventory.rs) |
| `inventory/RecipeCraftingHolder.java` | [`inventory.rs`](inventory.rs) |
| `inventory/ShulkerBoxSlot.java` | [`inventory.rs`](inventory.rs) |
| `inventory/SimpleContainerData.java` | [`inventory.rs`](inventory.rs) |
| `inventory/StackedContentsCompatible.java` | [`inventory.rs`](inventory.rs) |
| `inventory/TransientCraftingContainer.java` | [`inventory.rs`](inventory.rs) |
| `inventory/package-info.java` | [`mod.rs`](mod.rs) |
| `inventory/tooltip/BundleTooltip.java` | [`inventory.rs`](inventory.rs) |
| `inventory/tooltip/TooltipComponent.java` | [`inventory.rs`](inventory.rs) |
| `inventory/tooltip/package-info.java` | [`mod.rs`](mod.rs) |
| `item/AdventureModePredicate.java` | [`item.rs`](item.rs) |
| `item/AirItem.java` | [`registry.rs`](registry.rs) |
| `item/ArrayItemProvider.java` | [`item.rs`](item.rs) |
| `item/ArrowItem.java` | [`projectile.rs`](projectile.rs) |
| `item/BannerItem.java` | [`use_on.rs`](use_on.rs) |
| `item/BoatItem.java` | [`use_on.rs`](use_on.rs) |
| `item/BottleItem.java` | [`use_on.rs`](use_on.rs) |
| `item/BowItem.java` | [`projectile.rs`](projectile.rs) |
| `item/CompassItem.java` | [`use_on.rs`](use_on.rs) |
| `item/CreativeModeTab.java` | [`creative.rs`](creative.rs) |
| `item/CreativeModeTabs.java` | [`creative.rs`](creative.rs), [`creative.tsv`](creative.tsv) |
| `item/CrossbowItem.java` | [`projectile.rs`](projectile.rs) |
| `item/DebugStickItem.java` | [`use_on.rs`](use_on.rs) |
| `item/DiscFragmentItem.java` | [`use_on.rs`](use_on.rs) |
| `item/DispensibleContainerItem.java` | [`use_on.rs`](use_on.rs) |
| `item/DoubleHighBlockItem.java` | [`use_on.rs`](use_on.rs) |
| `item/DyeColor.java` | [`materials.rs`](materials.rs) |
| `item/DyeItem.java` | [`use_on.rs`](use_on.rs) |
| `item/EggItem.java` | [`projectile.rs`](projectile.rs) |
| `item/EmptyMapItem.java` | [`use_on.rs`](use_on.rs) |
| `item/EndCrystalItem.java` | [`use_on.rs`](use_on.rs) |
| `item/EnderEyeItem.java` | [`use_on.rs`](use_on.rs) |
| `item/EnderpearlItem.java` | [`projectile.rs`](projectile.rs) |
| `item/ExperienceBottleItem.java` | [`projectile.rs`](projectile.rs) |
| `item/FireChargeItem.java` | [`use_on.rs`](use_on.rs), [`projectile.rs`](projectile.rs) |
| `item/FireworkRocketItem.java` | [`use_on.rs`](use_on.rs), [`projectile.rs`](projectile.rs) |
| `item/FishingRodItem.java` | [`use_on.rs`](use_on.rs) |
| `item/FlintAndSteelItem.java` | [`use_on.rs`](use_on.rs) |
| `item/FoodOnAStickItem.java` | [`use_on.rs`](use_on.rs) |
| `item/GameMasterBlockItem.java` | [`use_on.rs`](use_on.rs) |
| `item/GlowInkSacItem.java` | [`use_on.rs`](use_on.rs) |
| `item/HangingSignItem.java` | [`use_on.rs`](use_on.rs) |
| `item/HoneycombItem.java` | [`use_on.rs`](use_on.rs) |
| `item/InkSacItem.java` | [`use_on.rs`](use_on.rs) |
| `item/Instrument.java` | [`materials.rs`](materials.rs) |
| `item/Item.java` | [`registry.rs`](registry.rs) |
| `item/ItemDisplayContext.java` | [`materials.rs`](materials.rs) |
| `item/ItemFrameItem.java` | [`use_on.rs`](use_on.rs) |
| `item/ItemInstance.java` | [`item.rs`](item.rs) |
| `item/ItemProvider.java` | [`item.rs`](item.rs) |
| `item/ItemStackLinkedSet.java` | [`item.rs`](item.rs) |
| `item/ItemStackTemplate.java` | [`item.rs`](item.rs) |
| `item/Items.java` | [`registry.rs`](registry.rs), [`item_ids.rs`](item_ids.rs), [`items.tsv`](items.tsv) |
| `item/LeadItem.java` | [`use_on.rs`](use_on.rs) |
| `item/LingeringPotionItem.java` | [`projectile.rs`](projectile.rs) |
| `item/MaceItem.java` | [`projectile.rs`](projectile.rs) |
| `item/MinecartItem.java` | [`use_on.rs`](use_on.rs) |
| `item/PlayerHeadItem.java` | [`use_on.rs`](use_on.rs) |
| `item/PotionItem.java` | [`use_on.rs`](use_on.rs) |
| `item/ProjectileItem.java` | [`projectile.rs`](projectile.rs) |
| `item/ProjectileWeaponItem.java` | [`projectile.rs`](projectile.rs) |
| `item/Rarity.java` | [`materials.rs`](materials.rs) |
| `item/ScaffoldingBlockItem.java` | [`use_on.rs`](use_on.rs) |
| `item/SignApplicator.java` | [`use_on.rs`](use_on.rs) |
| `item/SmithingTemplateItem.java` | [`use_on.rs`](use_on.rs) |
| `item/SnowballItem.java` | [`projectile.rs`](projectile.rs) |
| `item/SpectralArrowItem.java` | [`projectile.rs`](projectile.rs) |
| `item/SplashPotionItem.java` | [`projectile.rs`](projectile.rs) |
| `item/StandingAndWallBlockItem.java` | [`use_on.rs`](use_on.rs) |
| `item/SwingAnimationType.java` | [`materials.rs`](materials.rs) |
| `item/ThrowablePotionItem.java` | [`projectile.rs`](projectile.rs) |
| `item/TippedArrowItem.java` | [`projectile.rs`](projectile.rs) |
| `item/ToolMaterial.java` | [`materials.rs`](materials.rs) |
| `item/TooltipFlag.java` | [`materials.rs`](materials.rs) |
| `item/WindChargeItem.java` | [`projectile.rs`](projectile.rs) |
| `item/package-info.java` | [`mod.rs`](mod.rs) |
| `item/slot/CountingModifier.java` | [`slots.rs`](slots.rs) |
| `item/slot/SlotCollection.java` | [`slots.rs`](slots.rs) |
| `item/slot/SlotSelector.java` | [`slots.rs`](slots.rs) |
| `item/slot/TransformedSlotSource.java` | [`slots.rs`](slots.rs) |
| `item/slot/package-info.java` | [`mod.rs`](mod.rs) |
