import io.netty.buffer.Unpooled;
import java.util.UUID;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftItem;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** Detached item entity shared by pending block drops and pickup events.
 * An explicit setItemStack replaces the stack, while in-place changes
 * follow the original handle through the temporary pickup count. */
final class GroundItemView {
    final CraftItem view;
    final ItemStack original;
    private org.bukkit.inventory.ItemStack stack;
    private boolean replaced;
    private int delay;
    private UUID owner, thrower;
    private boolean mobPickup;
    private boolean delayEdited, ownerEdited, throwerEdited, mobPickupEdited;

    GroundItemView(RegistryFriendlyByteBuf bytes, org.bukkit.World world, boolean published) {
        int id = bytes.readInt();
        var uuid = bytes.readUUID();
        double x = bytes.readDouble(), y = bytes.readDouble(), z = bytes.readDouble();
        var velocity = new Vector(bytes.readDouble(), bytes.readDouble(), bytes.readDouble());
        delay = bytes.readShort();
        int flags = bytes.readUnsignedByte();
        owner = (flags & 1) != 0 ? bytes.readUUID() : null;
        mobPickup = (flags & 2) == 0;
        thrower = bytes.readBoolean() ? bytes.readUUID() : null;
        original = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
        if (original.isEmpty()) throw new IllegalStateException("Missing proposed item");
        stack = CraftItemStack.asBukkitCopy(original);
        view = mock(CraftItem.class, EntityAdapterDefaults.mockSettings());
        doReturn(id).when(view).getEntityId();
        doReturn(uuid).when(view).getUniqueId();
        doReturn(published).when(view).isValid();
        doAnswer(call -> owner).when(view).getOwner();
        doAnswer(call -> thrower).when(view).getThrower();
        doAnswer(call -> {
            owner = call.getArgument(0);
            ownerEdited = true;
            return null;
        }).when(view).setOwner(nullable(UUID.class));
        doAnswer(call -> {
            thrower = call.getArgument(0);
            throwerEdited = true;
            return null;
        }).when(view).setThrower(nullable(UUID.class));
        doReturn(EntityType.ITEM).when(view).getType();
        doReturn(world).when(view).getWorld();
        doReturn(x).when(view).getX();
        doReturn(y).when(view).getY();
        doReturn(z).when(view).getZ();
        doAnswer(call -> new Location(world, x, y, z)).when(view).getLocation();
        doAnswer(call -> velocity.clone()).when(view).getVelocity();
        doAnswer(call -> delay).when(view).getPickupDelay();
        doAnswer(call -> delay != Short.MAX_VALUE).when(view).canPlayerPickup();
        doAnswer(call -> {
            setDelay(Math.clamp(call.<Integer>getArgument(0), Short.MIN_VALUE, Short.MAX_VALUE));
            return null;
        }).when(view).setPickupDelay(anyInt());
        doAnswer(call -> {
            setDelay(call.<Boolean>getArgument(0) ? 0 : Short.MAX_VALUE);
            return null;
        }).when(view).setCanPlayerPickup(anyBoolean());
        doAnswer(call -> mobPickup).when(view).canMobPickup();
        doAnswer(call -> {
            mobPickup = call.getArgument(0);
            mobPickupEdited = true;
            return null;
        }).when(view).setCanMobPickup(anyBoolean());
        doAnswer(call -> stack).when(view).getItemStack();
        doAnswer(call -> {
            org.bukkit.inventory.ItemStack item = call.getArgument(0);
            stack = item.clone();
            replaced = true;
            return null;
        }).when(view).setItemStack(any(org.bukkit.inventory.ItemStack.class));
    }

    private void setDelay(int ticks) {
        delay = ticks;
        delayEdited = true;
    }

    boolean pickupChanged() {
        return delayEdited || ownerEdited || throwerEdited || mobPickupEdited;
    }

    String pickupEdits() {
        return (delayEdited ? delay : "-") + ":"
            + (ownerEdited ? String.valueOf(owner) : "-") + ":"
            + (throwerEdited ? String.valueOf(thrower) : "-") + ":"
            + (mobPickupEdited ? Boolean.toString(mobPickup) : "-");
    }

    String reply(String action, boolean fly, long stackEdit) {
        return action + " " + fly + " " + stackEdit + " " + pickupEdits();
    }

    static org.bukkit.World eventWorld(LiveHost host, RegistryFriendlyByteBuf bytes) {
        return host.worlds.world(bytes.readUnsignedByte());
    }

    static final ThreadLocal<org.bukkit.entity.Item> child = new ThreadLocal<>();

    net.minecraft.world.entity.item.ItemEntity damageHandle() {
        var handle = mock(net.minecraft.world.entity.item.ItemEntity.class, withSettings().stubOnly());
        doReturn(view).when(handle).getBukkitEntity();
        doReturn(handle).when(view).getHandle();
        doCallRealMethod().when(view).getLastDamageCause();
        doCallRealMethod().when(view).setLastDamageCause(nullable(org.bukkit.event.entity.EntityDamageEvent.class));
        return handle;
    }

    private boolean owned(LiveHost host) {
        var at = view.getLocation();
        at.checkFinite();
        return host.owns(at.getWorld(), at.getBlockX() >> 4, at.getBlockZ() >> 4);
    }

    static String contact(LiveHost host, byte[] data, int length) {
        if (HopperEvents.current.get() != null || child.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte(), kind = input.readUnsignedByte();
            float damage = input.readFloat();
            int fire = input.readInt();
            if (!Float.isFinite(damage) || action > 3 || kind > 5 || kind == 5 && action != 1 || (action == 3) != (kind == 4)) return "cancel";
            var world = LiveHost.captured(host).world;
            org.bukkit.block.Block block = null;
            if (kind != 0 && kind != 4) {
                int x = input.readInt(), y = input.readInt(), z = input.readInt();
                if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
                block = world.getBlockAt(x, y, z);
            }
            var item = new GroundItemView(input, world, true);
            if (!item.owned(host)) return "cancel";
            doReturn(fire).when(item.view).getFireTicks();
            doReturn(true).when(item.view).isInWorld();
            HopperEvents.current.set(item.view);
            if (action == 3) {
                var drop = new GroundItemView(input, world, false);
                if (!drop.owned(host) || input.isReadable() || item.view.getEntityId() == drop.view.getEntityId()) return "cancel";
                child.set(drop.view);
                var event = new org.bukkit.event.entity.EntityDropItemEvent(item.view, drop.view);
                host.manager.callEvent(event);
                return event.isCancelled() || item.change() != 0 || drop.change() != 0 ? "cancel" : "allow";
            }
            if (input.isReadable() || damage <= 0 && action != 1) return "cancel";
            if (action == 1 && block != null) {
                var event = new io.papermc.paper.event.entity.EntityInsideBlockEvent(item.view, block);
                host.manager.callEvent(event);
                return event.isCancelled() || item.change() != 0 ? "cancel" : "allow";
            }
            if (action == 2 && kind == 1) {
                var event = new org.bukkit.event.entity.EntityCombustByBlockEvent(block, item.view, damage);
                host.manager.callEvent(event);
                float seconds = event.getDuration();
                return event.isCancelled() || !Float.isFinite(seconds) || item.change() != 0 ? "cancel" : "ignite " + seconds;
            }
            if (action != 0) return "cancel";
            var cause = switch (kind) {
                case 0 -> "on_fire";
                case 1 -> "in_fire";
                case 2 -> "lava";
                case 3 -> "cactus";
                default -> throw new IllegalArgumentException("Unsupported ground item damage");
            };
            var source = LifeEvents.source(cause);
            if (block != null) {
                source = spy(source);
                doReturn(block).when(source).eventBlockDamager();
            }
            var handle = item.damageHandle();
            doReturn(fire).when(handle).getRemainingFireTicks();
            boolean veto = org.bukkit.craftbukkit.event.CraftEventFactory.handleNonLivingEntityDamageEvent(handle, source, damage);
            return veto || item.change() != 0 ? "cancel" : "allow";
        } finally {
            HopperEvents.current.remove();
            child.remove();
            input.release();
        }
    }

    void temporaryCount(int size) {
        if (!replaced) stack.setAmount(size);
    }

    long change() {
        return ItemChanges.encode(original, stack);
    }

    static String dispatchRose(LiveHost host, Player player, byte[] data, int length) {
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var drop = new GroundItemView(bytes, eventWorld(host, bytes), false);
            if (bytes.isReadable() || !drop.owned(host) || drop.view.getPickupDelay() != 0
                || !drop.original.is(net.minecraft.world.item.Items.WITHER_ROSE)
                || drop.original.getCount() != 1) return drop.reply("cancel", false, 0);
            var event = new org.bukkit.event.entity.EntityDropItemEvent(player, drop.view);
            host.manager.callEvent(event);
            long edit = drop.change();
            if (event.isCancelled() || edit < 0 || edit == 1) return drop.reply("cancel", false, 0);
            return drop.reply("drop", false, edit);
        } finally {
            bytes.release();
        }
    }

    static String dispatchThrow(LiveHost host, Player player, byte[] data, int length) {
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var drop = new GroundItemView(bytes, eventWorld(host, bytes), false);
            if (bytes.isReadable()) throw new IllegalStateException("Unexpected throw bytes");
            var event = new PlayerDropItemEvent(player, drop.view);
            host.manager.callEvent(event);
            long edit = drop.change();
            if (edit < 0 || edit == 1) return drop.reply("cancel", false, 0);
            return drop.reply(event.isCancelled() ? "cancel" : "drop", false, edit);
        } finally {
            bytes.release();
        }
    }
}
