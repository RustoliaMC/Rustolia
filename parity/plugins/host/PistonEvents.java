import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.core.Direction;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.event.block.BlockPistonEvent;
import org.bukkit.event.block.BlockPistonExtendEvent;
import org.bukkit.event.block.BlockPistonRetractEvent;

final class PistonEvents {
    static String breaking(LiveHost host, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            var blocks = input.readSlice(24).nioBuffer();
            var broken = ExplosionEvents.cell(host, world, blocks);
            var piston = ExplosionEvents.cell(host, world, blocks);
            if (broken == null || piston == null) return "cancel";
            int experience = input.readInt(), count = input.readUnsignedShort();
            var original = new ArrayList<net.minecraft.world.item.ItemStack>(count);
            var drops = new ArrayList<org.bukkit.inventory.ItemStack>(count);
            for (int i = 0; i < count; i++) {
                var item = net.minecraft.world.item.ItemStack.STREAM_CODEC.decode(input);
                original.add(item);
                drops.add(org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitCopy(item));
            }
            if (input.isReadable()) return "cancel";
            var event = new io.papermc.paper.event.block.BlockBreakBlockEvent(broken, piston, drops);
            event.setExpToDrop(experience);
            host.manager.callEvent(event);
            return event.getExpToDrop() + " " + TrialEvents.edits(original, event.getDrops());
        } finally {
            input.release();
        }
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        var bytes = ByteBuffer.wrap(data, 0, length);
        int extend = Byte.toUnsignedInt(bytes.get()), direction = Byte.toUnsignedInt(bytes.get());
        if (extend > 1 || direction > 5) return "cancel";
        var face = CraftBlock.notchToBlockFace(Direction.from3DDataValue(direction));
        Block base = null;
        var affected = new ArrayList<Block>((length - 14) / 12);
        while (bytes.hasRemaining()) {
            int x = bytes.getInt(), y = bytes.getInt(), z = bytes.getInt();
            if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4))
                return "cancel";
            var block = world.getBlockAt(x, y, z);
            if (base == null) base = block;
            else affected.add(block);
        }
        if (base == null || base.getType() != Material.PISTON && base.getType() != Material.STICKY_PISTON) return "cancel";
        BlockPistonEvent event = extend != 0 ? new BlockPistonExtendEvent(base, List.copyOf(affected), face)
            : new BlockPistonRetractEvent(base, List.copyOf(affected), face);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }
}
