import io.netty.buffer.Unpooled;
import io.papermc.paper.event.block.VaultChangeStateEvent;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Block;
import org.bukkit.block.TrialSpawner;
import org.bukkit.block.data.type.Vault;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockDispenseLootEvent;
import org.bukkit.event.block.VaultDisplayItemEvent;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.event.entity.TrialSpawnerSpawnEvent;
import org.bukkit.loot.LootTable;

final class TrialEvents {
    private static Block block(LiveHost host, FriendlyByteBuf input) {
        var world = LiveHost.captured(host).world;
        int x = input.readInt(), y = input.readInt(), z = input.readInt();
        return host.owns(world, x >> 4, z >> 4) ? world.getBlockAt(x, y, z) : null;
    }

    static String spawn(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var block = block(host, input);
            if (block == null || block.getType() != Material.TRIAL_SPAWNER
                || !(block.getState() instanceof TrialSpawner spawner)) return "cancel";
            var mob = MobSnapshot.read(host, input.readInt(), input, 0, SpawnReason.TRIAL_SPAWNER,
                null, block.getWorld());
            if (mob.isDead() || input.isReadable()) return "cancel";
            MobSnapshot.current.set(mob);
            var event = new TrialSpawnerSpawnEvent(mob, spawner);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String vault(LiveHost host, Player player, byte[] data, int length) {
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte();
            var block = block(host, input);
            if (block == null || player != null && block.getWorld() != player.getWorld()) return "cancel";
            boolean vault = block.getType() == Material.VAULT;
            if (!vault && (block.getType() != Material.TRIAL_SPAWNER || player != null || action != 1)) {
                return "cancel";
            }
            if (action == 0) {
                int from = input.readUnsignedByte(), to = input.readUnsignedByte();
                var states = Vault.State.values();
                if (input.isReadable() || from >= states.length || to >= states.length
                    || ((Vault) block.getBlockData()).getVaultState() != states[from]) return "cancel";
                var event = new VaultChangeStateEvent(block, player, states[from], states[to]);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            LootTable table = null;
            if (action == 1) {
                var key = NamespacedKey.fromString(input.readCharSequence(
                    input.readUnsignedByte(), StandardCharsets.US_ASCII).toString());
                if (key == null) return "cancel";
                table = RustWorld.adapter(LootTable.class, (proxy, method, args) -> switch (method.getName()) {
                    case "getKey", "key" -> key;
                    default -> throw new UnsupportedOperationException(method.toString());
                });
            } else if (action != 2 || player != null) return "cancel";

            int count = input.readUnsignedShort();
            if (action == 2 && count > 1) return "cancel";
            var original = new ArrayList<ItemStack>(count);
            var items = new ArrayList<org.bukkit.inventory.ItemStack>(count);
            for (int i = 0; i < count; i++) {
                var stack = ItemStack.STREAM_CODEC.decode(input);
                original.add(stack);
                items.add(CraftItemStack.asBukkitCopy(stack));
            }
            if (input.isReadable()) return "cancel";
            if (action == 2) {
                var display = items.isEmpty() ? CraftItemStack.asBukkitCopy(ItemStack.EMPTY) : items.getFirst();
                var event = new VaultDisplayItemEvent(block, display);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                return event.getDisplayItem() == null ? "items" : edits(original, List.of(event.getDisplayItem()));
            }
            var event = new BlockDispenseLootEvent(player, block, items, table);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : edits(original, event.getDispensedLoot());
        } finally {
            input.release();
        }
    }

    // Refer to unchanged stacks by index so moving a stack preserves its entire component patch.
    static String edits(List<ItemStack> original, List<org.bukkit.inventory.ItemStack> result) {
        var reply = new StringBuilder("items");
        boolean unchanged = result.size() == original.size();
        for (int i = 0; i < result.size(); i++) {
            var item = result.get(i);
            var stack = CraftItemStack.asNMSCopy(item);
            if (i < original.size() && ItemStack.matches(stack, original.get(i))) {
                reply.append(" #").append(i);
                continue;
            }
            unchanged = false;
            if (stack.isEmpty()) continue;
            int index = 0;
            while (index < original.size() && !ItemStack.matches(stack, original.get(index))) index++;
            if (index < original.size()) {
                reply.append(" #").append(index);
            } else {
                long encoded = ItemChanges.encode(ItemStack.EMPTY, item);
                if (encoded < 256) return "cancel";
                reply.append(' ').append(encoded);
            }
        }
        if (unchanged) return "allow";
        return result.size() <= 256 ? reply.toString() : "cancel";
    }
}
