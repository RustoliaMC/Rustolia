import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Set;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.block.Block;
import org.bukkit.Location;
import org.bukkit.TreeType;
import org.bukkit.block.BlockState;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockFertilizeEvent;
import org.bukkit.event.world.StructureGrowEvent;

/** SaplingBlock and ItemStack publish the captured states before placement.
 * Fertilization reuses the structure listener's mutable list and veto. */
final class GrowthEvents {
    private static final int MAX_CHANGES = 2048;
    private static final int MAX_EDIT_BYTES = 8192;
    private static final ThreadLocal<Set<BlockPos>> scope = new ThreadLocal<>();
    private record Original(int index, int state) {}

    static boolean validLength(int length) {
        return length >= 36 && length <= 20 + MAX_CHANGES * 16 && (length - 20) % 16 == 0;
    }

    static int replyLimit(int length) {
        return Math.max(MAX_EDIT_BYTES, 7 + 7 * ((length - 20) / 16));
    }

    // Only the largest edits need the packed form. Each seven-digit word
    // holds an 11-bit capture index followed by a 16-bit block state ID.
    static String editReply(int[] retained) {
        var reply = new StringBuilder("edit");
        for (int word : retained) {
            reply.append(' ').append(word >>> 16).append(':').append(word & 0xffff);
            if (reply.length() > MAX_EDIT_BYTES) {
                var hex = HexFormat.of();
                var packed = new StringBuilder("packed ");
                for (int value : retained) packed.append(hex.toHexDigits(value, 7));
                return packed.toString();
            }
        }
        return reply.toString();
    }

    static String blockList(LiveHost host, org.bukkit.World world, List<BlockState> blocks, int limit) {
        if (blocks.size() > limit) return "cancel";
        var hex = HexFormat.of();
        var reply = new StringBuilder("blocks ");
        for (var snapshot : blocks) {
            if (snapshot == null || !snapshot.isPlaced() || snapshot.getWorld() != world
                || !(snapshot.getBlockData() instanceof CraftBlockData data)) return "cancel";
            int x = snapshot.getX(), y = snapshot.getY(), z = snapshot.getZ();
            if (y < world.getMinHeight() || y >= world.getMaxHeight()
                || y < Short.MIN_VALUE || y > Short.MAX_VALUE
                || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var state = data.getState();
            int id = Block.getId(state);
            if (id < 0 || Block.stateById(id) != state) return "cancel";
            reply.append(hex.toHexDigits(x)).append(hex.toHexDigits((short) y))
                .append(hex.toHexDigits(z)).append(hex.toHexDigits(id));
        }
        return reply.toString();
    }

    static boolean active() {
        return scope.get() != null;
    }

    static boolean captures(int x, int y, int z) {
        var positions = scope.get();
        return positions != null && positions.contains(new BlockPos(x, y, z));
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!validLength(length) || data.length < length || active()
            || (player != null && !host.ownsEntity(player))) return "cancel";
        var level = LiveHost.captured(host);
        var world = level.world;
        if (player != null && player.getWorld() != world) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        int feature = input.getInt(), count = input.getInt();
        boolean dispenser = (feature & 128) != 0;
        feature &= ~128;
        if (dispenser && player != null) return "cancel";
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4) || count != input.remaining() / 16
            || feature < 0 || feature > 22 || (feature == 0 && player == null && !dispenser)) return "cancel";
        var species = switch (feature) {
            case 1 -> TreeType.TREE;
            case 2 -> TreeType.BIG_TREE;
            case 3 -> TreeType.BIRCH;
            case 4 -> TreeType.REDWOOD;
            case 5 -> TreeType.MEGA_REDWOOD;
            case 6 -> TreeType.MEGA_PINE;
            case 7 -> TreeType.ACACIA;
            case 8 -> TreeType.DARK_OAK;
            case 9 -> TreeType.PALE_OAK;
            case 10 -> TreeType.CHERRY;
            case 11 -> TreeType.SMALL_JUNGLE;
            case 12 -> TreeType.JUNGLE;
            case 13 -> TreeType.CRIMSON_FUNGUS;
            case 14 -> TreeType.WARPED_FUNGUS;
            case 15 -> TreeType.BROWN_MUSHROOM;
            case 16 -> TreeType.RED_MUSHROOM;
            case 17 -> TreeType.AZALEA;
            case 18 -> TreeType.RED_POPLAR;
            case 19 -> TreeType.ORANGE_POPLAR;
            case 20 -> TreeType.YELLOW_POPLAR;
            case 21 -> TreeType.MANGROVE;
            case 22 -> TreeType.TALL_MANGROVE;
            default -> null;
        };
        var positions = new HashSet<BlockPos>();
        var changes = new ArrayList<BlockState>(count);
        var originals = new IdentityHashMap<BlockState, Original>(count);
        for (int i = 0; i < count; i++) {
            int bx = input.getInt(), by = input.getInt(), bz = input.getInt(), id = input.getInt();
            if (by < world.getMinHeight() || by >= world.getMaxHeight() || !host.owns(world, bx >> 4, bz >> 4)
                || !positions.add(new BlockPos(bx, by, bz))) return "cancel";
            var state = Block.stateById(id);
            if (Block.getId(state) != id) return "cancel";
            var snapshot = level.snapshot(world.getBlockAt(bx, by, bz), state, true);
            if (snapshot.getWorld() != world || snapshot.getX() != bx || snapshot.getY() != by
                || snapshot.getZ() != bz || originals.put(snapshot, new Original(i, id)) != null) return "cancel";
            changes.add(snapshot);
        }
        positions.add(new BlockPos(x, y, z));
        scope.set(positions);
        try {
            boolean cancelled = false;
            if (species != null) {
                var event = new StructureGrowEvent(new Location(world, x, y, z), species, player != null, player, changes);
                host.manager.callEvent(event);
                cancelled = event.isCancelled();
            }
            if (player != null || dispenser) {
                var event = new BlockFertilizeEvent(world.getBlockAt(x, y, z), player, changes);
                event.setCancelled(cancelled);
                host.manager.callEvent(event);
                cancelled = event.isCancelled();
            }
            if (cancelled || changes.size() > MAX_CHANGES) return "cancel";
            if (changes.size() > count || changes.stream().anyMatch(snapshot -> !originals.containsKey(snapshot)))
                return blockList(host, world, changes, MAX_CHANGES);
            boolean edited = changes.size() != count;
            int[] retained = new int[changes.size()];
            for (int i = 0; i < changes.size(); i++) {
                var snapshot = changes.get(i);
                var original = originals.remove(snapshot);
                if (original == null) return blockList(host, world, changes, MAX_CHANGES);
                var state = ((CraftBlockData) snapshot.getBlockData()).getState();
                int id = Block.getId(state);
                if (id < 0 || id > 0xffff || Block.stateById(id) != state) return "cancel";
                edited |= original.index != i || original.state != id;
                retained[i] = (original.index << 16) | id;
            }
            return edited ? editReply(retained) : "allow";
        } finally {
            scope.remove();
        }
    }
}
