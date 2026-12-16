import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.IdentityHashMap;
import net.minecraft.world.level.block.BedBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.RespawnAnchorBlock;
import net.minecraft.world.level.block.state.properties.BedPart;
import org.bukkit.ExplosionResult;
import org.bukkit.World;
import org.bukkit.event.block.BlockExplodeEvent;

/** Captured block lists for explosions and the dragon wall check. */
final class ExplosionEvents {
    static boolean validLength(int length) {
        return length >= 20 && length <= 20 + 2048 * 12 && (length - 20) % 12 == 0;
    }

    static org.bukkit.block.Block cell(LiveHost host, World world, ByteBuffer data) {
        int x = data.getInt(), y = data.getInt(), z = data.getInt();
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return null;
        return world.getBlockAt(x, y, z);
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        if (!validLength(length) || data.length < length) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int flags = input.getInt(), prior = input.getInt();
        var level = host.worlds.level(flags >>> 2);
        boolean removed = (flags & 2) != 0;
        var state = Block.stateById(prior);
        if (level == null || Block.getId(state) != prior
            || removed && !(state.is(Blocks.RESPAWN_ANCHOR) && state.getValue(RespawnAnchorBlock.CHARGE) > 0
                || state.getBlock() instanceof BedBlock && state.getValue(BedBlock.PART) == BedPart.HEAD))
            return "cancel";
        var origin = cell(host, level.world, input);
        if (origin == null || (removed ? !origin.getType().isAir()
            : level.stateIdAt(origin.getX(), origin.getY(), origin.getZ()) != prior)) return "cancel";
        return targets(host, level, input, (flags & 1) != 0, origin, state, null);
    }

    static String dragon(LiveHost host, byte[] data, int length) {
        var level = LiveHost.captured(host);
        int header = Integer.BYTES + MobSnapshot.LENGTH;
        if (length <= header || (length - header) % 12 != 0 || length > header + 12 * 2048
            || data.length < length || MobSnapshot.current.get() != null
            || level.world.getEnvironment() != World.Environment.THE_END) return "cancel";
        var input = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, header));
        try {
            var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, level.world);
            if (!(mob instanceof org.bukkit.entity.EnderDragon) || input.isReadable()) return "cancel";
            MobSnapshot.current.set(mob);
            return targets(host, level, ByteBuffer.wrap(data, header, length - header), false, null, null, mob);
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String targets(LiveHost host, RustWorld level, ByteBuffer input, boolean decay,
                          org.bukkit.block.Block origin, net.minecraft.world.level.block.state.BlockState state,
                          org.bukkit.entity.Entity source) {
        float chance = source instanceof org.bukkit.entity.EnderDragon ? 0.0F
            : decay ? 1.0F / (source == null ? 5 : 6) : 1.0F;
        return targets(host, level, input, decay, origin, state, source, chance);
    }

    static String targets(LiveHost host, RustWorld level, ByteBuffer input, boolean decay,
                          org.bukkit.block.Block origin, net.minecraft.world.level.block.state.BlockState state,
                          org.bukkit.entity.Entity source, float chance) {
        return targets(host, level, input, decay, origin, state, source, chance,
            source == null ? null : source.getLocation());
    }

    static String targets(LiveHost host, RustWorld level, ByteBuffer input, boolean decay,
                          org.bukkit.block.Block origin, net.minecraft.world.level.block.state.BlockState state,
                          org.bukkit.entity.Entity source, float chance, org.bukkit.Location center) {
        int count = input.remaining() / 12;
        var blocks = new ArrayList<org.bukkit.block.Block>(count);
        var indices = new IdentityHashMap<org.bukkit.block.Block, Integer>(count);
        while (input.hasRemaining()) {
            var block = cell(host, level.world, input);
            if (block == null || block.getType().isAir()) return "cancel";
            indices.put(block, blocks.size());
            blocks.add(block);
        }
        var result = decay ? ExplosionResult.DESTROY_WITH_DECAY : ExplosionResult.DESTROY;
        float updated;
        if (source == null) {
            var event = new BlockExplodeEvent(origin, level.snapshot(origin, state), blocks, chance, result);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            updated = event.getYield();
        } else {
            var event = new org.bukkit.event.entity.EntityExplodeEvent(source, center, blocks, chance, result);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            updated = event.getYield();
        }
        if (blocks.size() > count || (chance != updated && !(updated >= 0 && updated <= 1))) return "cancel";

        // Three hex digits per original slot fit all 2048 cells under the
        // shared 8192-byte response limit, even after arbitrary reordering.
        boolean edited = chance != updated || blocks.size() != count;
        var hex = HexFormat.of();
        var reply = new StringBuilder("edit ").append(hex.toHexDigits(Float.floatToRawIntBits(updated)));
        for (int i = 0; i < blocks.size(); i++) {
            var index = indices.remove(blocks.get(i));
            if (index == null) return "cancel";
            edited |= index != i;
            reply.append(hex.toHexDigits(index.longValue(), 3));
        }
        return edited ? reply.toString() : "allow";
    }
}
