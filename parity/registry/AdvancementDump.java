import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.mojang.serialization.DynamicOps;
import com.mojang.serialization.JsonOps;
import java.util.HashMap;
import java.util.Map;
import java.util.Optional;
import net.minecraft.advancements.predicates.BlockPredicate;
import net.minecraft.advancements.predicates.DamagePredicate;
import net.minecraft.advancements.predicates.DamageSourcePredicate;
import net.minecraft.advancements.predicates.ItemPredicate;
import net.minecraft.advancements.predicates.MinMaxBounds;
import net.minecraft.advancements.predicates.StatePropertiesPredicate;
import net.minecraft.advancements.predicates.TagPredicate;
import net.minecraft.core.component.DataComponentExactPredicate;
import net.minecraft.core.component.DataComponents;
import net.minecraft.tags.DamageTypeTags;
import net.minecraft.tags.EntityTypeTags;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.Items;
import net.minecraft.advancements.predicates.LocationPredicate;
import net.minecraft.advancements.predicates.entity.EntityPredicate;
import net.minecraft.advancements.predicates.entity.PlayerPredicate;
import net.minecraft.advancements.predicates.entity.EntityEquipmentPredicate;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.Registries;
import net.minecraft.core.registries.BuiltInRegistries;
import com.google.gson.JsonObject;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import net.minecraft.SharedConstants;
import net.minecraft.advancements.Advancement;
import net.minecraft.advancements.predicates.DataComponentMatchers;
import net.minecraft.advancements.triggers.*;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.protocol.game.ClientboundUpdateAdvancementsPacket.PositionedAdvancement;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import static org.mockito.Mockito.*;
import net.minecraft.server.ServerAdvancementManager;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.VaultBlock;

/** Keep registry-dependent display stacks, text and node placement in the server's own codec. */
public final class AdvancementDump {
    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var manager = new ServerAdvancementManager(access);
        var export = new JsonObject();
        export.addProperty("format", 8);
        export.addProperty("protocol", SharedConstants.getCurrentVersion().protocolVersion());
        export.addProperty("data_version", SharedConstants.getCurrentVersion().dataVersion().version());
        var definitions = new JsonArray();
        var events = new Events(access);
        var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        // Canvas invokes the item's sanitizer even for trusted advancement
        // icons. Resolve its server registry to this exact export snapshot.
        var server = mock(MinecraftServer.class, withSettings().stubOnly());
        when(server.registryAccess()).thenReturn(access);
        try (var facade = mockStatic(MinecraftServer.class)) {
            facade.when(MinecraftServer::getServer).thenReturn(server);
            for (var node : manager.tree().nodes()) {
                var a = node.advancement();
                var row = new JsonObject();
                row.addProperty("id", node.holder().id().toString());
                a.parent().ifPresent(parent -> row.addProperty("parent", parent.toString()));
                PositionedAdvancement.STREAM_CODEC.encode(buf, PositionedAdvancement.fromNode(node));
                row.addProperty("wire", ByteBufUtil.hexDump(buf));
                buf.clear();
                a.display().ifPresent(display -> {
                    row.addProperty("hidden", display.hidden());
                    row.addProperty("name_plain", Advancement.name(node.holder()).getString());
                    ComponentSerialization.TRUSTED_STREAM_CODEC.encode(buf, Advancement.name(node.holder()));
                    row.addProperty("name", ByteBufUtil.hexDump(buf));
                    buf.clear();
                    if (display.announceToChat()) {
                        row.addProperty("announcement", display.type().getSerializedName());
                    }
                });
                var rewards = a.rewards();
                row.addProperty("experience", rewards.experience());
                var recipes = new JsonArray();
                rewards.recipes().forEach(recipe -> recipes.add(recipe.identifier().toString()));
                row.add("recipes", recipes);
                // Preserve every criterion and its progress, even when evaluation or reward
                // execution is not available yet. Never weaken a predicate to make it match.
                var criteria = new JsonArray();
                a.criteria().forEach((key, criterion) -> {
                    var entry = new JsonObject();
                    entry.addProperty("name", key);
                    if (rewards.loot().size() == 0 && rewards.function().isEmpty()) {
                        bind(entry, criterion, events);
                    }
                    criteria.add(entry);
                });
                row.add("criteria", criteria);
                var requirements = new JsonArray();
                for (var group : a.requirements().requirements()) {
                    var names = new JsonArray();
                    group.forEach(names::add);
                    requirements.add(names);
                }
                row.add("requirements", requirements);
                definitions.add(row);
            }
        } finally {
            buf.release();
        }
        export.add("definitions", definitions);
        var path = Path.of(args[0]).toAbsolutePath();
        Files.createDirectories(path.getParent());
        var temp = Files.createTempFile(path.getParent(), "advancements-", ".tmp");
        try {
            Files.writeString(temp, export.toString());
            Files.move(temp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
    }

    // Exact comparisons with the built-in providers' criteria. A subtype,
    // location, weapon, killer or other extra condition must not be ignored.
    private static final class Events {
        private final DynamicOps<JsonElement> ops;
        private final Map<JsonElement, JsonObject> bindings = new HashMap<>();

        Events(HolderLookup.Provider access) {
            this.ops = access.createSerializationContext(JsonOps.INSTANCE);
            add(KilledTrigger.TriggerInstance.playerKilledEntity(), "kill", "");
            add(KilledTrigger.TriggerInstance.entityKilledPlayer(), "death", "");
            add(EnchantedItemTrigger.TriggerInstance.enchantedItem(), "enchant", "");
            add(CuredZombieVillagerTrigger.TriggerInstance.curedZombieVillager(), "cure", "");
            add(BrewedPotionTrigger.TriggerInstance.brewedPotion(), "brew", "");
            add(PlayerTrigger.TriggerInstance.raidWon(), "raidwon", "");
            add(ConstructBeaconTrigger.TriggerInstance.constructedBeacon(MinMaxBounds.Ints.atLeast(1)), "beacon", "");
            add(ConstructBeaconTrigger.TriggerInstance.constructedBeacon(MinMaxBounds.Ints.exactly(4)), "beacon", "4");
            add(KilledTrigger.TriggerInstance.playerKilledEntityNearSculkCatalyst(), "killnearcatalyst", "");
            add(PlayerTrigger.TriggerInstance.avoidVibration(), "avoidvibration", "");
            add(TradeTrigger.TriggerInstance.tradedWithVillager(), "trade", "");
            add(TradeTrigger.TriggerInstance.tradedWithVillager(EntityPredicate.Builder.entity()
                .located(LocationPredicate.Builder.atYLocation(MinMaxBounds.Doubles.atLeast(319.0)))),
                "trade", "height");
            var damageTypes = access.lookupOrThrow(Registries.DAMAGE_TYPE);
            var projectile = DamageSourcePredicate.Builder.damageType()
                .tag(TagPredicate.is(damageTypes, DamageTypeTags.IS_PROJECTILE));
            var deflect = EntityHurtPlayerTrigger.TriggerInstance.entityHurtPlayer(
                DamagePredicate.Builder.damageInstance().type(projectile).blocked(true));
            var blocked = new JsonObject();
            blocked.addProperty("kind", "blocked");
            var types = new JsonArray();
            damageTypes.getOrThrow(DamageTypeTags.IS_PROJECTILE).forEach(t -> types.add(t.getRegisteredName()));
            blocked.add("types", types);
            bindings.put(key(deflect), blocked);

            add(TameAnimalTrigger.TriggerInstance.tamedAnimal(), "tame", "");
            access.lookupOrThrow(Registries.CAT_VARIANT).listElements().forEach(v ->
                add(TameAnimalTrigger.TriggerInstance.tamedAnimal(EntityPredicate.Builder.entity().components(
                    DataComponentExactPredicate.expect(DataComponents.CAT_VARIANT, v))), "cat", v.getRegisteredName()));
            access.lookupOrThrow(Registries.WOLF_VARIANT).listElements().forEach(v ->
                add(TameAnimalTrigger.TriggerInstance.tamedAnimal(EntityPredicate.Builder.entity().components(
                    DataComponentExactPredicate.expect(DataComponents.WOLF_VARIANT, v))), "wolf", v.getRegisteredName()));
            add(BredAnimalsTrigger.TriggerInstance.bredAnimals(), "breed", "");
            add(PlayerTrigger.TriggerInstance.sleptInBed(), "sleep", "");
            add(ConsumeItemTrigger.TriggerInstance.usedItem(), "consume", "");
            var entities = access.lookupOrThrow(Registries.ENTITY_TYPE);
            add(KilledTrigger.TriggerInstance.playerKilledEntity(
                EntityPredicate.Builder.entity().of(entities, EntityTypes.GHAST),
                DamageSourcePredicate.Builder.damageType()
                    .tag(TagPredicate.is(damageTypes, DamageTypeTags.IS_PROJECTILE))
                    .direct(EntityPredicate.Builder.entity().of(entities, EntityTypes.FIREBALL))),
                "ghastkill", "fireball");
            add(KilledTrigger.TriggerInstance.playerKilledEntity(
                EntityPredicate.Builder.entity().of(entities, EntityTypes.GHAST)
                    .located(LocationPredicate.Builder.inDimension(net.minecraft.world.level.Level.OVERWORLD))),
                "ghastkill", "overworld");
            entities.listElements().forEach(type -> {
                var entity = EntityPredicate.Builder.entity().of(entities, type.value());
                add(SummonedEntityTrigger.TriggerInstance.summonedEntity(entity), "summon", type.getRegisteredName());
                add(KilledTrigger.TriggerInstance.playerKilledEntity(entity), "kill", type.getRegisteredName());
                add(BredAnimalsTrigger.TriggerInstance.bredAnimals(entity), "breed", type.getRegisteredName());
            });
            access.lookupOrThrow(Registries.BIOME).listElements().forEach(biome ->
                add(PlayerTrigger.TriggerInstance.located(LocationPredicate.Builder.inBiome(biome)), "biome", biome.getRegisteredName()));
            access.lookupOrThrow(Registries.STRUCTURE).listElements().forEach(structure ->
                add(PlayerTrigger.TriggerInstance.located(LocationPredicate.Builder.inStructure(structure)),
                    "structure", structure.getRegisteredName()));
            var blocks = access.lookupOrThrow(Registries.BLOCK);
            blocks.listElements().forEach(block ->
                add(ItemUsedOnLocationTrigger.TriggerInstance.placedBlock(blocks, block.value()), "place", block.getRegisteredName()));
            add(ItemUsedOnLocationTrigger.TriggerInstance.placedBlockWithProperties(blocks, Blocks.DRIED_GHAST,
                    net.minecraft.world.level.block.state.properties.BlockStateProperties.WATERLOGGED, true),
                "place", "minecraft:dried_ghast[waterlogged=true]");
            var items = access.lookupOrThrow(Registries.ITEM);
            add(UsedTotemTrigger.TriggerInstance.usedTotem(items, Items.TOTEM_OF_UNDYING),
                "totem", "minecraft:totem_of_undying");
            for (var type : java.util.List.of(EntityTypes.PARROT, EntityTypes.GHAST, EntityTypes.ENDER_DRAGON)) {
                var target = EntityPredicate.Builder.entity().of(entities, type);
                add(UsingItemTrigger.TriggerInstance.lookingAt(
                    EntityPredicate.Builder.entity().player(PlayerPredicate.Builder.player().setLookingAt(target).build()),
                    ItemPredicate.Builder.item().of(items, Items.SPYGLASS)),
                    "spyglass", BuiltInRegistries.ENTITY_TYPE.getKey(type).toString());
            }
            add(PickedUpItemTrigger.TriggerInstance.thrownItemPickedUpByPlayer(
                Optional.empty(), Optional.empty(),
                Optional.of(EntityPredicate.wrap(EntityPredicate.Builder.entity().of(entities, EntityTypes.ALLAY)))),
                "allaydelivery", "");
            add(ItemUsedOnLocationTrigger.TriggerInstance.allayDropItemOnBlock(
                LocationPredicate.Builder.location().setBlock(BlockPredicate.Builder.block().of(blocks, Blocks.NOTE_BLOCK)),
                ItemPredicate.Builder.item().of(items, Items.CAKE)), "allaycake", "");
            var patterns = access.lookupOrThrow(Registries.BANNER_PATTERN);
            add(KilledTrigger.TriggerInstance.playerKilledEntity(
                EntityPredicate.Builder.entity().of(entities, EntityTypeTags.RAIDERS)
                    .equipment(EntityEquipmentPredicate.captainPredicate(items, patterns))), "raidcaptain", "");
            for (boolean ominous : new boolean[] { false, true }) {
                var item = ominous ? Items.OMINOUS_TRIAL_KEY : Items.TRIAL_KEY;
                var block = BlockPredicate.Builder.block().of(blocks, Blocks.VAULT)
                    .setProperties(StatePropertiesPredicate.Builder.properties().hasProperty(VaultBlock.OMINOUS, ominous));
                add(ItemUsedOnLocationTrigger.TriggerInstance.itemUsedOnBlock(
                    LocationPredicate.Builder.location().setBlock(block), ItemPredicate.Builder.item().of(items, item)),
                    "vault", BuiltInRegistries.ITEM.getKey(item).toString());
            }
            for (var bucket : java.util.List.of(Items.COD_BUCKET, Items.SALMON_BUCKET, Items.PUFFERFISH_BUCKET,
                    Items.TROPICAL_FISH_BUCKET, Items.AXOLOTL_BUCKET, Items.TADPOLE_BUCKET)) {
                add(FilledBucketTrigger.TriggerInstance.filledBucket(ItemPredicate.Builder.item().of(items, bucket)),
                    "filledbucket", BuiltInRegistries.ITEM.getKey(bucket).toString());
            }
            for (var fish : java.util.List.of(Items.COD, Items.SALMON, Items.PUFFERFISH, Items.TROPICAL_FISH)) {
                var item = ItemPredicate.Builder.item().of(items, fish).build();
                add(FishingRodHookedTrigger.TriggerInstance.fishedItem(Optional.empty(), Optional.empty(), Optional.of(item)),
                    "fish", BuiltInRegistries.ITEM.getKey(fish).toString());
            }
            items.listElements().forEach(item ->
                add(ConsumeItemTrigger.TriggerInstance.usedItem(items, item.value()), "consume", item.getRegisteredName()));
        }

        private JsonElement key(Criterion<?> criterion) {
            return Criterion.CODEC.encodeStart(ops, criterion).getOrThrow();
        }

        private void add(Criterion<?> criterion, String event, String key) {
            var match = new JsonObject();
            match.addProperty("kind", "event");
            match.addProperty("event", event);
            match.addProperty("key", key);
            bindings.put(key(criterion), match);
        }
    }

    private static void bind(JsonObject entry, Criterion<?> criterion, Events events) {
        var test = new JsonObject();
        switch (criterion.triggerInstance()) {
            case EffectsChangedTrigger.TriggerInstance changed when changed.player().isEmpty()
                && changed.source().isEmpty() && changed.effects().isPresent() -> {
                var effects = changed.effects().orElseThrow().effectMap();
                if (effects.isEmpty() || effects.values().stream().anyMatch(instance ->
                    !instance.amplifier().isAny() || !instance.duration().isAny()
                    || instance.ambient().isPresent() || instance.visible().isPresent())) return;
                var names = new JsonArray();
                effects.keySet().stream().map(effect -> effect.getRegisteredName()).sorted().forEach(names::add);
                test.addProperty("kind", "effects");
                test.add("effects", names);
            }
            case InventoryChangeTrigger.TriggerInstance inventory when inventory.player().isEmpty() -> {
                var slots = inventory.slots();
                if (!slots.full().isAny() || !slots.empty().isAny() || slots.occupied().bounds().max().isPresent()) return;
                test.addProperty("kind", "inventory");
                test.addProperty("occupied", slots.occupied().bounds().min().orElse(0));
                var items = new JsonArray();
                for (var match : inventory.items()) {
                    if (!match.count().isAny() || !match.components().equals(DataComponentMatchers.ANY)
                        || match.items().isEmpty()) return;
                    var set = new JsonArray();
                    match.items().get().forEach(item -> set.add(item.getRegisteredName()));
                    items.add(set);
                }
                test.add("items", items);
            }
            case EnterBlockTrigger.TriggerInstance entered when entered.player().isEmpty() && entered.state().isEmpty()
                && entered.block().isPresent() && entered.block().get().size() == 1 && entered.matches(Blocks.WATER.defaultBlockState()) ->
                test.addProperty("kind", "water");
            case PlayerTrigger.TriggerInstance player when criterion.trigger() == CriteriaTriggers.TICK
                && player.player().isEmpty() -> test.addProperty("kind", "tick");
            case LootTableTrigger.TriggerInstance loot when criterion.trigger() == CriteriaTriggers.GENERATE_LOOT
                && loot.player().isEmpty() -> {
                test.addProperty("kind", "loot");
                var keys = new JsonArray();
                loot.lootTable().forEach(table -> keys.add(table.getRegisteredName()));
                test.add("tables", keys);
            }
            case RecipeUnlockedTrigger.TriggerInstance recipe when recipe.player().isEmpty() -> {
                test.addProperty("kind", "recipe");
                var keys = new JsonArray();
                recipe.recipes().forEach(key -> keys.add(key.getRegisteredName()));
                test.add("recipes", keys);
            }
            case RecipeCraftedTrigger.TriggerInstance recipe when (criterion.trigger() == CriteriaTriggers.RECIPE_CRAFTED
                || criterion.trigger() == CriteriaTriggers.CRAFTER_RECIPE_CRAFTED)
                && recipe.player().isEmpty() && recipe.ingredients().isEmpty() -> {
                test.addProperty("kind", criterion.trigger() == CriteriaTriggers.RECIPE_CRAFTED ? "craft" : "crafter");
                var keys = new JsonArray();
                recipe.recipes().forEach(key -> keys.add(key.getRegisteredName()));
                test.add("recipes", keys);
            }
            case ChangeDimensionTrigger.TriggerInstance change when change.player().isEmpty() -> {
                test.addProperty("kind", "dimension");
                change.from().ifPresent(level -> test.addProperty("from", level.identifier().toString()));
                change.to().ifPresent(level -> test.addProperty("to", level.identifier().toString()));
            }
            case DistanceTrigger.TriggerInstance travel when criterion.trigger() == CriteriaTriggers.NETHER_TRAVEL
                && travel.player().isEmpty() && travel.startPosition().isEmpty() && travel.distance().isPresent() -> {
                var d = travel.distance().get();
                if (!d.x().isAny() || !d.y().isAny() || !d.z().isAny() || !d.absolute().isAny()
                    || d.horizontal().bounds().max().isPresent()) return;
                test.addProperty("kind", "travel");
                test.addProperty("min", Double.toString(d.horizontal().bounds().min().orElse(0.0)));
            }
            default -> {
                var trigger = criterion.trigger();
                if (trigger != CriteriaTriggers.LOCATION && trigger != CriteriaTriggers.PLAYER_KILLED_ENTITY
                    && trigger != CriteriaTriggers.BRED_ANIMALS && trigger != CriteriaTriggers.PLACED_BLOCK
                    && trigger != CriteriaTriggers.ENTITY_KILLED_PLAYER && trigger != CriteriaTriggers.ENTITY_HURT_PLAYER
                    && trigger != CriteriaTriggers.ENCHANTED_ITEM && trigger != CriteriaTriggers.TAME_ANIMAL
                    && trigger != CriteriaTriggers.CURED_ZOMBIE_VILLAGER && trigger != CriteriaTriggers.TRADE
                    && trigger != CriteriaTriggers.BREWED_POTION && trigger != CriteriaTriggers.RAID_WIN
                    && trigger != CriteriaTriggers.KILL_MOB_NEAR_SCULK_CATALYST && trigger != CriteriaTriggers.AVOID_VIBRATION
                    && trigger != CriteriaTriggers.ITEM_USED_ON_BLOCK
                    && trigger != CriteriaTriggers.FISHING_ROD_HOOKED
                    && trigger != CriteriaTriggers.CONSTRUCT_BEACON && trigger != CriteriaTriggers.FILLED_BUCKET
                    && trigger != CriteriaTriggers.CONSUME_ITEM && trigger != CriteriaTriggers.SLEPT_IN_BED) return;
                var match = events.bindings.get(events.key(criterion));
                if (match != null) entry.add("trigger", match);
                return;
            }
        }
        entry.add("trigger", test);
    }
}
