import java.nio.ByteBuffer;
import java.util.Set;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.block.Block;
import org.bukkit.Material;
import org.bukkit.block.BlockState;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;
import org.bukkit.event.block.BlockBurnEvent;
import org.bukkit.event.block.BlockEvent;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockGrowEvent;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.block.BlockSpreadEvent;

/** Each fire decision runs before its native edit. Spread and the
 * unsupported-shape fade both use the listener's final snapshot. */
final class FireEvents {
    static String projectile(LiveHost host, org.bukkit.entity.Projectile shot, java.nio.ByteBuffer input) {
        var world = LiveHost.captured(host).world;
        if (shot.getWorld() != world || input.remaining() != 12) return "cancel";
        var target = ExplosionEvents.cell(host, world, input);
        if (target == null) return "cancel";
        return ignite(host, target, shot);
    }

    static String ignite(LiveHost host, org.bukkit.block.Block target, org.bukkit.entity.Projectile shot) {
        var cause = switch (shot.getType()) {
            case SMALL_FIREBALL, FIREBALL -> BlockIgniteEvent.IgniteCause.FIREBALL;
            case ARROW -> BlockIgniteEvent.IgniteCause.ARROW;
            default -> BlockIgniteEvent.IgniteCause.FLINT_AND_STEEL;
        };
        var actor = shot.getShooter() instanceof org.bukkit.entity.Entity owner ? owner : shot;
        var event = new BlockIgniteEvent(target, cause, actor);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }

    static final int LENGTH = 8 * Integer.BYTES;
    private static final ThreadLocal<Set<BlockPos>> scope = new ThreadLocal<>();

    static boolean active() {
        return scope.get() != null;
    }

    static boolean captures(int x, int y, int z) {
        var positions = scope.get();
        return positions != null && positions.contains(new BlockPos(x, y, z));
    }

    private static org.bukkit.block.Block owned(LiveHost host, org.bukkit.World world, BlockPos pos) {
        int x = pos.getX(), y = pos.getY(), z = pos.getZ();
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return null;
        var block = world.getBlockAt(x, y, z);
        return block != null && block.getWorld() == world && block.getX() == x
            && block.getY() == y && block.getZ() == z ? block : null;
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        return dispatch(host, null, data, length);
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (length != LENGTH || data.length < length || active()
            || (player != null && !host.ownsEntity(player))) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int kind = input.getInt();
        var from = new BlockPos(input.getInt(), input.getInt(), input.getInt());
        var to = new BlockPos(input.getInt(), input.getInt(), input.getInt());
        int proposed = input.getInt();
        boolean editable = kind == 2 || kind == 3 || kind == 9;
        if (kind < 0 || kind > 9 || (kind == 9 && !from.equals(to))
            || (kind == 4 || kind == 5) != (player != null)
            || (editable ? proposed < 0 : proposed != -1)) return "cancel";
        var level = LiveHost.captured(host);
        if (player != null && player.getWorld() != level.world) return "cancel";
        var source = owned(host, level.world, from);
        var target = from.equals(to) ? source : owned(host, level.world, to);
        if (source == null || target == null) return "cancel";
        if (kind == 6 && source.getType() != Material.LAVA) return "cancel";
        if (kind == 8 && source.getType() != Material.DISPENSER) return "cancel";
        BlockState snapshot = null;
        if (editable) {
            var state = Block.stateById(proposed);
            if (Block.getId(state) != proposed) return "cancel";
            snapshot = level.snapshot(target, state, true);
        }
        BlockEvent event = switch (kind) {
            case 0 -> new BlockBurnEvent(target, source);
            case 1 -> new BlockIgniteEvent(target, BlockIgniteEvent.IgniteCause.SPREAD, source);
            case 2 -> new BlockSpreadEvent(target, source, snapshot);
            case 3 -> new BlockFadeEvent(target, snapshot);
            // The clicked block is in scope, but the igniter is the player alone.
            case 4 -> new BlockIgniteEvent(target, BlockIgniteEvent.IgniteCause.FLINT_AND_STEEL, player);
            case 5 -> new BlockIgniteEvent(target, BlockIgniteEvent.IgniteCause.FIREBALL, player);
            case 6 -> new BlockIgniteEvent(target, BlockIgniteEvent.IgniteCause.LAVA, source);
            case 7 -> new BlockIgniteEvent(target, BlockIgniteEvent.IgniteCause.EXPLOSION, (org.bukkit.entity.Entity) null);
            case 8 -> new BlockIgniteEvent(target, BlockIgniteEvent.IgniteCause.FLINT_AND_STEEL, source);
            case 9 -> new BlockGrowEvent(target, snapshot);
            default -> throw new AssertionError(kind);
        };
        scope.set(from.equals(to) ? Set.of(from) : Set.of(from, to));
        try {
            host.manager.callEvent(event);
            if (((Cancellable) event).isCancelled()) return "cancel";
            if (snapshot == null) return "allow";
            var state = ((CraftBlockData) snapshot.getBlockData()).getState();
            int id = Block.getId(state);
            return Block.stateById(id) == state ? "state " + id : "cancel";
        } finally {
            scope.remove();
        }
    }
}
