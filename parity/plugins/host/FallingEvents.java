import java.lang.reflect.InvocationHandler;
import java.nio.ByteBuffer;
import net.minecraft.world.entity.item.FallingBlockEntity;
import org.bukkit.craftbukkit.entity.CraftFallingBlock;
import static org.mockito.Mockito.*;
import java.util.UUID;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.block.CraftBlockStates;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.FallingBlock;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import org.bukkit.util.Vector;

/** Owner-scoped, read-only actor before source removal and during landing. */
final class FallingEvents {
    static final int ACTOR = 85;
    static final int LENGTH = EnvironmentEvents.CHANGE_LENGTH + 1 + 12 + ACTOR;
    static final ThreadLocal<FallingBlock> current = new ThreadLocal<>();

    static FallingBlock read(LiveHost host, World world, ByteBuffer input, BlockPos start) {
        if (input.remaining() < ACTOR || current.get() != null) throw new IllegalArgumentException();
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        double x = input.getDouble(), y = input.getDouble(), z = input.getDouble();
        var motion = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        var at = new Location(world, x, y, z, input.getFloat(), input.getFloat());
        int grounded = input.get(), stateId = input.getInt(), ticks = input.getInt();
        motion.checkFinite();
        at.checkFinite();
        var state = Block.stateById(stateId);
        if (id <= 0 || ticks < 0 || (grounded & ~1) != 0 || state.isAir() || Block.getId(state) != stateId
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) throw new IllegalArgumentException();
        InvocationHandler access = (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getType" -> EntityType.FALLING_BLOCK;
            case "getWorld" -> world;
            case "getMaterial" -> state.getBukkitMaterial();
            case "getBlockData" -> state.asBlockData();
            case "getBlockState" -> CraftBlockStates.getBlockState(state, null);
            case "getDropItem", "doesAutoExpire" -> true;
            case "getCancelDrop", "isDead" -> false;
            case "getTicksLived" -> ticks;
            case "isValid", "isInWorld" -> ticks > 0 && current.get() == proxy || PlateEvents.current.get() == proxy;
            case "getX" -> x;
            case "getY" -> y;
            case "getZ" -> z;
            case "getYaw" -> at.getYaw();
            case "getPitch" -> at.getPitch();
            case "getVelocity" -> motion.clone();
            case "isOnGround" -> grounded == 1;
            case "getOrigin" -> {
                if (start == null) throw new UnsupportedOperationException(method.toString());
                yield ticks == 0 ? null : new Location(world, start.getX() + .5, start.getY(), start.getZ() + .5);
            }
            case "getLocation" -> {
                if (args == null || args.length == 0) yield at.clone();
                var copy = (Location) args[0];
                if (copy == null) yield null;
                copy.setWorld(world);
                copy.setYaw(at.getYaw());
                copy.setPitch(at.getPitch());
                yield copy.set(x, y, z);
            }
            default -> throw new UnsupportedOperationException(method.toString());
        };
        if (start != null) return RustWorld.adapter(FallingBlock.class, access);
        // CraftEventFactory requires a CraftEntity from the source handle.
        if (!state.is(Blocks.POINTED_DRIPSTONE) || ticks == 0) throw new IllegalArgumentException();
        var actor = mock(CraftFallingBlock.class, withSettings().stubOnly()
            .defaultAnswer(call -> access.invoke(call.getMock(), call.getMethod(), call.getArguments())));
        var entity = mock(FallingBlockEntity.class, withSettings().stubOnly());
        when(entity.getBukkitEntity()).thenReturn(actor);
        when(entity.getId()).thenReturn(id);
        when(entity.getUUID()).thenReturn(uuid);
        when(entity.getBlockState()).thenReturn(state);
        when(entity.position()).thenReturn(new net.minecraft.world.phys.Vec3(x, y, z));
        doReturn(entity).when(actor).getHandle();
        return actor;
    }

    static String change(LiveHost host, byte[] data, int length) {
        if (length != LENGTH || data.length < length || current.get() != null) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), proposed = input.getInt();
        int cancelled = input.get(), dimension = input.get();
        var level = host.worlds.level(dimension);
        if (level == null || (cancelled & ~1) != 0 || !host.owns(level.world, x >> 4, z >> 4)
            || y < level.world.getMinHeight() || y >= level.world.getMaxHeight()) return "cancel";
        var start = new BlockPos(input.getInt(), input.getInt(), input.getInt());
        var state = Block.stateById(proposed);
        if (Block.getId(state) != proposed) return "cancel";
        try {
            var falling = read(host, level.world, input, start);
            if (falling.getTicksLived() == 0) {
                if (!start.equals(new BlockPos(x, y, z)) || (!state.is(Blocks.WATER) && !state.isAir())) return "cancel";
            } else if (!falling.getBlockData().equals(state.asBlockData())) return "cancel";
            var block = level.world.getBlockAt(x, y, z);
            var event = new EntityChangeBlockEvent(falling, block, state.asBlockData());
            event.setCancelled(cancelled != 0);
            current.set(falling);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } catch (IllegalArgumentException malformed) {
            return "cancel";
        } finally {
            current.remove();
        }
    }
}
