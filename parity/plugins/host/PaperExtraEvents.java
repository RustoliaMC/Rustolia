import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.brigadier.BukkitBrigadierCommand;
import com.destroystokyo.paper.brigadier.BukkitBrigadierCommandSource;
import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent;
import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent;
import com.destroystokyo.paper.event.brigadier.CommandRegisteredEvent;
import com.destroystokyo.paper.event.entity.EnderDragonFireballHitEvent;
import com.destroystokyo.paper.event.entity.EnderDragonFlameEvent;
import com.destroystokyo.paper.event.entity.EnderDragonShootFireballEvent;
import com.destroystokyo.paper.event.entity.EntityPathfindEvent;
import com.destroystokyo.paper.event.entity.EntityTeleportEndGatewayEvent;
import com.destroystokyo.paper.event.entity.EntityZapEvent;
import com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent;
import com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent;
import com.destroystokyo.paper.event.entity.SlimeChangeDirectionEvent;
import com.destroystokyo.paper.event.entity.SlimePathfindEvent;
import com.destroystokyo.paper.event.entity.SlimeSwimEvent;
import com.destroystokyo.paper.event.entity.SlimeTargetLivingEntityEvent;
import com.destroystokyo.paper.event.entity.SlimeWanderEvent;
import com.destroystokyo.paper.event.player.IllegalPacketEvent;
import com.destroystokyo.paper.event.player.PlayerArmorChangeEvent;
import com.destroystokyo.paper.event.player.PlayerClientOptionsChangeEvent;
import com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent;
import com.destroystokyo.paper.event.player.PlayerHandshakeEvent;
import com.destroystokyo.paper.event.player.PlayerReadyArrowEvent;
import com.destroystokyo.paper.event.player.PlayerTeleportEndGatewayEvent;
import com.destroystokyo.paper.event.player.PlayerUseUnknownEntityEvent;
import com.destroystokyo.paper.event.profile.FillProfileEvent;
import com.destroystokyo.paper.event.profile.LookupProfileEvent;
import com.destroystokyo.paper.event.profile.PreFillProfileEvent;
import com.destroystokyo.paper.event.profile.PreLookupProfileEvent;
import com.destroystokyo.paper.event.profile.ProfileWhitelistVerifyEvent;
import com.destroystokyo.paper.event.server.GS4QueryEvent;
import com.destroystokyo.paper.event.server.PaperServerListPingEvent;
import com.destroystokyo.paper.event.server.ServerExceptionEvent;
import com.destroystokyo.paper.exception.ServerException;
import com.destroystokyo.paper.loottable.LootableInventory;
import com.destroystokyo.paper.loottable.LootableInventoryReplenishEvent;
import com.destroystokyo.paper.network.StatusClient;
import com.destroystokyo.paper.profile.PlayerProfile;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.builder.RequiredArgumentBuilder;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.SuggestionProvider;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.tree.ArgumentCommandNode;
import com.mojang.brigadier.tree.LiteralCommandNode;
import com.mojang.brigadier.tree.RootCommandNode;
import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.connection.PlayerConfigurationConnection;
import io.papermc.paper.event.block.BellRevealRaiderEvent;
import io.papermc.paper.event.block.BlockBreakProgressUpdateEvent;
import io.papermc.paper.event.block.BlockLockCheckEvent;
import io.papermc.paper.event.connection.configuration.PlayerCodeOfConductSendEvent;
import io.papermc.paper.event.connection.configuration.PlayerConnectionReconfigureEvent;
import io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent;
import io.papermc.paper.event.entity.EntityEquipmentChangedEvent;
import io.papermc.paper.event.entity.EntityKnockbackEvent;
import io.papermc.paper.event.entity.EntityLandEvent;
import io.papermc.paper.event.entity.EntityLoadCrossbowEvent;
import io.papermc.paper.event.entity.EntityLungeEvent;
import io.papermc.paper.event.entity.EntityPushedByEntityAttackEvent;
import io.papermc.paper.event.entity.FishHookStateChangeEvent;
import io.papermc.paper.event.entity.SulfurCubeSwallowItemEvent;
import io.papermc.paper.event.entity.TameableDeathMessageEvent;
import io.papermc.paper.event.player.AsyncChatCommandDecorateEvent;
import io.papermc.paper.event.player.CartographyItemEvent;
import io.papermc.paper.event.player.ChatEvent;
import io.papermc.paper.event.player.PlayerAdvancementCriterionRevokeEvent;
import io.papermc.paper.event.player.PlayerAdvancementRevokeEvent;
import io.papermc.paper.event.player.PlayerFailMoveEvent;
import io.papermc.paper.event.player.PlayerLoomPatternSelectEvent;
import io.papermc.paper.event.player.PlayerPurchaseEvent;
import io.papermc.paper.event.player.PlayerServerFullCheckEvent;
import io.papermc.paper.event.player.PlayerSignCommandPreprocessEvent;
import io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent;
import io.papermc.paper.event.player.PlayerToggleEntityAgeLockEvent;
import io.papermc.paper.event.server.AsyncServerDataFixerRemoveBlockEntityEvent;
import io.papermc.paper.event.server.WhitelistStateUpdateEvent;
import io.papermc.paper.event.world.PaperWorldGameRuleChangeEvent;
import io.papermc.paper.event.world.WorldGameRuleChangeEvent;
import io.papermc.paper.math.BlockPosition;
import io.papermc.paper.persistence.PersistentDataContainerView;
import java.net.InetAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collection;
import java.util.IdentityHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.chat.SignedMessage;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.sound.Sound;
import net.kyori.adventure.text.Component;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.commands.synchronization.SuggestionProviders;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.resources.Identifier;
import org.bukkit.Bukkit;
import org.bukkit.DyeColor;
import org.bukkit.GameRule;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.PortalType;
import org.bukkit.World;
import org.bukkit.advancement.Advancement;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.EndGateway;
import org.bukkit.block.Sign;
import org.bukkit.block.banner.PatternType;
import org.bukkit.block.sign.Side;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.conversations.Conversation;
import org.bukkit.conversations.ConversationAbandonedEvent;
import org.bukkit.conversations.ConversationCanceller;
import org.bukkit.entity.AbstractCubeMob;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.DragonFireball;
import org.bukkit.entity.EnderDragon;
import org.bukkit.entity.Entity;
import org.bukkit.entity.ExperienceOrb;
import org.bukkit.entity.FishHook;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Raider;
import org.bukkit.entity.Sheep;
import org.bukkit.entity.Strider;
import org.bukkit.entity.SulfurCube;
import org.bukkit.entity.Tameable;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.HandlerList;
import org.bukkit.event.block.BellResonateEvent;
import org.bukkit.event.block.BlockShearEntityEvent;
import org.bukkit.event.block.InventoryBlockStartEvent;
import org.bukkit.event.command.UnknownCommandEvent;
import org.bukkit.event.entity.EnderDragonChangePhaseEvent;
import org.bukkit.event.entity.EntityCreatePortalEvent;
import org.bukkit.event.entity.SheepDyeWoolEvent;
import org.bukkit.event.entity.SheepRegrowWoolEvent;
import org.bukkit.event.entity.StriderTemperatureChangeEvent;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.InventoryAction;
import org.bukkit.event.inventory.InventoryEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.PrepareInventoryResultEvent;
import org.bukkit.event.player.AsyncPlayerChatPreviewEvent;
import org.bukkit.event.player.PlayerChatEvent;
import org.bukkit.event.player.PlayerChatTabCompleteEvent;
import org.bukkit.event.player.PlayerCommandSendEvent;
import org.bukkit.event.player.PlayerItemBreakEvent;
import org.bukkit.event.player.PlayerLoginEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import org.bukkit.event.world.AsyncStructureGenerateEvent;
import org.bukkit.event.world.AsyncStructureSpawnEvent;
import org.bukkit.event.world.LootGenerateEvent;
import org.bukkit.generator.structure.Structure;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.LoomInventory;
import org.bukkit.inventory.Merchant;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.StonecutterInventory;
import org.bukkit.inventory.StonecuttingRecipe;
import org.bukkit.loot.LootContext;
import org.bukkit.loot.LootTable;
import org.bukkit.plugin.PluginManager;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.CachedServerIcon;
import org.bukkit.util.Vector;
import org.spigotmc.event.player.PlayerSpawnLocationEvent;

@SuppressWarnings({"deprecation", "removal"})
final class PaperExtraEvents {
    private PaperExtraEvents() {}

    static boolean listening(HandlerList handlers) {
        return handlers.getRegisteredListeners().length != 0;
    }

    static boolean listening(int action, int subtype) {
        if (action == 262 && subtype == 0 && listening(SulfurCubeSwallowItemEvent.getHandlerList())) return true;
        return switch (action) {
            case 258, 259, 260, 261, 262, 263 -> PlayerEntityExtraEvents.listening(action, subtype);
            case 264 -> InventoryExtraEvents.listeningSupplemental(subtype);
            case 265 -> switch (subtype) {
                case 7 -> listening(PlayerFailMoveEvent.getHandlerList());
                case 8 -> listening(EnderDragonFlameEvent.getHandlerList());
                case 9 -> listening(EntityLungeEvent.getHandlerList());
                case 10 -> listening(PlayerNaturallySpawnCreaturesEvent.getHandlerList());
                case 11 -> listening(PlayerAdvancementCriterionRevokeEvent.getHandlerList());
                case 12 -> listening(PlayerLoomPatternSelectEvent.getHandlerList());
                case 13 -> listening(PlayerStonecutterRecipeSelectEvent.getHandlerList());
                case 14 -> listening(ExperienceOrbMergeEvent.getHandlerList());
                case 15 -> listening(SheepDyeWoolEvent.getHandlerList());
                case 16 -> listening(SheepRegrowWoolEvent.getHandlerList());
                case 17 -> listening(PlayerToggleEntityAgeLockEvent.getHandlerList());
                case 18 -> listening(EnderDragonChangePhaseEvent.getHandlerList());
                case 19 -> listening(EnderDragonFireballHitEvent.getHandlerList());
                case 20 -> listening(SlimeTargetLivingEntityEvent.getHandlerList());
                case 21 -> listening(SlimeSwimEvent.getHandlerList());
                case 22 -> listening(SlimeWanderEvent.getHandlerList());
                case 23 -> listening(SlimeChangeDirectionEvent.getHandlerList());
                default -> WorldLifecycleEvents.listeningSupplemental(subtype);
            };
            default -> false;
        };
    }

    /**
     * Supplemental command exchanges begin with unsigned subtype and dimension
     * bytes. The remaining fields are big-endian. Entity IDs refer to the
     * supplied dimension. Inventory stacks use OPTIONAL_STREAM_CODEC.
     * Actions 258–263 carry gameplay, 264 carries inventory, and 265
     * carries server or connection lifecycle notifications.
     */
    static String dispatch(LiveHost host, RustWorld level, int id, int action, int subtype, ByteBuffer input) {
        if (action == 262 && subtype == 0 && input.remaining() > Integer.BYTES + 1) {
            int target = input.getInt();
            int hand = Byte.toUnsignedInt(input.get());
            if (hand > 1 || input.remaining() < Integer.BYTES
                    || !(level.liveEntity(target) instanceof SulfurCube cube)
                    || !(level.liveEntity(id) instanceof Player player)) return "cancel";
            var at = cube.getLocation();
            if (!host.ownsEntity(player)
                    || !host.owns(level.world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
            int length = input.getInt();
            if (length <= 0 || length >= input.remaining()) return "cancel";
            byte[] previous = new byte[length];
            input.get(previous);
            byte[] offered = new byte[input.remaining()];
            input.get(offered);
            var event = sulfurCubeSwallowItem(host.manager, cube, player,
                RustWorld.decodeStack(previous), RustWorld.decodeStack(offered));
            return event == null ? "allow" : decision(event);
        }
        return switch (action) {
            case 258, 259, 260, 261, 262, 263 ->
                PlayerEntityExtraEvents.dispatchSupplemental(host, level, id, action, subtype, input);
            case 264 -> InventoryExtraEvents.dispatchSupplemental(host, level, id, subtype, input);
            case 265 -> switch (subtype) {
                case 7 -> dispatchFailMove(host, level, id, input);
                case 8 -> dispatchDragonFlame(host, level.world, input);
                case 9, 10, 11, 12, 13 -> dispatchPlayerDecision(host, level, id, subtype, input);
                case 14 -> dispatchOrbMerge(host, level, input);
                case 15, 16 -> dispatchSheepWool(host, level, id, subtype == 15, input);
                case 17 -> dispatchAgeLock(host, level, id, input);
                case 18 -> dispatchDragonPhase(host, level, input);
                case 19 -> dispatchDragonFireballHit(host, level, input);
                case 20, 21, 22, 23 -> dispatchSlimeGoal(host, level, subtype, input);
                default -> WorldLifecycleEvents.dispatchSupplemental(host, level, id, subtype, input);
            };
            default -> null;
        };
    }

    private static String dispatchPlayerDecision(LiveHost host, RustWorld level, int id, int subtype, ByteBuffer input) {
        if (!(level.liveEntity(id) instanceof Player player) || !host.ownsEntity(player)) return null;
        return switch (subtype) {
            case 9 -> {
                if (input.remaining() != Integer.BYTES) yield null;
                var event = entityLunge(host.manager, player, input.getInt());
                yield event == null ? "allow" : event.isCancelled() ? "cancel" : "value " + event.getLungePower();
            }
            case 10 -> {
                if (input.remaining() != Integer.BYTES) yield null;
                int radius = input.getInt();
                if (radius < Byte.MIN_VALUE || radius > Byte.MAX_VALUE) yield null;
                var event = playerNaturallySpawnCreatures(host.manager, player, (byte) radius);
                yield event == null ? "allow" : event.isCancelled() ? "cancel" : "value " + event.getSpawnRadius();
            }
            case 11 -> {
                int size = Short.toUnsignedInt(input.getShort());
                if (size == 0 || size >= input.remaining()) yield null;
                var key = NamespacedKey.fromString(readText(input, size));
                if (key == null) yield null;
                var advancement = host.advancements.get(key);
                var criterion = readText(input, input.remaining());
                if (advancement == null || !advancement.getCriteria().contains(criterion)) yield null;
                var event = playerAdvancementCriterionRevoke(host.manager, player, advancement, criterion);
                yield event == null ? "allow" : decision(event);
            }
            case 12 -> {
                var view = player.getOpenInventory();
                if (view == null || !(view.getTopInventory() instanceof LoomInventory loom)) yield null;
                var key = NamespacedKey.fromString(readText(input, input.remaining()));
                if (key == null) yield null;
                var pattern = org.bukkit.Registry.BANNER_PATTERN.get(key);
                if (pattern == null) yield null;
                var event = playerLoomPatternSelect(host.manager, player, loom, pattern);
                if (event == null) yield "allow";
                var replacement = event.getPatternType();
                yield event.isCancelled() || replacement == null ? "cancel" : "pattern " + replacement.getKey();
            }
            case 13 -> dispatchStonecutter(host, player, input);
            default -> null;
        };
    }

    private static String dispatchStonecutter(LiveHost host, Player player, ByteBuffer input) {
        var view = player.getOpenInventory();
        if (view == null) return "cancel";
        var top = view.getTopInventory();
        if (top.getType() != InventoryType.STONECUTTER) return "cancel";
        var key = NamespacedKey.fromString(readText(input, input.remaining()));
        if (key == null || !(Bukkit.getRecipe(key) instanceof StonecuttingRecipe recipe)) return "cancel";
        var inventory = top instanceof StonecutterInventory stonecutter ? stonecutter
            : RustWorld.adapter(StonecutterInventory.class, (proxy, method, args) -> {
                if (method.getDeclaringClass() == StonecutterInventory.class && method.isDefault()) {
                    return java.lang.reflect.InvocationHandler.invokeDefault(proxy, method, args);
                }
                try {
                    return method.invoke(top, args);
                } catch (java.lang.reflect.InvocationTargetException error) {
                    throw error.getCause();
                }
            });
        var event = playerStonecutterRecipeSelect(host.manager, player, inventory, recipe);
        if (event == null) return "allow";
        var replacement = event.getStonecuttingRecipe();
        return event.isCancelled() || replacement == null ? "cancel" : "recipe " + replacement.getKey();
    }

    private static String dispatchOrbMerge(LiveHost host, RustWorld level, ByteBuffer data) {
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            var target = readMergeOrb(host, level, input);
            var source = readMergeOrb(host, level, input);
            if (input.isReadable() || target == null || source == null
                    || target.getEntityId() == source.getEntityId()) return "cancel";
            var event = experienceOrbMerge(host.manager, target, source);
            return event == null ? "allow" : decision(event);
        } finally {
            input.release();
        }
    }

    private static ExperienceOrb readMergeOrb(LiveHost host, RustWorld level, FriendlyByteBuf input) {
        int id = input.readInt();
        input.readInt(); // The common orb snapshot includes a caller value.
        var tag = input.readNbt();
        if (id <= 0 || tag == null) return null;
        var orb = ExperienceEvents.snapshot(id, tag, level.world);
        var at = orb.getLocation();
        return host.owns(level.world, at.getBlockX() >> 4, at.getBlockZ() >> 4) ? orb : null;
    }

    private static String dispatchSheepWool(LiveHost host, RustWorld level, int id, boolean dye, ByteBuffer data) {
        int expected = 2 + (dye ? 1 : 0) + Integer.BYTES + MobSnapshot.LENGTH;
        if (data.remaining() != expected || MobSnapshot.current.get() != null) return "cancel";
        Player player = null;
        if (dye) {
            if (!(level.liveEntity(id) instanceof Player actor) || !host.ownsEntity(actor)) return "cancel";
            player = actor;
        }
        var color = DyeColor.getByWoolData(data.get());
        int flags = Byte.toUnsignedInt(data.get());
        var proposed = dye ? DyeColor.getByWoolData(data.get()) : null;
        if (color == null || flags > 3 || (dye && proposed == null)) return "cancel";
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            boolean sheared = (flags & 1) != 0, baby = (flags & 2) != 0;
            var mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "getColor" -> color;
                case "isSheared" -> sheared;
                case "isAdult" -> !baby;
                case "readyToBeSheared" -> !baby && !sheared;
                case "isBaby" -> baby;
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(mob instanceof Sheep sheep) || mob.isDead() || mob.getWorld() != level.world) return "cancel";
            MobSnapshot.current.set(mob);
            if (dye) {
                var event = sheepDyeWool(host.manager, sheep, proposed, player);
                if (event == null) return "allow";
                return event.isCancelled() || event.getColor() == null
                    ? "cancel" : "color " + Byte.toUnsignedInt(event.getColor().getWoolData());
            }
            var event = sheepRegrowWool(host.manager, sheep);
            return event == null ? "allow" : decision(event);
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static String dispatchAgeLock(LiveHost host, RustWorld level, int id, ByteBuffer data) {
        if (data.remaining() <= 6 + Integer.BYTES + MobSnapshot.LENGTH || MobSnapshot.current.get() != null
                || !(level.liveEntity(id) instanceof Player player) || !host.ownsEntity(player)) return "cancel";
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            int hand = input.readUnsignedByte(), proposed = input.readUnsignedByte(), age = input.readInt();
            if (hand > 1 || proposed > 1) return "cancel";
            var mob = MobSnapshot.effectActor(host, input, name -> switch (name) {
                case "getAge" -> age;
                case "getAgeLock" -> proposed == 0;
                case "isAdult" -> age >= 0;
                case "isBaby" -> age < 0;
                default -> throw new UnsupportedOperationException(name);
            });
            if (mob.isDead() || mob.getWorld() != level.world) return "cancel";
            byte[] stack = new byte[input.readableBytes()];
            input.readBytes(stack);
            var item = RustWorld.decodeStack(stack);
            if (item.getType() != Material.GOLDEN_DANDELION) return "cancel";
            if (mob instanceof org.bukkit.entity.Mob snapshot) MobSnapshot.current.set(snapshot);
            var event = playerToggleEntityAgeLock(host.manager, player, mob, item,
                hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, proposed != 0);
            return decision(event);
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static String dispatchDragonPhase(LiveHost host, RustWorld level, ByteBuffer data) {
        if (data.remaining() != 2 + 3 * Integer.BYTES + MobSnapshot.LENGTH || MobSnapshot.current.get() != null) return null;
        var phases = EnderDragon.Phase.values();
        int previous = Byte.toUnsignedInt(data.get()), proposed = Byte.toUnsignedInt(data.get());
        if (previous >= phases.length || proposed >= phases.length) return null;
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            int chunkX = input.readInt(), chunkZ = input.readInt(), id = input.readInt();
            var owned = new Location(level.world, (double) chunkX * 16, 0, (double) chunkZ * 16);
            var dragon = MobSnapshot.dragonSnapshot(host, id, input, owned, phases[previous]);
            if (dragon == null) return null;
            MobSnapshot.current.set(dragon);
            var event = enderDragonChangePhase(host.manager, dragon, phases[previous], phases[proposed]);
            return event == null ? "allow" : event.isCancelled() ? "cancel" : "phase " + event.getNewPhase().ordinal();
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static String dispatchDragonFireballHit(LiveHost host, RustWorld level, ByteBuffer data) {
        int minimum = 3 * Integer.BYTES + 6 * Long.BYTES + 9 * Double.BYTES + 2 * Float.BYTES
            + Byte.BYTES + 2 * Short.BYTES;
        if (data.remaining() < minimum || MobSnapshot.current.get() != null || CloudEvents.current.get() != null) return null;
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            int id = input.readInt();
            var uuid = input.readUUID();
            int shooterId = input.readInt();
            var owner = input.readUUID();
            var at = new Location(level.world, input.readDouble(), input.readDouble(), input.readDouble());
            var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
            at.setYaw(input.readFloat());
            at.setPitch(input.readFloat());
            int cloudId = input.readInt();
            var cloudUuid = input.readUUID();
            var cloudAt = new Location(level.world, input.readDouble(), input.readDouble(), input.readDouble());
            at.checkFinite();
            velocity.checkFinite();
            cloudAt.checkFinite();
            if (id <= 0 || cloudId <= 0 || cloudId == id
                    || !host.owns(level.world, at.getBlockX() >> 4, at.getBlockZ() >> 4)
                    || !host.owns(level.world, cloudAt.getBlockX() >> 4, cloudAt.getBlockZ() >> 4)) return null;
            int hasSource = input.readUnsignedByte();
            if (hasSource > 1 || input.readableBytes() < 2 * Short.BYTES
                    + hasSource * (Integer.BYTES + MobSnapshot.LENGTH)) return null;
            LivingEntity source = hasSource == 1 ? MobSnapshot.effectActor(host, input, null) : null;
            if (source != null && (source.getEntityId() != shooterId || !owner.equals(source.getUniqueId()))) return null;
            int players = input.readUnsignedShort();
            if (input.readableBytes() < players * Integer.BYTES + Short.BYTES) return null;
            var targets = new ArrayList<LivingEntity>();
            for (int i = 0; i < players; i++) {
                if (level.liveEntity(input.readInt()) instanceof Player player && host.ownsEntity(player)) {
                    targets.add(player);
                }
            }
            int mobs = input.readUnsignedShort();
            if (input.readableBytes() != mobs * (Integer.BYTES + MobSnapshot.LENGTH)) return null;
            for (int i = 0; i < mobs; i++) {
                targets.add(MobSnapshot.effectActor(host, input, null));
            }
            for (var target : targets) {
                if (target.getEntityId() == shooterId && target.getUniqueId().equals(owner)) {
                    source = target;
                    break;
                }
            }
            if (source == null && level.liveEntity(shooterId) instanceof LivingEntity living
                    && owner.equals(living.getUniqueId())) source = living;
            var fireball = dragonFireball(id, uuid, at, velocity, source, owner, true);
            var cloud = CloudEvents.fireballImpact(cloudId, cloudUuid, cloudAt, source, owner);
            CloudEvents.current.set(cloud);
            var event = enderDragonFireballHit(host.manager, fireball, targets, cloud);
            return cloud.isDead() ? "cancel" : decision(event);
        } finally {
            CloudEvents.current.remove();
            input.release();
        }
    }

    private static String readText(ByteBuffer input, int size) {
        byte[] bytes = new byte[size];
        input.get(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    private static String dispatchFailMove(LiveHost host, RustWorld level, int id, ByteBuffer input) {
        if (input.remaining() != 2 + 2 * (3 * Double.BYTES + 2 * Float.BYTES)
                || !(level.liveEntity(id) instanceof Player player) || !host.ownsEntity(player)) return null;
        var reasons = PlayerFailMoveEvent.FailReason.values();
        int reason = Byte.toUnsignedInt(input.get());
        boolean warn = input.get() != 0;
        if (reason >= reasons.length) return null;
        var from = PlayerLocations.location(input, level.world);
        var to = PlayerLocations.location(input, level.world);
        var event = playerFailMove(host.manager, player, reasons[reason], false, warn, from, to);
        if (event == null) return "allow";
        if (event.isAllowed()) return "accept";
        return event.getLogWarning() ? "warn" : "reject";
    }

    private static String dispatchDragonFlame(LiveHost host, World world, ByteBuffer data) {
        if (MobSnapshot.current.get() != null || CloudEvents.current.get() != null
                || data.remaining() != 2 * Integer.BYTES + 2 * Long.BYTES + 3 * Double.BYTES + MobSnapshot.LENGTH) {
            return null;
        }
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            int dragonId = input.readInt();
            int cloudId = input.readInt();
            var uuid = input.readUUID();
            var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
            at.checkFinite();
            if (cloudId <= 0 || cloudId == dragonId || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) {
                return null;
            }
            var dragon = MobSnapshot.dragonSnapshot(host, dragonId, input, at, EnderDragon.Phase.BREATH_ATTACK);
            if (dragon == null) return null;
            var cloud = CloudEvents.perchedFlame(cloudId, uuid, at, dragon);
            MobSnapshot.current.set(dragon);
            CloudEvents.current.set(cloud);
            var event = enderDragonFlame(host.manager, dragon, cloud);
            return cloud.isDead() || event != null && event.isCancelled() ? "cancel" : "allow";
        } finally {
            CloudEvents.current.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static boolean listeningForData(int subtype) {
        return switch (subtype) {
            case 0 -> listening(PlayerCodeOfConductSendEvent.getHandlerList());
            case 1, 2 -> listening(LootGenerateEvent.getHandlerList());
            default -> false;
        };
    }

    static byte[] dispatchData(LiveHost host, int id, int subtype, byte[] bytes) {
        return switch (subtype) {
            case 0 -> dispatchConduct(host, id, bytes);
            case 1, 2 -> dispatchLoot(host, bytes, subtype == 2);
            default -> null;
        };
    }

    private static byte[] dispatchConduct(LiveHost host, int id, byte[] bytes) {
        var connection = host.commands.channels.configuration(id);
        if (connection == null || !connection.isConnected()) return null;
        String original = bytes[1] == 0 ? null : new String(bytes, 2, bytes.length - 2, StandardCharsets.UTF_8);
        var event = playerCodeOfConductSend(host.manager, connection, original);
        if (event == null || Objects.equals(original, event.getCodeOfConduct())) return new byte[]{0};
        String edited = event.getCodeOfConduct();
        if (edited == null) return new byte[]{1};
        // Report oversized edits to the configuration packet's normal validation path.
        if (edited.length() > 32767) edited = " ".repeat(32768);
        byte[] text = edited.getBytes(StandardCharsets.UTF_8);
        return ByteBuffer.allocate(1 + text.length).put((byte) 2).put(text).array();
    }

    static LootTable registeredLoot(org.bukkit.NamespacedKey key, net.minecraft.network.RegistryFriendlyByteBuf input) {
        int length = input.readInt();
        if (length < 0 || length > input.readableBytes()) return null;
        if (length == 0) {
            var table = Bukkit.getLootTable(key);
            if (table == null && key.equals(org.bukkit.NamespacedKey.minecraft("empty"))) {
                return new org.bukkit.craftbukkit.CraftLootTable(key,
                    net.minecraft.world.level.storage.loot.LootTable.EMPTY);
            }
            return table;
        }
        var json = com.google.gson.JsonParser.parseString(
            input.readCharSequence(length, StandardCharsets.UTF_8).toString());
        var ops = net.minecraft.resources.RegistryOps.create(com.mojang.serialization.JsonOps.INSTANCE,
            input.registryAccess());
        var handle = net.minecraft.world.level.storage.loot.LootTable.DIRECT_CODEC.parse(ops, json)
            .result().orElse(null);
        if (handle == null) return null;
        handle.craftLootTable = new org.bukkit.craftbukkit.CraftLootTable(key, handle);
        return handle.craftLootTable;
    }

    private static byte[] dispatchLoot(LiveHost host, byte[] bytes, boolean vehicle) {
        var registry = org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry();
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(
            io.netty.buffer.Unpooled.wrappedBuffer(bytes, 1, bytes.length - 1), registry);
        try {
            var level = host.worlds.level(input.readUnsignedByte());
            if (level == null) return null;
            World world = level.world;
            org.bukkit.inventory.Inventory inventory = null;
            InventoryHolder holder;
            Location origin;
            if (vehicle) {
                inventory = HopperEvents.lootVehicle(host, input);
                if (inventory == null || !(inventory.getHolder() instanceof Entity boat)
                        || boat.getWorld() != world) return null;
                holder = inventory.getHolder();
                origin = boat.getLocation();
            } else {
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                if (!host.owns(world, x >> 4, z >> 4)
                        || !(world.getBlockAt(x, y, z).getState(false) instanceof InventoryHolder block)) return null;
                holder = block;
                origin = new Location(world, x + 0.5, y + 0.5, z + 0.5);
            }
            int source = input.readInt();
            float luck = input.readFloat();
            Entity entity = source == -1 ? null : level.liveEntity(source);
            if (source != -1 && !(entity instanceof Player)) return null;
            var key = org.bukkit.NamespacedKey.fromString(input.readCharSequence(
                input.readUnsignedShort(), StandardCharsets.UTF_8).toString());
            if (key == null) return null;
            LootTable table = registeredLoot(key, input);
            if (table == null) return null;
            int count = input.readUnsignedShort();
            var original = new ArrayList<net.minecraft.world.item.ItemStack>(count);
            var items = new ArrayList<ItemStack>(count);
            for (int i = 0; i < count; i++) {
                var stack = net.minecraft.world.item.ItemStack.STREAM_CODEC.decode(input);
                original.add(stack);
                items.add(org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(stack));
            }
            if (input.isReadable()) return null;
            var context = new LootContext.Builder(origin).lootedEntity(entity).luck(luck).build();
            var event = vehicle ? new LootGenerateEvent(world, entity, holder, table, context, items, false)
                : lootGenerate(host.manager, world, entity, holder, table, context, items, false);
            if (vehicle) HopperEvents.deliverLoot(host, event, inventory);
            if (event == null) return new byte[]{0};
            if (event.isCancelled()) return new byte[]{1};
            var edited = event.getLoot();
            if (edited.size() == count) {
                boolean unchanged = true;
                for (int i = 0; i < count && unchanged; i++) {
                    unchanged = net.minecraft.world.item.ItemStack.matches(original.get(i),
                        org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(edited.get(i)));
                }
                if (unchanged) return new byte[]{0};
            }
            if (edited.size() > 0xffff) return null;
            var output = new net.minecraft.network.RegistryFriendlyByteBuf(
                io.netty.buffer.Unpooled.buffer(256, PluginMenus.LIMIT), registry);
            var scratch = new net.minecraft.network.RegistryFriendlyByteBuf(
                io.netty.buffer.Unpooled.buffer(256, PluginMenus.LIMIT), registry);
            try {
                output.writeByte(2);
                output.writeShort(edited.size());
                for (var item : edited) PluginMenus.writeDelimitedStack(output, scratch, item);
                var reply = new byte[output.readableBytes()];
                output.readBytes(reply);
                return reply;
            } catch (IndexOutOfBoundsException oversized) {
                return null;
            } finally {
                scratch.release();
                output.release();
            }
        } finally {
            input.release();
        }
    }

    static String decision(Event event) {
        if (event instanceof org.bukkit.event.entity.ItemSpawnEvent spawn && spawn.getEntity().isDead()) {
            return "cancel";
        }
        return event instanceof Cancellable cancellable && cancellable.isCancelled() ? "cancel" : "allow";
    }

    @SuppressWarnings("removal")
    static void beforeJoin(PluginManager manager, Player player) {
        if (!listening(PlayerSpawnLocationEvent.getHandlerList())) return;
        Location initial = player.getLocation();
        var event = new PlayerSpawnLocationEvent(player, initial.clone());
        manager.callEvent(event);
        var destination = event.getSpawnLocation().clone();
        if (destination.getWorld() == null) destination.setWorld(initial.getWorld());
        if (!initial.equals(destination)) player.teleportAsync(destination, TeleportCause.PLUGIN);
    }

    static boolean listeningForCommands() {
        return listening(PlayerCommandSendEvent.getHandlerList())
            || listening(AsyncPlayerSendCommandsEvent.getHandlerList());
    }

    // Decode the already permission-filtered native graph. The client packet
    // codec preserves parser properties, shared nodes and redirect targets.
    static final class ClientTree implements ClientboundCommandsPacket.NodeBuilder<CommandSourceStack>,
            ClientboundCommandsPacket.NodeInspector<CommandSourceStack> {
        private static final java.util.function.Predicate<CommandSourceStack> RESTRICTED = source -> true;

        private record NativeSuggestions(Identifier id) implements SuggestionProvider<CommandSourceStack> {
            @Override public java.util.concurrent.CompletableFuture<Suggestions> getSuggestions(
                    com.mojang.brigadier.context.CommandContext<CommandSourceStack> context,
                    com.mojang.brigadier.suggestion.SuggestionsBuilder builder) {
                return builder.buildFuture();
            }
        }

        @Override public ArgumentBuilder<CommandSourceStack, ?> createLiteral(String name) {
            return LiteralArgumentBuilder.literal(name);
        }

        @Override public ArgumentBuilder<CommandSourceStack, ?> createArgument(String name, ArgumentType<?> type,
                Identifier suggestions) {
            RequiredArgumentBuilder<CommandSourceStack, ?> argument = RequiredArgumentBuilder.argument(name, type);
            if (suggestions != null) argument.suggests(new NativeSuggestions(suggestions));
            return argument;
        }

        @Override public ArgumentBuilder<CommandSourceStack, ?> configure(ArgumentBuilder<CommandSourceStack, ?> builder,
                boolean executable, boolean restricted) {
            if (executable) builder.executes(context -> 1);
            if (restricted) builder.requires(RESTRICTED);
            return builder;
        }

        @Override public Identifier suggestionId(ArgumentCommandNode<CommandSourceStack, ?> node) {
            var provider = node.getCustomSuggestions();
            if (provider instanceof NativeSuggestions nativeProvider) return nativeProvider.id();
            return provider == null ? null : SuggestionProviders.getName(provider);
        }

        @Override public boolean isExecutable(CommandNode<CommandSourceStack> node) {
            return node.getCommand() != null;
        }

        @Override public boolean isRestricted(CommandNode<CommandSourceStack> node) {
            var requirement = node.getRequirement();
            return requirement == RESTRICTED || requirement instanceof net.minecraft.commands.Commands.RestrictedMarker marker
                && marker.restricted();
        }

        private final Map<CommandNode<CommandSourceStack>, CommandNode<CommandSourceStack>> copies = new IdentityHashMap<>();

        CommandNode<CommandSourceStack> usable(CommandNode<CommandSourceStack> node, CommandSourceStack source) {
            if (copies.containsKey(node)) return copies.get(node);
            // Mark before resolving forward references. A redirect-only cycle
            // cannot be represented in a client command packet.
            copies.put(node, null);
            if (!node.canUse(source)) return null;
            ArgumentBuilder<CommandSourceStack, ?> builder;
            if (node instanceof ArgumentCommandNode<CommandSourceStack, ?> argument) {
                ArgumentType<?> type = argument.getType();
                var provider = argument.getCustomSuggestions();
                if (type instanceof io.papermc.paper.command.brigadier.argument.CustomArgumentType<?, ?> custom) {
                    type = custom.getNativeType();
                    if (provider == null) provider = custom::listSuggestions;
                }
                if (type instanceof io.papermc.paper.command.brigadier.argument.VanillaArgumentProviderImpl.NativeWrapperArgumentType<?, ?> wrapped) {
                    type = wrapped.nativeNmsArgumentType();
                }
                RequiredArgumentBuilder<CommandSourceStack, ?> arg = RequiredArgumentBuilder.argument(argument.getName(), type);
                if (provider != null) arg.suggests(provider);
                builder = arg;
            } else {
                builder = LiteralArgumentBuilder.literal(node.getName());
            }
            builder.requires(node.getRequirement());
            if (node.getCommand() != null) builder.executes(node.getCommand());
            if (node.getRedirect() != null) {
                var target = usable(node.getRedirect(), source);
                if (target == null) return null;
                builder.forward(target, node.getRedirectModifier(), node.isFork());
            }
            var copy = builder.build();
            copies.put(node, copy);
            for (var child : node.getChildren()) {
                var allowed = usable(child, source);
                if (allowed != null) copy.addChild(allowed);
            }
            return copy;
        }

        void merge(RootCommandNode<CommandSourceStack> root, RootCommandNode<CommandSourceStack> registered,
                Map<String, Command> commands, CommandSourceStack source) {
            copies.put(registered, root);
            for (var entry : commands.entrySet()) {
                // Only replace the generic Bukkit argument generated for an
                // accepted plugin label. Reserved native roots stay intact.
                String label = entry.getKey();
                var placeholder = root.getChild(label);
                if (placeholder == null || placeholder.getChild("args") == null) continue;
                root.removeCommand(label);
                var node = registered.getChild(entry.getValue().getName());
                if (node == null) continue;
                var allowed = usable(node, source);
                if (allowed != null) root.addChild(allowed);
            }
        }
    }

    static byte[] commandTree(PluginManager manager, Player player, PaperBrigadierCommands brigadier,
            Map<String, Command> commands, byte[] packet) {
        var buffer = new FriendlyByteBuf(io.netty.buffer.Unpooled.buffer(packet.length));
        try {
            buffer.writeBytes(packet);
            var context = CommandBuildContext.simple(((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer())
                .getServer().registryAccess(), net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
            var codec = new ClientTree();
            var root = ClientboundCommandsPacket.STREAM_CODEC.decode(buffer).getRoot(context, codec);
            if (!commands.isEmpty()) {
                codec.merge(root, brigadier.getDispatcher().getRoot(), commands, brigadier.source(player));
            }
            var original = new LinkedHashSet<String>();
            for (var child : root.getChildren()) original.add(child.getName());
            if (listening(AsyncPlayerSendCommandsEvent.getHandlerList())) {
                java.util.concurrent.CompletableFuture.runAsync(() ->
                    manager.callEvent(new AsyncPlayerSendCommandsEvent<>(player, root, false))).join();
                manager.callEvent(new AsyncPlayerSendCommandsEvent<>(player, root, true));
            }
            if (listening(PlayerCommandSendEvent.getHandlerList())) {
                var event = new PlayerCommandSendEvent(player, new LinkedHashSet<>(original));
                manager.callEvent(event);
                for (String label : original) {
                    if (!event.getCommands().contains(label)) root.removeCommand(label);
                }
            }
            buffer.clear();
            ClientboundCommandsPacket.STREAM_CODEC.encode(buffer, new ClientboundCommandsPacket(root, codec));
            byte[] result = new byte[buffer.readableBytes()];
            buffer.readBytes(result);
            return result;
        } finally {
            buffer.release();
        }
    }

    static void connectionClosed(PluginManager manager, Player player) {
        if (!listening(PlayerConnectionCloseEvent.getHandlerList())) return;
        var address = player.getSocketAddress();
        if (address != null) {
            manager.callEvent(new PlayerConnectionCloseEvent(player.getUniqueId(), player.getName(), address, false));
        }
    }

    static void unknownConsoleCommand(PluginManager manager, CommandSender sender, String command) {
        net.kyori.adventure.text.Component message = net.kyori.adventure.text.Component.text("Unknown command. Type help for available commands.");
        if (listening(UnknownCommandEvent.getHandlerList())) {
            var location = Bukkit.getWorlds().stream().findFirst().map(org.bukkit.World::getSpawnLocation)
                .orElseGet(() -> new Location(null, 0, 0, 0));
            var event = new UnknownCommandEvent(new Source(sender, null, location), command, message);
            manager.callEvent(event);
            message = event.message();
        }
        if (message != null) sender.sendMessage(message);
    }

    // Return the dispatched instance so the producer can honor cancellation and edits.
    // A null result means the handler list was empty.
    static AsyncPlayerSendSuggestionsEvent playerSuggestions(PluginManager manager, Player player,
            Suggestions suggestions, String buffer) {
        if (!listening(AsyncPlayerSendSuggestionsEvent.getHandlerList())) return null;
        var event = new AsyncPlayerSendSuggestionsEvent(player, suggestions, buffer);
        manager.callEvent(event);
        return event;
    }

    static <S extends BukkitBrigadierCommandSource> CommandRegisteredEvent<S> commandRegistered(PluginManager manager,
            String commandLabel, BukkitBrigadierCommand<S> brigadierCommand, Command command,
            RootCommandNode<S> root, LiteralCommandNode<S> literal, ArgumentCommandNode<S, String> defaultArgs) {
        if (!listening(CommandRegisteredEvent.getHandlerList())) return null;
        var event = new CommandRegisteredEvent<>(commandLabel, brigadierCommand, command, root, literal, defaultArgs);
        manager.callEvent(event);
        return event;
    }

    static EnderDragonFireballHitEvent enderDragonFireballHit(PluginManager manager, DragonFireball fireball,
            Collection<LivingEntity> targets, AreaEffectCloud areaEffectCloud) {
        if (!listening(EnderDragonFireballHitEvent.getHandlerList())) return null;
        var event = new EnderDragonFireballHitEvent(fireball, targets, areaEffectCloud);
        manager.callEvent(event);
        return event;
    }

    static EnderDragonFlameEvent enderDragonFlame(PluginManager manager, EnderDragon enderDragon,
            AreaEffectCloud areaEffectCloud) {
        if (!listening(EnderDragonFlameEvent.getHandlerList())) return null;
        var event = new EnderDragonFlameEvent(enderDragon, areaEffectCloud);
        manager.callEvent(event);
        return event;
    }

    static EnderDragonShootFireballEvent enderDragonShootFireball(PluginManager manager, EnderDragon entity,
            DragonFireball fireball) {
        if (!listening(EnderDragonShootFireballEvent.getHandlerList())) return null;
        var event = new EnderDragonShootFireballEvent(entity, fireball);
        manager.callEvent(event);
        return event;
    }

    static String dragonFireballLaunch(PluginManager manager, World world, int fireballId,
            int dragonId, ByteBuffer data) {
        if (fireballId <= 0 || fireballId == dragonId
                || data.remaining() != MobSnapshot.LENGTH + 2 * Long.BYTES + 6 * Double.BYTES + 2 * Float.BYTES) {
            return "allow";
        }
        var level = RustWorld.liveLevel(world);
        var host = level == null ? null : level.host();
        if (host == null || MobSnapshot.current.get() != null) return "allow";
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            var uuid = input.readUUID();
            var location = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
            var velocity = new org.bukkit.util.Vector(input.readDouble(), input.readDouble(), input.readDouble());
            location.setYaw(input.readFloat());
            location.setPitch(input.readFloat());
            location.checkFinite();
            velocity.checkFinite();
            var dragon = MobSnapshot.dragonLaunch(host, dragonId, input, location);
            if (dragon == null) return "allow";
            var fireball = dragonFireball(fireballId, uuid, location, velocity, dragon, dragon.getUniqueId(), false);
            MobSnapshot.current.set(dragon);
            var event = enderDragonShootFireball(manager, dragon, fireball);
            return event != null && event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static DragonFireball dragonFireball(int fireballId, java.util.UUID uuid, Location location,
            Vector velocity, org.bukkit.projectiles.ProjectileSource shooter, java.util.UUID owner, boolean inWorld) {
        var world = location.getWorld();
        return RustWorld.adapter(DragonFireball.class, (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> fireballId;
            case "getUniqueId" -> uuid;
            case "getType" -> org.bukkit.entity.EntityType.DRAGON_FIREBALL;
            case "getWorld" -> world;
            case "getShooter" -> shooter;
            case "getOwnerUniqueId" -> owner;
            case "getVelocity", "getDirection", "getAcceleration", "getPower" -> velocity.clone();
            case "getX" -> location.getX();
            case "getY" -> location.getY();
            case "getZ" -> location.getZ();
            case "getYaw" -> location.getYaw();
            case "getPitch" -> location.getPitch();
            case "getLocation" -> {
                if (args == null) yield location.clone();
                var destination = (Location) args[0];
                if (destination == null) yield null;
                destination.setWorld(world);
                destination.setYaw(location.getYaw());
                destination.setPitch(location.getPitch());
                yield destination.set(location.getX(), location.getY(), location.getZ());
            }
            case "isValid", "isInWorld" -> inWorld;
            case "isDead" -> false;
            default -> EntityAdapterDefaults.read(proxy, method, args);
        });
    }

    static EntityPathfindEvent entityPathfind(PluginManager manager, Entity entity, Location location,
            Entity targetEntity) {
        if (!listening(EntityPathfindEvent.getHandlerList())) return null;
        var event = new EntityPathfindEvent(entity, location, targetEntity);
        manager.callEvent(event);
        return event;
    }

    static String pathfind(LiveHost host, byte[] data, int length) {
        if (!listening(EntityPathfindEvent.getHandlerList())) return "allow";
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            var level = LiveHost.captured(host);
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            int targetId = input.readInt();
            if (!host.owns(level.world, x >> 4, z >> 4)) return "cancel";
            var target = targetId == -1 ? null : level.liveEntity(targetId);
            if (targetId != -1 && target == null) return "cancel";
            if (target != null) {
                var at = target.getLocation();
                if (at.getWorld() != level.world
                    || target instanceof Player player && !host.ownsEntity(player)
                    || !host.owns(level.world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) {
                    return "cancel";
                }
            }
            var source = MobSnapshot.animal(host, input, name -> switch (name) {
                case "getTarget" -> target instanceof LivingEntity living ? living : null;
                default -> throw new UnsupportedOperationException(name);
            });
            if (source.isDead() || input.isReadable()) return "cancel";
            MobSnapshot.current.set(source);
            var event = entityPathfind(host.manager, source, new Location(level.world, x, y, z), target);
            return event != null && event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static EntityTeleportEndGatewayEvent entityTeleportEndGateway(PluginManager manager, Entity entity,
            Location from, Location to, EndGateway gateway) {
        if (!listening(EntityTeleportEndGatewayEvent.getHandlerList())) return null;
        var event = new EntityTeleportEndGatewayEvent(entity, from, to, gateway);
        manager.callEvent(event);
        return event;
    }

    static EntityZapEvent entityZap(PluginManager manager, Entity entity, LightningStrike bolt,
            Entity replacementEntity) {
        if (!listening(EntityZapEvent.getHandlerList())) return null;
        var event = new EntityZapEvent(entity, bolt, replacementEntity);
        manager.callEvent(event);
        return event;
    }

    static ExperienceOrbMergeEvent experienceOrbMerge(PluginManager manager, ExperienceOrb mergeTarget,
            ExperienceOrb mergeSource) {
        if (!listening(ExperienceOrbMergeEvent.getHandlerList())) return null;
        var event = new ExperienceOrbMergeEvent(mergeTarget, mergeSource);
        manager.callEvent(event);
        return event;
    }

    static PlayerNaturallySpawnCreaturesEvent playerNaturallySpawnCreatures(PluginManager manager, Player player,
            byte radius) {
        if (!listening(PlayerNaturallySpawnCreaturesEvent.getHandlerList())) return null;
        var event = new PlayerNaturallySpawnCreaturesEvent(player, radius);
        manager.callEvent(event);
        return event;
    }

    private static String dispatchSlimeGoal(LiveHost host, RustWorld level, int subtype, ByteBuffer data) {
        int expected = 1 + 2 * Integer.BYTES + MobSnapshot.LENGTH + (subtype == 23 ? Float.BYTES : 0);
        if (data.remaining() != expected || MobSnapshot.current.get() != null) return "cancel";
        int size = Byte.toUnsignedInt(data.get());
        int targetId = data.getInt();
        float yaw = subtype == 23 ? data.getFloat() : 0;
        if (size == 0 || !Float.isFinite(yaw)) return "cancel";
        var candidate = targetId > 0 ? level.liveEntity(targetId) : null;
        LivingEntity target = null;
        if (candidate instanceof LivingEntity living && living.getWorld() == level.world
                && (!(living instanceof Player player) || host.ownsEntity(player))) {
            var at = living.getLocation();
            if (host.owns(level.world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) target = living;
        }
        if (subtype == 20 && target == null) return "cancel";
        final LivingEntity selected = target;
        var input = new FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data));
        try {
            var mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "getSize" -> size;
                case "getTarget" -> selected;
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(mob instanceof AbstractCubeMob cube) || mob.isDead() || mob.getWorld() != level.world
                    || (selected != null && selected.getEntityId() == cube.getEntityId())) return "cancel";
            MobSnapshot.current.set(mob);
            return switch (subtype) {
                case 20 -> decision(slimeTargetLivingEntity(host.manager, cube, selected));
                case 21 -> decision(slimeSwim(host.manager, cube));
                case 22 -> decision(slimeWander(host.manager, cube));
                case 23 -> {
                    var event = slimeChangeDirection(host.manager, cube, yaw);
                    if (event == null) yield "allow";
                    yield event.isCancelled() || !Float.isFinite(event.getNewYaw())
                        ? "cancel" : "yaw " + event.getNewYaw();
                }
                default -> "cancel";
            };
        } catch (IllegalArgumentException | IllegalStateException invalid) {
            return "cancel";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static SlimeChangeDirectionEvent slimeChangeDirection(PluginManager manager, AbstractCubeMob cubeMob, float yaw) {
        if (!listening(SlimeChangeDirectionEvent.getHandlerList())) return null;
        var event = new SlimeChangeDirectionEvent(cubeMob, yaw);
        manager.callEvent(event);
        return event;
    }

    static SlimePathfindEvent slimePathfind(PluginManager manager, AbstractCubeMob cubeMob) {
        if (!listening(SlimePathfindEvent.getHandlerList())) return null;
        var event = new SlimePathfindEvent(cubeMob);
        manager.callEvent(event);
        return event;
    }

    static SlimeSwimEvent slimeSwim(PluginManager manager, AbstractCubeMob cubeMob) {
        if (!listening(SlimeSwimEvent.getHandlerList())) return null;
        var event = new SlimeSwimEvent(cubeMob);
        manager.callEvent(event);
        return event;
    }

    static SlimeTargetLivingEntityEvent slimeTargetLivingEntity(PluginManager manager, AbstractCubeMob cubeMob,
            LivingEntity target) {
        if (!listening(SlimeTargetLivingEntityEvent.getHandlerList())) return null;
        var event = new SlimeTargetLivingEntityEvent(cubeMob, target);
        manager.callEvent(event);
        return event;
    }

    static SlimeWanderEvent slimeWander(PluginManager manager, AbstractCubeMob cubeMob) {
        if (!listening(SlimeWanderEvent.getHandlerList())) return null;
        var event = new SlimeWanderEvent(cubeMob);
        manager.callEvent(event);
        return event;
    }

    static IllegalPacketEvent illegalPacket(PluginManager manager, Player player, String type, String kickMessage,
            Exception e) {
        if (!listening(IllegalPacketEvent.getHandlerList())) return null;
        var event = new IllegalPacketEvent(player, type, kickMessage, e);
        manager.callEvent(event);
        return event;
    }

    static PlayerArmorChangeEvent playerArmorChange(PluginManager manager, Player player,
            PlayerArmorChangeEvent.SlotType slotType, ItemStack oldItem, ItemStack newItem) {
        if (!listening(PlayerArmorChangeEvent.getHandlerList())) return null;
        var event = new PlayerArmorChangeEvent(player, slotType, oldItem, newItem);
        manager.callEvent(event);
        return event;
    }

    static PlayerClientOptionsChangeEvent playerClientOptionsChange(PluginManager manager, Player player,
            Map<ClientOption<?>, ?> options) {
        if (!listening(PlayerClientOptionsChangeEvent.getHandlerList())) return null;
        var event = new PlayerClientOptionsChangeEvent(player, options);
        manager.callEvent(event);
        return event;
    }

    static PlayerHandshakeEvent playerHandshake(PluginManager manager, String originalHandshake,
            String originalSocketAddressHostname, boolean cancelled) {
        if (!listening(PlayerHandshakeEvent.getHandlerList())) return null;
        var event = new PlayerHandshakeEvent(originalHandshake, originalSocketAddressHostname, cancelled);
        manager.callEvent(event);
        return event;
    }

    static PlayerReadyArrowEvent playerReadyArrow(PluginManager manager, Player player, ItemStack bow,
            ItemStack arrow) {
        if (!listening(PlayerReadyArrowEvent.getHandlerList())) return null;
        var event = new PlayerReadyArrowEvent(player, bow, arrow);
        manager.callEvent(event);
        return event;
    }

    static PlayerTeleportEndGatewayEvent playerTeleportEndGateway(PluginManager manager, Player player,
            Location from, Location to, EndGateway gateway) {
        if (!listening(PlayerTeleportEndGatewayEvent.getHandlerList())) return null;
        var event = new PlayerTeleportEndGatewayEvent(player, from, to, gateway);
        manager.callEvent(event);
        return event;
    }

    static PlayerUseUnknownEntityEvent playerUseUnknownEntity(PluginManager manager, Player player, int entityId,
            boolean attack, EquipmentSlot hand, Vector clickedPosition) {
        if (!listening(PlayerUseUnknownEntityEvent.getHandlerList())) return null;
        var event = new PlayerUseUnknownEntityEvent(player, entityId, attack, hand, clickedPosition);
        manager.callEvent(event);
        return event;
    }

    static FillProfileEvent fillProfile(PluginManager manager, PlayerProfile profile) {
        if (!listening(FillProfileEvent.getHandlerList())) return null;
        var event = new FillProfileEvent(profile);
        manager.callEvent(event);
        return event;
    }

    static LookupProfileEvent lookupProfile(PluginManager manager, PlayerProfile profile) {
        if (!listening(LookupProfileEvent.getHandlerList())) return null;
        var event = new LookupProfileEvent(profile);
        manager.callEvent(event);
        return event;
    }

    static PreFillProfileEvent preFillProfile(PluginManager manager, PlayerProfile profile) {
        if (!listening(PreFillProfileEvent.getHandlerList())) return null;
        var event = new PreFillProfileEvent(profile);
        manager.callEvent(event);
        return event;
    }

    static PreLookupProfileEvent preLookupProfile(PluginManager manager, String name) {
        if (!listening(PreLookupProfileEvent.getHandlerList())) return null;
        var event = new PreLookupProfileEvent(name);
        manager.callEvent(event);
        return event;
    }

    static ProfileWhitelistVerifyEvent profileWhitelistVerify(PluginManager manager, PlayerProfile profile,
            boolean whitelistEnabled, boolean whitelisted, boolean isOp, Component kickMessage) {
        if (!listening(ProfileWhitelistVerifyEvent.getHandlerList())) return null;
        var event = new ProfileWhitelistVerifyEvent(profile, whitelistEnabled, whitelisted, isOp, kickMessage);
        manager.callEvent(event);
        return event;
    }

    static GS4QueryEvent gs4Query(PluginManager manager, GS4QueryEvent.QueryType queryType,
            InetAddress querierAddress, GS4QueryEvent.QueryResponse response) {
        if (!listening(GS4QueryEvent.getHandlerList())) return null;
        var event = new GS4QueryEvent(queryType, querierAddress, response);
        manager.callEvent(event);
        return event;
    }

    static PaperServerListPingEvent paperServerListPing(PluginManager manager, StatusClient client, Component motd,
            int numPlayers, int maxPlayers, String version, int protocolVersion, CachedServerIcon favicon) {
        if (!listening(PaperServerListPingEvent.getHandlerList())) return null;
        var event = new PaperServerListPingEvent(
            client, motd, numPlayers, maxPlayers, version, protocolVersion, favicon);
        manager.callEvent(event);
        return event;
    }

    static ServerExceptionEvent serverException(PluginManager manager, ServerException exception) {
        if (!listening(ServerExceptionEvent.getHandlerList())) return null;
        var event = new ServerExceptionEvent(exception);
        manager.callEvent(event);
        return event;
    }

    static LootableInventoryReplenishEvent lootableInventoryReplenish(PluginManager manager, Player player,
            LootableInventory inventory) {
        if (!listening(LootableInventoryReplenishEvent.getHandlerList())) return null;
        var event = new LootableInventoryReplenishEvent(player, inventory);
        manager.callEvent(event);
        return event;
    }

    static BellRevealRaiderEvent bellRevealRaider(PluginManager manager, Block bell, Raider raider) {
        if (!listening(BellRevealRaiderEvent.getHandlerList())) return null;
        var event = new BellRevealRaiderEvent(bell, raider);
        manager.callEvent(event);
        return event;
    }

    static BlockBreakProgressUpdateEvent blockBreakProgressUpdate(PluginManager manager, Block block,
            float progress, Entity entity) {
        if (!listening(BlockBreakProgressUpdateEvent.getHandlerList())) return null;
        var event = new BlockBreakProgressUpdateEvent(block, progress, entity);
        manager.callEvent(event);
        return event;
    }

    static BlockLockCheckEvent blockLockCheck(PluginManager manager, Block block, Player player,
            Component lockedMessage, Sound lockedSound) {
        if (!listening(BlockLockCheckEvent.getHandlerList())) return null;
        var event = new BlockLockCheckEvent(block, player, lockedMessage, lockedSound);
        manager.callEvent(event);
        return event;
    }

    static PlayerCodeOfConductSendEvent playerCodeOfConductSend(PluginManager manager,
            PlayerConfigurationConnection connection, String codeOfConduct) {
        if (!listening(PlayerCodeOfConductSendEvent.getHandlerList())) return null;
        var event = new PlayerCodeOfConductSendEvent(connection, codeOfConduct);
        manager.callEvent(event);
        return event;
    }

    static PlayerConnectionReconfigureEvent playerConnectionReconfigure(PluginManager manager,
            PlayerConfigurationConnection connection) {
        if (!listening(PlayerConnectionReconfigureEvent.getHandlerList())) return null;
        var event = new PlayerConnectionReconfigureEvent(connection);
        manager.callEvent(event);
        return event;
    }

    static String smashAttack(LiveHost host, Player attacker, byte[] data) {
        if (!listening(EntityAttemptSmashAttackEvent.getHandlerList())
            || MobSnapshot.current.get() != null || EffectEvents.nonMobActor.get() != null) return "default";
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(
            io.netty.buffer.Unpooled.wrappedBuffer(data), org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int original = input.readUnsignedByte();
            int snapshot = input.readUnsignedByte();
            var mace = net.minecraft.world.item.ItemStack.STREAM_CODEC.decode(input);
            if (original > 1 || snapshot > 1 || !mace.is(net.minecraft.world.item.Items.MACE)
                || input.readableBytes() != 4 + snapshot * MobSnapshot.LENGTH) return "default";
            LivingEntity target;
            if (snapshot == 1) {
                target = MobSnapshot.effectActor(host, input, null);
                if (target instanceof org.bukkit.entity.Mob mob) MobSnapshot.current.set(mob);
                else EffectEvents.nonMobActor.set(target);
            } else {
                int id = input.readInt();
                if (id <= 0 || id == attacker.getEntityId()) return "default";
                target = host.onlinePlayers().stream().filter(player -> player.getEntityId() == id
                    && player.getWorld() == attacker.getWorld()).findFirst().orElse(null);
                if (target == null) return "default";
            }
            var event = entityAttemptSmashAttack(host.manager, attacker, target,
                org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(mace), original == 1);
            if (event == null) return "default";
            return switch (event.getResult()) {
                case ALLOW -> "allow";
                case DENY -> "deny";
                case DEFAULT -> "default";
            };
        } finally {
            EffectEvents.nonMobActor.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static EntityAttemptSmashAttackEvent entityAttemptSmashAttack(PluginManager manager, LivingEntity attacker,
            LivingEntity target, ItemStack weapon, boolean originalResult) {
        if (!listening(EntityAttemptSmashAttackEvent.getHandlerList())) return null;
        var event = new EntityAttemptSmashAttackEvent(attacker, target, weapon, originalResult);
        manager.callEvent(event);
        return event;
    }

    static EntityEquipmentChangedEvent entityEquipmentChanged(PluginManager manager, LivingEntity entity,
            Map<EquipmentSlot, EntityEquipmentChangedEvent.EquipmentChange> equipmentChanges) {
        if (!listening(EntityEquipmentChangedEvent.getHandlerList())) return null;
        var event = new EntityEquipmentChangedEvent(entity, equipmentChanges);
        manager.callEvent(event);
        return event;
    }

    static String entityLand(PluginManager manager, Entity entity, byte[] payload) {
        if (!listening(EntityLandEvent.getHandlerList())) return "allow";
        var input = java.nio.ByteBuffer.wrap(payload);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        double fallDistance = input.getDouble();
        var event = new EntityLandEvent(entity, entity.getWorld().getBlockAt(x, y, z), fallDistance);
        manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "land " + event.getFallDistance();
    }

    static EntityLoadCrossbowEvent entityLoadCrossbow(PluginManager manager, LivingEntity entity,
            ItemStack crossbow, EquipmentSlot hand) {
        if (!listening(EntityLoadCrossbowEvent.getHandlerList())) return null;
        var event = new EntityLoadCrossbowEvent(entity, crossbow, hand);
        manager.callEvent(event);
        return event;
    }

    static EntityLungeEvent entityLunge(PluginManager manager, LivingEntity entity, int lungePower) {
        if (!listening(EntityLungeEvent.getHandlerList())) return null;
        var event = new EntityLungeEvent(entity, lungePower);
        manager.callEvent(event);
        return event;
    }

    static EntityPushedByEntityAttackEvent entityPushedByEntityAttack(PluginManager manager, Entity entity,
            EntityKnockbackEvent.Cause cause, Entity pushedBy, Vector knockback) {
        if (!listening(EntityPushedByEntityAttackEvent.getHandlerList())) return null;
        var event = new EntityPushedByEntityAttackEvent(entity, cause, pushedBy, knockback);
        manager.callEvent(event);
        return event;
    }

    static FishHookStateChangeEvent fishHookStateChange(PluginManager manager, FishHook entity,
            FishHook.HookState newHookState) {
        if (!listening(FishHookStateChangeEvent.getHandlerList())) return null;
        var event = new FishHookStateChangeEvent(entity, newHookState);
        manager.callEvent(event);
        return event;
    }

    static SulfurCubeSwallowItemEvent sulfurCubeSwallowItem(PluginManager manager, SulfurCube sulfurCube,
            Player player, ItemStack oldItem, ItemStack newItem) {
        if (!listening(SulfurCubeSwallowItemEvent.getHandlerList())) return null;
        var event = new SulfurCubeSwallowItemEvent(sulfurCube, player, oldItem, newItem);
        manager.callEvent(event);
        return event;
    }

    static TameableDeathMessageEvent tameableDeathMessage(PluginManager manager, Tameable tameable,
            Component deathMessage) {
        if (!listening(TameableDeathMessageEvent.getHandlerList())) return null;
        var event = new TameableDeathMessageEvent(tameable, deathMessage);
        manager.callEvent(event);
        return event;
    }

    static AsyncChatCommandDecorateEvent chatCommandDecorate(PluginManager manager, Player player,
            Component originalMessage) {
        if (!listening(AsyncChatCommandDecorateEvent.getHandlerList())) return null;
        var event = new AsyncChatCommandDecorateEvent(player, originalMessage);
        manager.callEvent(event);
        return event;
    }

    static CartographyItemEvent cartographyItem(PluginManager manager, InventoryView view,
            InventoryType.SlotType type, int slot, ClickType click, InventoryAction action, int key) {
        if (!listening(CartographyItemEvent.getHandlerList())) return null;
        var event = new CartographyItemEvent(view, type, slot, click, action, key);
        manager.callEvent(event);
        return event;
    }

    static ChatEvent chat(PluginManager manager, Player player, Set<Audience> viewers, ChatRenderer renderer,
            Component message, Component originalMessage, SignedMessage signedMessage, boolean cancelled) {
        if (!listening(ChatEvent.getHandlerList())) return null;
        var event = new ChatEvent(player, viewers, renderer, message, originalMessage, signedMessage);
        event.setCancelled(cancelled);
        manager.callEvent(event);
        return event;
    }

    static PlayerAdvancementCriterionRevokeEvent playerAdvancementCriterionRevoke(PluginManager manager,
            Player player, Advancement advancement, String criterion) {
        if (!listening(PlayerAdvancementCriterionRevokeEvent.getHandlerList())) return null;
        var event = new PlayerAdvancementCriterionRevokeEvent(player, advancement, criterion);
        manager.callEvent(event);
        return event;
    }

    static PlayerAdvancementRevokeEvent playerAdvancementRevoke(PluginManager manager, Player player,
            Advancement advancement) {
        if (!listening(PlayerAdvancementRevokeEvent.getHandlerList())) return null;
        var event = new PlayerAdvancementRevokeEvent(player, advancement);
        manager.callEvent(event);
        return event;
    }

    static PlayerFailMoveEvent playerFailMove(PluginManager manager, Player player,
            PlayerFailMoveEvent.FailReason failReason, boolean allowed, boolean logWarning, Location from,
            Location to) {
        if (!listening(PlayerFailMoveEvent.getHandlerList())) return null;
        var event = new PlayerFailMoveEvent(player, failReason, allowed, logWarning, from, to);
        manager.callEvent(event);
        return event;
    }

    static PlayerLoomPatternSelectEvent playerLoomPatternSelect(PluginManager manager, Player player,
            LoomInventory loomInventory, PatternType patternType) {
        if (!listening(PlayerLoomPatternSelectEvent.getHandlerList())) return null;
        var event = new PlayerLoomPatternSelectEvent(player, loomInventory, patternType);
        manager.callEvent(event);
        return event;
    }

    static PlayerPurchaseEvent playerPurchase(PluginManager manager, Player player, Merchant merchant,
            MerchantRecipe trade, boolean rewardExp, boolean increaseTradeUses) {
        if (!listening(PlayerPurchaseEvent.getHandlerList())) return null;
        var event = new PlayerPurchaseEvent(player, merchant, trade, rewardExp, increaseTradeUses);
        manager.callEvent(event);
        return event;
    }

    static PlayerServerFullCheckEvent playerServerFullCheck(PluginManager manager, PlayerProfile profile,
            Component kickMessage, boolean shouldKick) {
        if (!listening(PlayerServerFullCheckEvent.getHandlerList())) return null;
        var event = new PlayerServerFullCheckEvent(profile, kickMessage, shouldKick);
        manager.callEvent(event);
        return event;
    }

    static void checkServerCapacity(PluginManager manager, PlayerLoginEvent login) {
        var previous = login.getResult();
        if ((previous != PlayerLoginEvent.Result.ALLOWED && previous != PlayerLoginEvent.Result.KICK_FULL)
                || !listening(PlayerServerFullCheckEvent.getHandlerList())) return;
        var event = playerServerFullCheck(manager, login.getPlayer().getPlayerProfile(), login.kickMessage(),
            previous == PlayerLoginEvent.Result.KICK_FULL);
        if (event == null) return;
        if (event.isAllowed()) login.allow();
        else login.disallow(PlayerLoginEvent.Result.KICK_FULL, event.kickMessage());
    }

    static PlayerSignCommandPreprocessEvent playerSignCommandPreprocess(PluginManager manager, Player player,
            String message, Set<Player> recipients, Sign sign, Side side) {
        if (!listening(PlayerSignCommandPreprocessEvent.getHandlerList())) return null;
        var event = new PlayerSignCommandPreprocessEvent(player, message, recipients, sign, side);
        manager.callEvent(event);
        return event;
    }

    static PlayerStonecutterRecipeSelectEvent playerStonecutterRecipeSelect(PluginManager manager, Player player,
            StonecutterInventory stonecutterInventory, StonecuttingRecipe stonecuttingRecipe) {
        if (!listening(PlayerStonecutterRecipeSelectEvent.getHandlerList())) return null;
        var event = new PlayerStonecutterRecipeSelectEvent(player, stonecutterInventory, stonecuttingRecipe);
        manager.callEvent(event);
        return event;
    }

    static PlayerToggleEntityAgeLockEvent playerToggleEntityAgeLock(PluginManager manager, Player player,
            LivingEntity entity, ItemStack item, EquipmentSlot hand, boolean ageLocked) {
        if (!listening(PlayerToggleEntityAgeLockEvent.getHandlerList())) return null;
        var event = new PlayerToggleEntityAgeLockEvent(player, entity, item, hand, ageLocked);
        manager.callEvent(event);
        return event;
    }

    static AsyncServerDataFixerRemoveBlockEntityEvent asyncServerDataFixerRemoveBlockEntity(PluginManager manager,
            Key worldKey, Key blockEntityType, BlockPosition blockPosition,
            PersistentDataContainerView persistentDataContainerView) {
        if (!listening(AsyncServerDataFixerRemoveBlockEntityEvent.getHandlerList())) return null;
        var event = new AsyncServerDataFixerRemoveBlockEntityEvent(
            worldKey, blockEntityType, blockPosition, persistentDataContainerView);
        manager.callEvent(event);
        return event;
    }

    static WhitelistStateUpdateEvent whitelistStateUpdate(PluginManager manager, PlayerProfile playerProfile,
            WhitelistStateUpdateEvent.WhitelistStatus status) {
        if (!listening(WhitelistStateUpdateEvent.getHandlerList())) return null;
        var event = new WhitelistStateUpdateEvent(playerProfile, status);
        manager.callEvent(event);
        return event;
    }

    static WorldGameRuleChangeEvent worldGameRuleChange(PluginManager manager, World world,
            CommandSender commandSender, GameRule<?> gameRule, String value) {
        if (!listening(WorldGameRuleChangeEvent.getHandlerList())) return null;
        var event = new PaperWorldGameRuleChangeEvent(world, commandSender, gameRule, value);
        manager.callEvent(event);
        return event;
    }

    static BellResonateEvent bellResonate(PluginManager manager, Block bell, List<LivingEntity> resonatedEntities) {
        if (!listening(BellResonateEvent.getHandlerList())) return null;
        var event = new BellResonateEvent(bell, resonatedEntities);
        manager.callEvent(event);
        return event;
    }

    static BlockShearEntityEvent blockShearEntity(PluginManager manager, Block dispenser, Entity sheared,
            ItemStack tool, List<ItemStack> drops) {
        if (!listening(BlockShearEntityEvent.getHandlerList())) return null;
        var event = new BlockShearEntityEvent(dispenser, sheared, tool, drops);
        manager.callEvent(event);
        return event;
    }

    static InventoryBlockStartEvent inventoryBlockStart(PluginManager manager, Block block, ItemStack source) {
        if (!listening(InventoryBlockStartEvent.getHandlerList())) return null;
        var event = new InventoryBlockStartEvent(block, source);
        manager.callEvent(event);
        return event;
    }

    static EnderDragonChangePhaseEvent enderDragonChangePhase(PluginManager manager, EnderDragon enderDragon,
            EnderDragon.Phase currentPhase, EnderDragon.Phase newPhase) {
        if (!listening(EnderDragonChangePhaseEvent.getHandlerList())) return null;
        var event = new EnderDragonChangePhaseEvent(enderDragon, currentPhase, newPhase);
        manager.callEvent(event);
        return event;
    }

    static EntityCreatePortalEvent entityCreatePortal(PluginManager manager, LivingEntity livingEntity,
            List<BlockState> blocks, PortalType type) {
        if (!listening(EntityCreatePortalEvent.getHandlerList())) return null;
        var event = new EntityCreatePortalEvent(livingEntity, blocks, type);
        manager.callEvent(event);
        return event;
    }

    static SheepDyeWoolEvent sheepDyeWool(PluginManager manager, Sheep sheep, DyeColor color, Player player) {
        if (!listening(SheepDyeWoolEvent.getHandlerList())) return null;
        var event = new SheepDyeWoolEvent(sheep, color, player);
        manager.callEvent(event);
        return event;
    }

    static SheepRegrowWoolEvent sheepRegrowWool(PluginManager manager, Sheep sheep) {
        if (!listening(SheepRegrowWoolEvent.getHandlerList())) return null;
        var event = new SheepRegrowWoolEvent(sheep);
        manager.callEvent(event);
        return event;
    }

    static String striderTemperature(LiveHost host, byte[] data, int length) {
        if (!listening(StriderTemperatureChangeEvent.getHandlerList())) return "allow";
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length));
        try {
            int shivering = input.readUnsignedByte();
            var entity = MobSnapshot.animal(host, input, method -> switch (method) {
                case "isShivering" -> shivering == 0;
                default -> throw new UnsupportedOperationException(method);
            });
            if (shivering > 1 || !(entity instanceof Strider strider)
                    || strider.isDead() || input.isReadable()) return "cancel";
            MobSnapshot.current.set(entity);
            var event = striderTemperatureChange(host.manager, strider, shivering == 1);
            return event == null || !event.isCancelled() ? "allow" : "cancel";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static StriderTemperatureChangeEvent striderTemperatureChange(PluginManager manager, Strider strider,
            boolean shivering) {
        if (!listening(StriderTemperatureChangeEvent.getHandlerList())) return null;
        var event = new StriderTemperatureChangeEvent(strider, shivering);
        manager.callEvent(event);
        return event;
    }

    static InventoryEvent inventory(PluginManager manager, InventoryView transaction) {
        if (!listening(InventoryEvent.getHandlerList())) return null;
        var event = new InventoryEvent(transaction);
        manager.callEvent(event);
        return event;
    }

    static PrepareInventoryResultEvent prepareInventoryResult(PluginManager manager, InventoryView inventory,
            ItemStack result) {
        if (!listening(PrepareInventoryResultEvent.getHandlerList())) return null;
        var event = new PrepareInventoryResultEvent(inventory, result);
        manager.callEvent(event);
        return event;
    }

    static AsyncPlayerChatPreviewEvent asyncPlayerChatPreview(PluginManager manager, boolean async, Player player,
            String message, Set<Player> players) {
        if (!listening(AsyncPlayerChatPreviewEvent.getHandlerList())) return null;
        var event = new AsyncPlayerChatPreviewEvent(async, player, message, players);
        manager.callEvent(event);
        return event;
    }

    static PlayerChatEvent playerChat(PluginManager manager, Player player, String message, String format,
            Set<Player> recipients, boolean cancelled) {
        if (!listening(PlayerChatEvent.getHandlerList())) return null;
        var event = new PlayerChatEvent(player, message, format, recipients);
        event.setCancelled(cancelled);
        manager.callEvent(event);
        return event;
    }

    static PlayerChatTabCompleteEvent playerChatTabComplete(PluginManager manager, Player player, String message,
            Collection<String> completions) {
        if (!listening(PlayerChatTabCompleteEvent.getHandlerList())) return null;
        var event = new PlayerChatTabCompleteEvent(player, message, completions);
        manager.callEvent(event);
        return event;
    }

    static PlayerItemBreakEvent playerItemBreak(PluginManager manager, Player player, ItemStack brokenItem) {
        if (!listening(PlayerItemBreakEvent.getHandlerList())) return null;
        var event = new PlayerItemBreakEvent(player, brokenItem);
        manager.callEvent(event);
        return event;
    }

    static AsyncStructureGenerateEvent asyncStructureGenerate(PluginManager manager, World world, boolean async,
            AsyncStructureGenerateEvent.Cause cause, Structure structure, BoundingBox boundingBox, int chunkX,
            int chunkZ) {
        if (!listening(AsyncStructureGenerateEvent.getHandlerList())) return null;
        var event = new AsyncStructureGenerateEvent(world, async, cause, structure, boundingBox, chunkX, chunkZ);
        manager.callEvent(event);
        return event;
    }

    private static final int STRUCTURE_ENTITY_LIMIT = 256 * 1024;
    private static final java.util.concurrent.atomic.AtomicInteger placementIds = new java.util.concurrent.atomic.AtomicInteger();
    private static final java.util.concurrent.ConcurrentHashMap<Integer, StructureWrite> placements =
        new java.util.concurrent.ConcurrentHashMap<>();

    static String structurePlacement(LiveHost host, ByteBuffer input) throws Throwable {
        int op = Byte.toUnsignedInt(input.get());
        if (op == 0) {
            if (!listening(AsyncStructureGenerateEvent.getHandlerList())) return "allow";
            var level = host.worlds.level(Byte.toUnsignedInt(input.get()));
            if (level == null) return "allow";
            boolean command = input.get() != 0;
            int chunkX = input.getInt(), chunkZ = input.getInt();
            var bounds = new BoundingBox(input.getInt(), input.getInt(), input.getInt(),
                input.getInt(), input.getInt(), input.getInt());
            var name = java.nio.charset.StandardCharsets.US_ASCII.decode(input).toString();
            var event = asyncStructureGenerate(host.manager, level.world, true,
                command ? AsyncStructureGenerateEvent.Cause.COMMAND : AsyncStructureGenerateEvent.Cause.WORLD_GENERATION,
                StructureEvents.structure(name),
                bounds, chunkX, chunkZ);
            if (event == null) return "allow";
            var placement = new StructureWrite(host, event);
            int flags = (placement.blocks.isEmpty() ? 0 : 1) | (placement.entities.isEmpty() ? 0 : 2);
            if (flags == 0) return "allow";
            int id = placementIds.incrementAndGet();
            placements.put(id, placement);
            return id + " " + flags;
        }
        int id = input.getInt();
        if (op == 3) {
            var placement = placements.remove(id);
            if (placement != null) placement.closed = true;
            return "allow";
        }
        var placement = placements.get(id);
        if (placement == null || placement.host != host) return "allow";
        placement.active = Thread.currentThread();
        try {
            String reply = switch (op) {
                case 1 -> placement.block(input);
                case 2 -> placement.entity(input);
                default -> "allow";
            };
            return placement.withEdits(reply);
        } finally {
            placement.writes.clear();
            placement.active = null;
        }
    }

    private static final class StructureWrite {
        private final LiveHost host;
        private final World world;
        private final int minX, minY, minZ, maxY;
        private final List<org.bukkit.util.BlockTransformer> blocks;
        private final List<org.bukkit.util.EntityTransformer> entities;
        private final org.bukkit.generator.LimitedRegion region;
        private final java.util.Map<net.minecraft.core.BlockPos, BlockState> writes = new java.util.LinkedHashMap<>();
        private volatile Thread active;
        private volatile boolean closed;

        StructureWrite(LiveHost host, AsyncStructureGenerateEvent event) {
            this.host = host;
            world = event.getWorld();
            var bounds = event.getBoundingBox();
            boolean command = event.getCause() == AsyncStructureGenerateEvent.Cause.COMMAND;
            minX = (event.getChunkX() << 4) - 16;
            minY = (int) bounds.getMinY() - (command ? 0 : 1);
            minZ = (event.getChunkZ() << 4) - 16;
            maxY = (int) bounds.getMaxY() - (command ? 1 : 0);
            blocks = List.copyOf(event.getBlockTransformers().values());
            entities = List.copyOf(event.getEntityTransformers().values());
            region = (org.bukkit.generator.LimitedRegion) java.lang.reflect.Proxy.newProxyInstance(
                org.bukkit.generator.LimitedRegion.class.getClassLoader(),
                new Class<?>[]{org.bukkit.generator.LimitedRegion.class}, this::regionMethod);
        }

        private boolean contains(int x, int y, int z) {
            return x >= minX && x < minX + 48 && y >= minY && y <= maxY && z >= minZ && z < minZ + 48;
        }

        private net.minecraft.world.level.block.state.BlockState read(int x, int y, int z) throws Throwable {
            if (!contains(x, y, z)) throw new IllegalArgumentException("Block outside structure region");
            var edit = writes.get(new net.minecraft.core.BlockPos(x, y, z));
            if (edit != null) return nativeState(edit);
            int state = host.structureBlock(x - minX, y - minY, z - minZ);
            if (state < 0) throw new IllegalStateException("Structure region is unavailable");
            return net.minecraft.world.level.block.Block.stateById(state);
        }

        private static net.minecraft.world.level.block.state.BlockState nativeState(BlockState state) {
            return ((org.bukkit.craftbukkit.block.data.CraftBlockData) state.getBlockData()).getState();
        }

        private BlockState state(int x, int y, int z, net.minecraft.world.level.block.state.BlockState data) {
            return state(x, y, z, data, null);
        }

        private BlockState state(int x, int y, int z, net.minecraft.world.level.block.state.BlockState data,
                net.minecraft.nbt.CompoundTag tag) {
            var pos = new net.minecraft.core.BlockPos(x, y, z);
            var registry = org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry();
            var tile = tag == null ? null : net.minecraft.world.level.block.entity.BlockEntity.loadStatic(pos, data, tag, registry);
            return org.bukkit.craftbukkit.block.CraftBlockStates.getBlockState(world,
                pos, data, tile);
        }

        private Object regionMethod(Object proxy, java.lang.reflect.Method method, Object[] args) throws Throwable {
            if (closed || active != Thread.currentThread()) {
                throw new IllegalStateException("Structure region is only available during its transformer");
            }
            String name = method.getName();
            switch (name) {
                case "getBuffer": return 16;
                case "getWorld": return world;
                case "getCenterChunkX": return (minX + 16) >> 4;
                case "getCenterChunkZ": return (minZ + 16) >> 4;
                case "getEntities", "getLivingEntities", "getTileEntities": return List.of();
                case "setBlockData", "setType", "setBlockState": {
                    if (method.isDefault()) return java.lang.reflect.InvocationHandler.invokeDefault(proxy, method, args);
                    int x = (int) args[0], y = (int) args[1], z = (int) args[2];
                    if (!contains(x, y, z)) throw new IllegalArgumentException("Block outside structure region");
                    BlockState edit;
                    if (args[3] instanceof BlockState snapshot) {
                        edit = snapshot.copy(new Location(world, x, y, z));
                    } else {
                        var data = args[3] instanceof org.bukkit.Material material ? material.createBlockData() : args[3];
                        edit = state(x, y, z, ((org.bukkit.craftbukkit.block.data.CraftBlockData) data).getState());
                    }
                    writes.put(new net.minecraft.core.BlockPos(x, y, z), edit);
                    return null;
                }
                case "getHighestBlockYAt": {
                    int x = args[0] instanceof Location loc ? loc.getBlockX() : (int) args[0];
                    int z = args[0] instanceof Location loc ? loc.getBlockZ() : (int) args[1];
                    var heightMap = args[args.length - 1] instanceof org.bukkit.HeightMap map
                        ? map : org.bukkit.HeightMap.MOTION_BLOCKING;
                    var nms = org.bukkit.craftbukkit.CraftHeightMap.toNMS(heightMap);
                    for (int y = maxY; y >= minY; y--) {
                        if (nms.isOpaque().test(read(x, y, z))) return y;
                    }
                    return minY;
                }
                case "getBlockData", "getType", "getBlockState", "isInRegion": {
                    int x, y, z;
                    if (args[0] instanceof Location loc) {
                        x = loc.getBlockX();
                        y = loc.getBlockY();
                        z = loc.getBlockZ();
                    } else if (args[0] instanceof org.bukkit.util.Vector vector) {
                        x = vector.getBlockX();
                        y = vector.getBlockY();
                        z = vector.getBlockZ();
                    } else {
                        x = (int) args[0];
                        y = (int) args[1];
                        z = (int) args[2];
                    }
                    if (name.equals("isInRegion")) return contains(x, y, z);
                    var data = read(x, y, z);
                    return switch (name) {
                        case "getBlockData" -> data.asBlockData();
                        case "getType" -> data.asBlockData().getMaterial();
                        default -> {
                            var edit = writes.get(new net.minecraft.core.BlockPos(x, y, z));
                            yield edit == null ? state(x, y, z, data) : edit.copy();
                        }
                    };
                }
                default:
                    if (method.isDefault()) return java.lang.reflect.InvocationHandler.invokeDefault(proxy, method, args);
                    throw new UnsupportedOperationException(name + " in a structure transformer");
            }
        }

        String block(ByteBuffer input) throws Throwable {
            int x = input.getInt(), y = input.getInt(), z = input.getInt(), raw = input.getInt();
            var proposed = net.minecraft.world.level.block.Block.stateById(raw);
            var tag = input.hasRemaining() ? readTag(input) : null;
            var original = state(x, y, z, proposed, tag);
            var previous = state(x, y, z, read(x, y, z));
            BlockState current = original.copy();
            for (var transformer : blocks) {
                var snapshots = new org.bukkit.util.BlockTransformer.TransformationState() {
                    private BlockState originalCopy, previousCopy;
                    public BlockState getOriginal() {
                        if (originalCopy == null) originalCopy = original.copy();
                        return originalCopy;
                    }
                    public BlockState getWorld() {
                        if (previousCopy == null) previousCopy = previous.copy();
                        return previousCopy;
                    }
                };
                current = java.util.Objects.requireNonNull(transformer.transform(region, x, y, z, current, snapshots));
            }
            var result = nativeState(current);
            var reply = Integer.toString(net.minecraft.world.level.block.Block.getId(result));
            if (!result.hasBlockEntity()) return tag == null ? reply : reply + " -";
            if (current instanceof org.bukkit.craftbukkit.block.CraftBlockEntityState<?> tile) {
                var edited = tile.getSnapshotNBT();
                if (original instanceof org.bukkit.craftbukkit.block.CraftBlockEntityState<?> before
                    && result.is(proposed.getBlock())) {
                    var saved = before.getSnapshotNBT();
                    if (saved.equals(edited) && tag != null) return reply;
                    if (tag != null) edited = mergeTag(tag, saved, edited);
                }
                var encoded = encodeTag(edited, STRUCTURE_ENTITY_LIMIT / 2);
                if (encoded != null) return reply + " " + encoded;
            }
            return reply;
        }

        private static net.minecraft.nbt.CompoundTag readTag(ByteBuffer input) throws java.io.IOException {
            var bytes = new byte[input.remaining()];
            input.get(bytes);
            return (net.minecraft.nbt.CompoundTag) net.minecraft.nbt.NbtIo.readAnyTag(
                new java.io.DataInputStream(new java.io.ByteArrayInputStream(bytes)),
                net.minecraft.nbt.NbtAccounter.create(STRUCTURE_ENTITY_LIMIT));
        }

        private static String encodeTag(net.minecraft.nbt.CompoundTag tag, int limit) throws java.io.IOException {
            var output = new java.io.ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.writeAnyTag(tag, new java.io.DataOutputStream(output));
            return output.size() < limit ? java.util.HexFormat.of().formatHex(output.toByteArray()) : null;
        }

        private String withEdits(String reply) throws java.io.IOException {
            if (writes.isEmpty()) return reply;
            var edits = new net.minecraft.nbt.ListTag();
            for (var entry : writes.entrySet()) {
                var pos = entry.getKey();
                var edit = entry.getValue();
                var state = nativeState(edit);
                var record = new net.minecraft.nbt.CompoundTag();
                record.putIntArray("pos", new int[]{pos.getX(), pos.getY(), pos.getZ()});
                record.putInt("state", net.minecraft.world.level.block.Block.getId(state));
                if (state.hasBlockEntity() && edit instanceof org.bukkit.craftbukkit.block.CraftBlockEntityState<?> tile) {
                    record.put("data", tile.getSnapshotNBT());
                }
                edits.add(record);
            }
            var result = new net.minecraft.nbt.CompoundTag();
            result.put("blocks", edits);
            var encoded = encodeTag(result, Math.min(128 * 1024, (2 * STRUCTURE_ENTITY_LIMIT - reply.length() - 1) / 2));
            if (encoded == null) throw new IllegalStateException("Structure region edits exceed the bridge limit");
            return reply + "|" + encoded;
        }

        private static net.minecraft.nbt.CompoundTag mergeTag(net.minecraft.nbt.CompoundTag tag,
                net.minecraft.nbt.CompoundTag before, net.minecraft.nbt.CompoundTag edited) {
            var result = tag.copy();
            for (var key : edited.keySet()) {
                if (!java.util.Objects.equals(edited.get(key), before.get(key))) result.put(key, edited.get(key));
            }
            for (var key : before.keySet()) {
                if (!edited.contains(key)) result.remove(key);
            }
            return result;
        }

        String entity(ByteBuffer input) throws java.io.IOException {
            var nbt = readTag(input);
            var tag = nbt.getCompound("entity").orElse(nbt);
            boolean simple = !tag.contains("Pos");
            if (simple) {
                var anchor = nbt.getIntArray("block").orElseThrow();
                tag = tag.copy();
                var pos = new net.minecraft.nbt.ListTag();
                pos.add(net.minecraft.nbt.DoubleTag.valueOf(anchor[0] + 0.5));
                pos.add(net.minecraft.nbt.DoubleTag.valueOf(anchor[1]));
                pos.add(net.minecraft.nbt.DoubleTag.valueOf(anchor[2] + 0.5));
                tag.put("Pos", pos);
            }
            var level = ((org.bukkit.craftbukkit.CraftWorld) world).getHandle();
            var entity = net.minecraft.world.entity.EntityType.loadEntityRecursive(tag, level,
                new net.minecraft.world.entity.EntitySpawnRequest(net.minecraft.world.entity.EntitySpawnReason.STRUCTURE, false),
                value -> value);
            if (entity == null) return "allow";
            entity.generation = true;
            var bukkit = entity.getBukkitEntity();
            var before = saveEntity(entity);
            int x = entity.getBlockX(), y = entity.getBlockY(), z = entity.getBlockZ();
            boolean allowed = true;
            for (var transformer : entities) {
                allowed = transformer.transform(region, x, y, z, bukkit, allowed);
            }
            if (!allowed) return "cancel";
            var edited = saveEntity(entity);
            if (edited.equals(before)) return "allow";
            if (simple) {
                nbt.put("rustolia:transform", mergeTag(new net.minecraft.nbt.CompoundTag(), before, edited));
            } else {
                var merged = mergeTag(tag, before, edited);
                if (nbt.contains("entity")) {
                    nbt.put("entity", merged);
                } else {
                    nbt = merged;
                }
            }
            var encoded = encodeTag(nbt, STRUCTURE_ENTITY_LIMIT);
            return encoded == null ? "allow" : encoded;
        }

        private static net.minecraft.nbt.CompoundTag saveEntity(net.minecraft.world.entity.Entity entity) {
            var output = net.minecraft.world.level.storage.TagValueOutput.createWithContext(
                net.minecraft.util.ProblemReporter.DISCARDING, entity.registryAccess());
            entity.saveWithoutId(output);
            return output.buildResult();
        }
    }

    static String structureSpawn(LiveHost host, ByteBuffer input) {
        if (!listening(AsyncStructureSpawnEvent.getHandlerList())) return "allow";
        if (input.remaining() <= 1 + 8 * Integer.BYTES) return "allow";
        var level = host.worlds.level(Byte.toUnsignedInt(input.get()));
        if (level == null) return "allow";
        int chunkX = input.getInt();
        int chunkZ = input.getInt();
        var pieces = new net.minecraft.world.level.levelgen.structure.BoundingBox(
            input.getInt(), input.getInt(), input.getInt(), input.getInt(), input.getInt(), input.getInt());
        var name = java.nio.charset.StandardCharsets.US_ASCII.decode(input).toString();
        var key = net.minecraft.resources.ResourceKey.create(net.minecraft.core.registries.Registries.STRUCTURE,
            net.minecraft.resources.Identifier.parse(name));
        var holder = org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry()
            .lookupOrThrow(net.minecraft.core.registries.Registries.STRUCTURE).getOrThrow(key);
        var structure = org.bukkit.craftbukkit.generator.structure.CraftStructure.minecraftHolderToBukkit(holder);
        var box = holder.value().adjustBoundingBox(pieces);
        var event = asyncStructureSpawn(host.manager, level.world, structure,
            new BoundingBox(box.minX(), box.minY(), box.minZ(), box.maxX(), box.maxY(), box.maxZ()), chunkX, chunkZ);
        return decision(event);
    }

    static AsyncStructureSpawnEvent asyncStructureSpawn(PluginManager manager, World world, Structure structure,
            BoundingBox boundingBox, int chunkX, int chunkZ) {
        if (!listening(AsyncStructureSpawnEvent.getHandlerList())) return null;
        var event = new AsyncStructureSpawnEvent(world, structure, boundingBox, chunkX, chunkZ);
        manager.callEvent(event);
        return event;
    }

    static LootGenerateEvent lootGenerate(PluginManager manager, World world, Entity entity,
            InventoryHolder inventoryHolder, LootTable lootTable, LootContext lootContext, List<ItemStack> items,
            boolean plugin) {
        if (!listening(LootGenerateEvent.getHandlerList())) return null;
        var event = new LootGenerateEvent(world, entity, inventoryHolder, lootTable, lootContext, items, plugin);
        manager.callEvent(event);
        return event;
    }

    static void abandonConversation(Conversation conversation, ConversationCanceller canceller) {
        // Conversation owns the abandonment listeners and guards repeat notifications.
        conversation.abandon(new ConversationAbandonedEvent(conversation, canceller));
    }

    private record Source(CommandSender sender, Entity executor, Location location) implements CommandSourceStack {
        @Override public Location getLocation() { return location.clone(); }
        @Override public CommandSender getSender() { return sender; }
        @Override public Entity getExecutor() { return executor; }
        @Override public Player getPlayerOrThrow() throws CommandSyntaxException {
            if (executor instanceof Player player) return player;
            throw net.minecraft.commands.CommandSourceStack.ERROR_NOT_PLAYER.create();
        }
        @Override public Entity getEntityOrThrow() throws CommandSyntaxException {
            if (executor != null) return executor;
            throw net.minecraft.commands.CommandSourceStack.ERROR_NOT_ENTITY.create();
        }
        @Override public CommandSourceStack withLocation(Location at) { return new Source(sender, executor, at.clone()); }
        @Override public CommandSourceStack withExecutor(Entity entity) { return new Source(sender, entity, location); }
        @Override public void sendReply(net.kyori.adventure.text.ComponentLike value) { sender.sendMessage(value.asComponent()); }
        @Override public void sendSuccess(net.kyori.adventure.text.ComponentLike value, boolean notifyAdmins) { sendReply(value); }
        @Override public void sendFailure(net.kyori.adventure.text.ComponentLike value) { sendReply(value); }
    }
}

// Standalone protocol round trip for a permission-specific command and a forward redirect.
final class ClientCommandTreeTest {
    public static void main(String[] args) {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        var source = org.mockito.Mockito.mock(CommandSourceStack.class);
        var allowed = new java.util.concurrent.atomic.AtomicBoolean();
        var target = LiteralArgumentBuilder.<CommandSourceStack>literal("probe")
            .then(RequiredArgumentBuilder.<CommandSourceStack, Integer>argument("count",
                com.mojang.brigadier.arguments.IntegerArgumentType.integer(2, 9))
                .suggests((context, builder) -> builder.suggest(3).buildFuture())
                .executes(context -> 1))
            .then(LiteralArgumentBuilder.<CommandSourceStack>literal("restricted").requires(context -> allowed.get()))
            .build();
        var alias = LiteralArgumentBuilder.<CommandSourceStack>literal("alias").redirect(target).build();
        var registered = new RootCommandNode<CommandSourceStack>();
        registered.addChild(alias);
        registered.addChild(target);
        var commands = new java.util.LinkedHashMap<String, Command>();
        for (String label : List.of("alias", "probe")) {
            var command = org.mockito.Mockito.mock(Command.class);
            org.mockito.Mockito.doReturn(label).when(command).getName();
            commands.put(label, command);
        }
        for (boolean granted : new boolean[]{false, true}) {
            allowed.set(granted);
            var codec = new PaperExtraEvents.ClientTree();
            var root = new RootCommandNode<CommandSourceStack>();
            for (String label : commands.keySet()) {
                root.addChild(LiteralArgumentBuilder.<CommandSourceStack>literal(label)
                    .then(RequiredArgumentBuilder.<CommandSourceStack, String>argument("args",
                        com.mojang.brigadier.arguments.StringArgumentType.greedyString())).build());
            }
            codec.merge(root, registered, commands, source);
            var buf = new FriendlyByteBuf(io.netty.buffer.Unpooled.buffer());
            try {
                ClientboundCommandsPacket.STREAM_CODEC.encode(buf, new ClientboundCommandsPacket(root, codec));
                var context = CommandBuildContext.simple(net.minecraft.data.registries.VanillaRegistries.createWorldLookup(),
                    net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
                var received = ClientboundCommandsPacket.STREAM_CODEC.decode(buf).getRoot(context, codec);
                var probe = received.getChild("probe");
                if (probe == null || probe.getChild("args") != null || received.getChild("alias").getRedirect() != probe
                        || (probe.getChild("restricted") != null) != granted
                        || !(probe.getChild("count") instanceof ArgumentCommandNode<CommandSourceStack, ?> argument)
                        || !(argument.getType() instanceof com.mojang.brigadier.arguments.IntegerArgumentType range)
                        || range.getMinimum() != 2 || range.getMaximum() != 9 || argument.getCommand() == null
                        || !"minecraft:ask_server".equals(String.valueOf(codec.suggestionId(argument)))) {
                    throw new AssertionError("Command refresh lost structure or permissions");
                }
            } finally {
                buf.release();
            }
        }
    }
}
