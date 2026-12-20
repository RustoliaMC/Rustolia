import java.nio.ByteBuffer;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.block.Block;
import org.bukkit.Location;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Player;
import org.bukkit.event.block.CauldronLevelChangeEvent;
import org.bukkit.event.block.CauldronLevelChangeEvent.ChangeReason;
import static org.mockito.Mockito.*;

/** CraftEventFactory supplies a mutable proposal separate from the live block. */
final class CauldronEvents {
    static final ThreadLocal<CauldronLevelChangeEvent> current = new ThreadLocal<>();

    // Detached identity and position, valid for this callback only.
    private static Entity mob(LiveHost host, org.bukkit.World world, ByteBuffer input) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var key = BuiltInRegistries.ENTITY_TYPE.get(input.getInt()).orElseThrow().key().identifier();
        var type = org.bukkit.Registry.ENTITY_TYPE.get(CraftNamespacedKey.fromMinecraft(key));
        if (type == null || type.getEntityClass() == null || !Mob.class.isAssignableFrom(type.getEntityClass())) {
            throw new IllegalArgumentException("Invalid extinguishing mob " + key);
        }
        double x = input.getDouble(), y = input.getDouble(), z = input.getDouble();
        var entity = mock(type.getEntityClass(), EntityAdapterDefaults.mockSettings());
        doReturn(type).when(entity).getType();
        doReturn(uuid).when(entity).getUniqueId();
        doAnswer(call -> EntityAdapterDefaults.eventPersistentData(host, entity)).when(entity).getPersistentDataContainer();
        doReturn(id).when(entity).getEntityId();
        doReturn(world).when(entity).getWorld();
        doReturn(x).when(entity).getX();
        doReturn(y).when(entity).getY();
        doReturn(z).when(entity).getZ();
        doAnswer(call -> new Location(world, x, y, z)).when(entity).getLocation();
        doAnswer(call -> current.get() != null && current.get().getEntity() == entity).when(entity).isValid();
        return entity;
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), proposed = input.getInt();
        var level = LiveHost.captured(host);
        var world = level.world;
        if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight()
            || (player != null && player.getWorld() != world)) return "cancel";
        var reason = switch (input.get()) {
            case 0 -> ChangeReason.BUCKET_FILL;
            case 1 -> ChangeReason.BUCKET_EMPTY;
            case 2 -> ChangeReason.BOTTLE_FILL;
            case 3 -> ChangeReason.BOTTLE_EMPTY;
            case 4 -> ChangeReason.ARMOR_WASH;
            case 5 -> ChangeReason.SHULKER_WASH;
            case 6 -> ChangeReason.NATURAL_FILL;
            case 7 -> ChangeReason.EXTINGUISH;
            case 8 -> ChangeReason.BANNER_WASH;
            default -> throw new IllegalArgumentException("Unknown cauldron change reason");
        };
        Entity actor = player;
        GroundItemView item = null;
        if (player == null && reason == ChangeReason.EXTINGUISH) {
            int marker = input.getInt(input.position());
            if (marker == -2) {
                if (BoatEvents.current.get() != null) return "cancel";
                input.getInt();
                int fire = input.getInt();
                var bytes = io.netty.buffer.Unpooled.wrappedBuffer(input);
                try {
                    actor = BoatEvents.contact(host, bytes, fire);
                    if (bytes.isReadable() || fire <= 0) return "cancel";
                    input.position(input.limit());
                } finally {
                    bytes.release();
                }
            } else if (marker != -1) actor = mob(host, world, input);
            else {
                if (HopperEvents.current.get() != null) return "cancel";
                input.getInt();
                int fire = input.getInt();
                var bytes = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(input),
                    org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
                try {
                    item = new GroundItemView(bytes, world, true);
                    if (bytes.isReadable()) return "cancel";
                    var at = item.view.getLocation();
                    if (!host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
                    actor = item.view;
                    doReturn(fire).when(actor).getFireTicks();
                    input.position(input.limit());
                } finally {
                    bytes.release();
                }
            }
        }
        if (input.hasRemaining() || (actor == null) != (reason == ChangeReason.NATURAL_FILL)) {
            throw new IllegalArgumentException("Malformed cauldron source");
        }
        var state = Block.stateById(proposed);
        if (Block.getId(state) != proposed) return "cancel";
        var block = world.getBlockAt(x, y, z);
        var snapshot = level.snapshot(block, state, true);
        var event = new CauldronLevelChangeEvent(block, actor, reason, snapshot);
        current.set(event);
        if (item != null) HopperEvents.current.set(item.view);
        if (actor instanceof org.bukkit.entity.Vehicle vehicle) BoatEvents.current.set(vehicle);
        try {
            host.manager.callEvent(event);
        } finally {
            current.remove();
            if (item != null) HopperEvents.current.remove();
            if (actor instanceof org.bukkit.entity.Vehicle) BoatEvents.current.remove();
        }
        if (event.isCancelled() || item != null && item.change() != 0) return "cancel";
        return "state " + Block.getId(((CraftBlockData) snapshot.getBlockData()).getState());
    }
}
