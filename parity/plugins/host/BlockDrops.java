import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.level.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Item;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockDropItemEvent;

/** A prepared entity has an ID and UUID but has not entered the world.
 * Stack and pickup edits are applied before publication. */
final class BlockDrops {
    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int x = bytes.readInt(), y = bytes.readInt(), z = bytes.readInt();
            var world = player.getWorld();
            if (!host.ownsEntity(player) || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var level = host.worlds.level(host.worlds.index(world));
            var block = world.getBlockAt(x, y, z);
            var old = level.snapshot(block, Block.stateById(bytes.readInt()));
            var items = new ArrayList<Item>();
            var pending = new ArrayList<GroundItemView>();
            var original = new IdentityHashMap<Item, Boolean>();
            for (int i = bytes.readUnsignedShort(); i > 0; --i) {
                var drop = new GroundItemView(bytes, world, false);
                items.add(drop.view);
                pending.add(drop);
                original.put(drop.view, false);
            }
            if (bytes.isReadable()) throw new IllegalStateException("Unexpected drop bytes");
            var event = new BlockDropItemEvent(block, old, player, items);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            // Reject fabricated and duplicate handles before publishing any items.
            for (var item : items) {
                if (original.replace(item, true) != Boolean.FALSE) return "cancel";
            }
            boolean changed = false;
            var reply = new StringBuilder("drops");
            for (var drop : pending) {
                long edit = original.get(drop.view) ? drop.change() : 1;
                if (edit < 0) return "cancel";
                changed |= edit != 0 || drop.pickupChanged();
                reply.append(' ').append(edit).append(' ').append(drop.pickupEdits());
            }
            return changed ? reply.toString() : "keep";
        } finally {
            bytes.release();
        }
    }
}
