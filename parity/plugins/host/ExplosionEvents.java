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
    static final int MAX_ENTITY_BLOCKS = (Integer.MAX_VALUE - 256 - 7) / 12;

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

    static String plugin(LiveHost host, RustWorld level, ByteBuffer input) {
        int id = input.getInt();
        var uuid = new java.util.UUID(input.getLong(), input.getLong());
        var center = new org.bukkit.Location(level.world, input.getDouble(), input.getDouble(), input.getDouble());
        center.checkFinite();
        input.get();
        int decay = input.get();
        float chance = input.getFloat();
        var source = RustWorld.explosionSource.get();
        if (source == null || id != source.getEntityId() || !uuid.equals(source.getUniqueId())
            || (decay & ~1) != 0 || !(chance >= 0 && chance <= 1)) return "cancel";
        return targets(host, level, input, decay == 1, null, null, source, chance, center);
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
        if (input.remaining() % 12 != 0) return "cancel";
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
        if (blocks.size() > count + 2048 || (chance != updated && !(updated >= 0 && updated <= 1))) return "cancel";

        if (chance == updated && blocks.size() == count) {
            int i = 0;
            while (i < count && Integer.valueOf(i).equals(indices.get(blocks.get(i)))) i++;
            if (i == count) return "allow";
        }

        int width = count > 2048 ? 8 : 3;
        var hex = HexFormat.of();
        // Keep compact indices for ordinary removals and reordering. A new
        // block (including a fresh wrapper for an old cell) needs coordinates.
        if (!indices.keySet().containsAll(blocks)) {
            if (blocks.size() > (Integer.MAX_VALUE - 13) / 24) return "cancel";
            var reply = new StringBuilder("list ").append(hex.toHexDigits(Float.floatToRawIntBits(updated)));
            for (var block : blocks) {
                if (block == null || block.getWorld() != level.world) return "cancel";
                int x = block.getX(), y = block.getY(), z = block.getZ();
                if (y < level.world.getMinHeight() || y >= level.world.getMaxHeight()
                    || !host.owns(level.world, x >> 4, z >> 4)) return "cancel";
                reply.append(hex.toHexDigits(x)).append(hex.toHexDigits(y)).append(hex.toHexDigits(z));
            }
            return reply.toString();
        }
        var reply = new StringBuilder("edit ").append(hex.toHexDigits(Float.floatToRawIntBits(updated)));
        for (int i = 0; i < blocks.size(); i++) {
            var index = indices.remove(blocks.get(i));
            if (index == null) return "cancel";
            reply.append(hex.toHexDigits(index.longValue(), width));
        }
        return reply.toString();
    }
}
