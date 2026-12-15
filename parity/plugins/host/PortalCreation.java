import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Set;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.block.BlockState;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Player;
import org.bukkit.event.world.PortalCreateEvent;

/** One ordered set of detached states. Live reads stay on the owner's
 * captured chunks, including the approved flame on a player ignition. */
final class PortalCreation {
    private record Capture(org.bukkit.World world, Set<BlockPos> positions) {}
    private static final ThreadLocal<Capture> scope = new ThreadLocal<>();

    static boolean active() { return scope.get() != null; }

    static boolean validLength(int length) {
        return length >= 8 + 16 * 16 && length <= 8 + 16 * 525 && (length - 8) % 16 == 0;
    }

    static boolean captures(org.bukkit.World world, int x, int y, int z) {
        var capture = scope.get();
        return capture != null && capture.world() == world && capture.positions().contains(new BlockPos(x, y, z));
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!validLength(length) || data.length < length || scope.get() != null) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int header = input.getInt(), count = input.getInt(), reason = header & 255;
        int dimension = header >>> 8;
        var level = host.worlds.level(dimension);
        if (level == null || count != input.remaining() / 16) return "cancel";
        var world = level.world;
        if (reason == 0) {
            if (player != null && (!host.ownsEntity(player) || player.getWorld() != world)) return "cancel";
        } else if (reason != 1 || player != null || (count != 20 && count != 36)) {
            return "cancel";
        }
        var positions = new HashSet<BlockPos>();
        var blocks = new ArrayList<BlockState>(count);
        for (int i = 0; i < count; ++i) {
            int x = input.getInt(), y = input.getInt(), z = input.getInt(), id = input.getInt();
            if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)
                || !positions.add(new BlockPos(x, y, z))) return "cancel";
            var state = Block.stateById(id);
            if (Block.getId(state) != id || (!state.is(Blocks.OBSIDIAN) && !state.is(Blocks.NETHER_PORTAL)
                && !(reason == 1 && state.is(Blocks.AIR)))) return "cancel";
            blocks.add(level.snapshot(world.getBlockAt(x, y, z), state, true));
        }
        var cause = reason == 0 ? PortalCreateEvent.CreateReason.FIRE : PortalCreateEvent.CreateReason.NETHER_PAIR;
        var originals = reason == 1 ? blocks.toArray(BlockState[]::new) : null;
        scope.set(new Capture(world, positions));
        try {
            var event = new PortalCreateEvent(blocks, world, player, cause);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            // PortalShape rewrites its rectangle independently of the event
            // list. PortalForcer applies that list. Refuse unsupported edits
            // to a destination rather than installing the wrong structure.
            if (originals != null) {
                if (blocks.size() != count) return "cancel";
                for (int i = 0; i < count; ++i) {
                    if (blocks.get(i) != originals[i]) return "cancel";
                    var state = ((CraftBlockData) originals[i].getBlockData()).getState();
                    if (Block.getId(state) != input.getInt(8 + 16 * i + 12)) return "cancel";
                }
            }
            return "allow";
        } finally {
            scope.remove();
        }
    }
}
