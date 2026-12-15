import io.netty.buffer.Unpooled;
import io.papermc.paper.event.block.CompostItemEvent;
import io.papermc.paper.event.entity.EntityCompostItemEvent;
import io.papermc.paper.event.player.PlayerFlowerPotManipulateEvent;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.FlowerPotBlock;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Villager;

final class GardenEvents {
    static boolean berries(Block block) {
        return switch (block.getType()) {
            case SWEET_BERRY_BUSH, CAVE_VINES, CAVE_VINES_PLANT -> true;
            default -> false;
        };
    }

    static boolean picked(net.minecraft.world.level.block.state.BlockState before,
                          net.minecraft.world.level.block.state.BlockState after) {
        var berries = net.minecraft.world.level.block.CaveVines.BERRIES;
        return before.getBlock() instanceof net.minecraft.world.level.block.CaveVines
            && before.getValue(berries) && after == before.setValue(berries, false);
    }

    static boolean isPot(Block block) {
        return ((CraftBlockData) block.getBlockData()).getState().getBlock() instanceof FlowerPotBlock;
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            var world = LiveHost.captured(host).world;
            if (!host.owns(world, x >> 4, z >> 4) || player != null && player.getWorld() != world) return "cancel";
            var block = world.getBlockAt(x, y, z);
            if (action == 219) {
                if (player == null || !berries(block)) return "cancel";
                int hand = input.readUnsignedByte(), count = input.readUnsignedByte();
                if (hand > 1) return "cancel";
                var original = new java.util.ArrayList<ItemStack>(count);
                var drops = new java.util.ArrayList<org.bukkit.inventory.ItemStack>(count);
                for (int i = 0; i < count; i++) {
                    var item = ItemStack.STREAM_CODEC.decode(input);
                    original.add(item);
                    drops.add(CraftItemStack.asBukkitCopy(item));
                }
                if (input.isReadable()) return "cancel";
                var event = new org.bukkit.event.player.PlayerHarvestBlockEvent(player, block,
                    hand == 0 ? org.bukkit.inventory.EquipmentSlot.HAND : org.bukkit.inventory.EquipmentSlot.OFF_HAND, drops);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : TrialEvents.edits(original, event.getItemsHarvested());
            }
            if (action == 184) {
                if (player == null || !isPot(block)) return "cancel";
                boolean placing = input.readBoolean();
                var item = ItemStack.STREAM_CODEC.decode(input);
                if (input.isReadable() || item.isEmpty()) return "cancel";
                var event = new PlayerFlowerPotManipulateEvent(player, block, CraftItemStack.asBukkitCopy(item), placing);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (block.getType() != Material.COMPOSTER) return "cancel";
            int layers = input.readInt(), kind = input.readUnsignedByte();
            if (kind > 2 || (kind == 1) != (player != null)) return "cancel";
            Entity source = player;
            if (kind == 2) {
                var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
                if (!(mob instanceof Villager) || mob.isDead()) return "cancel";
                source = mob;
                MobSnapshot.current.set(mob);
            }
            var original = ItemStack.STREAM_CODEC.decode(input);
            if (input.isReadable() || original.isEmpty()) return "cancel";
            var item = CraftItemStack.asBukkitMirror(original);
            CompostItemEvent event = source == null ? new CompostItemEvent(block, item, layers)
                : new EntityCompostItemEvent(source, block, item, layers);
            host.manager.callEvent(event);
            if (event instanceof EntityCompostItemEvent entity && entity.isCancelled()) return "cancel";
            return "layers " + event.getLevelsToRaise();
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }
}
