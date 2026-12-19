import com.destroystokyo.paper.event.entity.EntityAddToWorldEvent;
import com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent;
import io.papermc.paper.event.player.AsyncChatDecorateEvent;
import io.papermc.paper.event.player.PlayerDeepSleepEvent;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.function.IntFunction;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.*;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.HandlerList;
import org.bukkit.event.block.*;
import org.bukkit.event.entity.*;
import org.bukkit.event.player.*;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.PluginManager;
import org.bukkit.util.Vector;

/** Dispatches player, entity and block notifications from action 257. */
@SuppressWarnings({"deprecation", "removal"})
final class PlayerEntityExtraEvents {
    static final int ACTION = 257;
    static final int HEADER = 18;
    private static final int WIDE_HEADER = 22;
    private static final BlockFace[] DIRECTIONS = {
        BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST
    };

    private PlayerEntityExtraEvents() {}

    static boolean listening(int sub) {
        HandlerList handlers = switch (sub) {
            case 0 -> PlayerExpChangeEvent.getHandlerList();
            case 1 -> PlayerLevelChangeEvent.getHandlerList();
            case 2 -> PlayerItemDamageEvent.getHandlerList();
            case 3 -> PlayerItemMendEvent.getHandlerList();
            case 4 -> PlayerSwapHandItemsEvent.getHandlerList();
            case 5 -> PlayerToggleSneakEvent.getHandlerList();
            case 6 -> PlayerToggleSprintEvent.getHandlerList();
            case 7 -> PlayerToggleFlightEvent.getHandlerList();
            case 8 -> PlayerPickupArrowEvent.getHandlerList();
            case 9 -> PlayerArmorStandManipulateEvent.getHandlerList();
            case 10 -> PlayerInteractAtEntityEvent.getHandlerList();
            case 11 -> PlayerShearEntityEvent.getHandlerList();
            case 12 -> PlayerDeepSleepEvent.getHandlerList();
            case 13 -> AsyncChatDecorateEvent.getHandlerList();
            case 14 -> EntityDamageByBlockEvent.getHandlerList();
            case 15 -> EntityRegainHealthEvent.getHandlerList();
            case 16 -> EntityResurrectEvent.getHandlerList();
            case 17 -> EntityTargetLivingEntityEvent.getHandlerList();
            case 18 -> EntityChangeBlockEvent.getHandlerList();
            case 19 -> EntityTransformEvent.getHandlerList();
            case 20 -> EntityMountEvent.getHandlerList();
            case 21 -> EntityDismountEvent.getHandlerList();
            case 22 -> EntityAddToWorldEvent.getHandlerList();
            case 23 -> EntityRemoveFromWorldEvent.getHandlerList();
            case 24 -> CreatureSpawnEvent.getHandlerList();
            case 25 -> BlockPhysicsEvent.getHandlerList();
            case 26 -> BlockRedstoneEvent.getHandlerList();
            case 27 -> BlockPistonExtendEvent.getHandlerList();
            case 28 -> BlockPistonRetractEvent.getHandlerList();
            default -> null;
        };
        return handlers != null && handlers.getRegisteredListeners().length != 0;
    }

    static <T extends Event> T fire(PluginManager manager, T event) {
        manager.callEvent(event);
        return event;
    }

    static Component decorate(PluginManager manager, Player player, Component text) {
        if (!listening(13)) return text;
        var event = fire(manager, new AsyncChatDecorateEvent(player, text));
        return event.isCancelled() ? text : event.result();
    }

    static boolean deepSleep(PluginManager manager, Player player) {
        return !listening(12) || !fire(manager, new PlayerDeepSleepEvent(player)).isCancelled();
    }

    /**
     * Big-endian subtype and dimension bytes, then three coordinate ints and
     * two signed shorts (18 bytes) or two ints (22 bytes). The callback ID is
     * the player or subject entity. Aux fields supply numbers, state IDs,
     * related entity IDs or enum ordinals. Damage and healing use float bits
     * in the wide form. Only the wide form can carry trailing event data.
     */
    static String dispatch(PluginManager manager, World world, IntFunction<Entity> entities,
            int id, byte[] data, int length) {
        if (length > data.length || length != HEADER && length < WIDE_HEADER) return "allow";
        var input = ByteBuffer.wrap(data, 0, length);
        int sub = Byte.toUnsignedInt(input.get());
        if (!listening(sub)) return "allow";
        input.get();
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        boolean wide = length >= WIDE_HEADER;
        int a = wide ? input.getInt() : input.getShort();
        int b = wide ? input.getInt() : input.getShort();
        var actor = sub < 25 && id >= 0 ? entities.apply(id) : null;
        var player = actor instanceof Player peer ? peer : null;
        var living = actor instanceof LivingEntity entity ? entity : null;
        if (sub < 13 && player == null || sub >= 14 && sub < 25 && actor == null) return "allow";
        Block block = switch (sub) {
            case 14, 18, 25, 26, 27, 28 -> world.getBlockAt(x, y, z);
            default -> null;
        };
        var event = switch (sub) {
            case 0 -> new PlayerExpChangeEvent(player, b > 0 ? entities.apply(b) : null, a);
            case 1 -> new PlayerLevelChangeEvent(player, a, b);
            case 2 -> new PlayerItemDamageEvent(player, item(player, hand(b)), a);
            case 3 -> entities.apply(b) instanceof ExperienceOrb orb
                ? new PlayerItemMendEvent(player, item(player, EquipmentSlot.HAND), EquipmentSlot.HAND, orb, a) : null;
            case 4 -> new PlayerSwapHandItemsEvent(player, item(player, EquipmentSlot.OFF_HAND), item(player, EquipmentSlot.HAND));
            case 5 -> new PlayerToggleSneakEvent(player, a != 0);
            case 6 -> new PlayerToggleSprintEvent(player, a != 0);
            case 7 -> new PlayerToggleFlightEvent(player, a != 0);
            case 8 -> entities.apply(a) instanceof Item pickup && entities.apply(b) instanceof AbstractArrow arrow
                ? new PlayerPickupArrowEvent(player, pickup, arrow) : null;
            case 9 -> entities.apply(a) instanceof ArmorStand stand ? manipulate(player, stand, b) : null;
            case 10 -> entities.apply(a) instanceof Entity target
                ? new PlayerInteractAtEntityEvent(player, target, hitPosition(input), hand(b)) : null;
            case 11 -> entities.apply(a) instanceof Entity target
                ? new PlayerShearEntityEvent(player, target, item(player, hand(b)), hand(b), new ArrayList<>()) : null;
            case 12 -> new PlayerDeepSleepEvent(player);
            case 13 -> new AsyncChatDecorateEvent(player, Component.text(StandardCharsets.UTF_8.decode(input).toString()));
            case 14 -> new EntityDamageByBlockEvent(block, actor, value(EntityDamageEvent.DamageCause.values(),
                b, EntityDamageEvent.DamageCause.CONTACT), wide ? Float.intBitsToFloat(a) : a);
            case 15 -> new EntityRegainHealthEvent(actor, wide ? Float.intBitsToFloat(a) : a,
                value(EntityRegainHealthEvent.RegainReason.values(), b, EntityRegainHealthEvent.RegainReason.CUSTOM));
            case 16 -> living == null ? null : resurrect(living, a);
            case 17 -> targetEvent(actor, a > 0 ? entities.apply(a) : null, b);
            case 18 -> new EntityChangeBlockEvent(actor, block, blockData(a));
            case 19 -> entities.apply(a) instanceof Entity transformed ? new EntityTransformEvent(actor,
                List.of(transformed), value(EntityTransformEvent.TransformReason.values(), b,
                    EntityTransformEvent.TransformReason.UNKNOWN)) : null;
            case 20 -> entities.apply(a) instanceof Entity mount ? new EntityMountEvent(actor, mount) : null;
            case 21 -> entities.apply(a) instanceof Entity mount ? new EntityDismountEvent(actor, mount, b == 0) : null;
            case 22 -> new EntityAddToWorldEvent(actor, world);
            case 23 -> new EntityRemoveFromWorldEvent(actor, world);
            case 24 -> living == null ? null : new CreatureSpawnEvent(living,
                value(CreatureSpawnEvent.SpawnReason.values(), a, CreatureSpawnEvent.SpawnReason.DEFAULT));
            case 25 -> new BlockPhysicsEvent(block, blockData(a),
                b >= 0 && b < DIRECTIONS.length ? block.getRelative(DIRECTIONS[b]) : block);
            case 26 -> new BlockRedstoneEvent(block, a, b);
            case 27, 28 -> piston(sub, world, block, a, b, input);
            default -> null;
        };
        if (event == null) return "allow";
        fire(manager, event);
        return response(event);
    }

    private static String response(Event event) {
        if (event instanceof Cancellable cancellable && cancellable.isCancelled()) return "cancel";
        return switch (event) {
            case PlayerExpChangeEvent exp -> "amount " + exp.getAmount();
            case PlayerItemDamageEvent damage -> "damage " + damage.getDamage();
            case PlayerItemMendEvent mend -> "repair " + mend.getRepairAmount();
            case EntityDamageByBlockEvent damage -> "damage " + damage.getDamage();
            case EntityRegainHealthEvent health -> "amount " + health.getAmount();
            case BlockRedstoneEvent redstone -> "current " + redstone.getNewCurrent();
            case AsyncChatDecorateEvent chat -> "message " + PlainTextComponentSerializer.plainText().serialize(chat.result());
            default -> "allow";
        };
    }

    private static EntityResurrectEvent resurrect(LivingEntity entity, int slot) {
        var hand = slot < 0 ? null : hand(slot);
        var event = new EntityResurrectEvent(entity, hand);
        event.setCancelled(hand == null);
        return event;
    }

    private static EntityTargetLivingEntityEvent targetEvent(Entity actor, Entity target, int reason) {
        if (target != null && !(target instanceof LivingEntity)) return null;
        return new EntityTargetLivingEntityEvent(actor, (LivingEntity) target,
            value(EntityTargetEvent.TargetReason.values(), reason, EntityTargetEvent.TargetReason.UNKNOWN));
    }

    private static PlayerArmorStandManipulateEvent manipulate(Player player, ArmorStand stand, int value) {
        var slot = value(EquipmentSlot.values(), value & 255, EquipmentSlot.HAND);
        var hand = hand(value >>> 8);
        var equipment = stand.getEquipment();
        var held = equipment == null ? null : equipment.getItem(slot);
        return new PlayerArmorStandManipulateEvent(player, stand, item(player, hand),
            held == null ? ItemStack.empty() : held.clone(), slot, hand);
    }

    private static EquipmentSlot hand(int value) {
        return value == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
    }

    private static ItemStack item(Player player, EquipmentSlot slot) {
        var stack = player.getInventory().getItem(slot);
        return stack == null ? ItemStack.empty() : stack.clone();
    }

    private static Vector hitPosition(ByteBuffer input) {
        return input.remaining() == 3 * Double.BYTES
            ? new Vector(input.getDouble(), input.getDouble(), input.getDouble()) : new Vector();
    }

    private static CraftBlockData blockData(int id) {
        return net.minecraft.world.level.block.Block.stateById(id).asBlockData();
    }

    private static Event piston(int sub, World world, Block block, int direction, int count, ByteBuffer input) {
        if (direction < 0 || direction >= DIRECTIONS.length || count < 0 || count > 12
                || input.remaining() % 12 != 0 || input.hasRemaining() && input.remaining() / 12 != count) return null;
        var face = DIRECTIONS[direction];
        var moved = new ArrayList<Block>(count);
        for (int i = 0; i < count; i++) {
            moved.add(input.hasRemaining() ? world.getBlockAt(input.getInt(), input.getInt(), input.getInt())
                : block.getRelative(face, i + (sub == 27 ? 1 : 2)));
        }
        return sub == 27 ? new BlockPistonExtendEvent(block, moved, face) : new BlockPistonRetractEvent(block, moved, face);
    }

    private static <T> T value(T[] values, int index, T fallback) {
        return index >= 0 && index < values.length ? values[index] : fallback;
    }
}
