import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerSwapWithEquipmentSlotEvent;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.Material;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerItemBreakEvent;
import org.bukkit.event.player.PlayerItemDamageEvent;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.EquipmentSlot;

final class WearProbe {
    private static void encode(RegistryFriendlyByteBuf bytes, int damage) {
        bytes.writeVarInt(1).writeVarInt(Item.getId(Items.IRON_HELMET)).writeVarInt(1).writeVarInt(0);
        bytes.writeVarInt(BuiltInRegistries.DATA_COMPONENT_TYPE.getId(DataComponents.DAMAGE)).writeVarInt(damage);
    }

    static void run(LiveHost host, CraftPlayer player) {
        int limit = new ItemStack(Items.IRON_HELMET).getMaxDamage();
        var count = new AtomicInteger();
        var plugin = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(PlayerItemDamageEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerItemDamageEvent) raw;
                if (event.getPlayer() != player || event.getDamage() != 1 || event.getOriginalDamage() != 3
                    || event.getItem().getType() != Material.IRON_HELMET
                    || CraftItemStack.asNMSCopy(event.getItem()).getDamageValue() != limit - 1) return;
                if (count.incrementAndGet() == 1) event.setCancelled(true);
                else event.setDamage(-2);
            }, plugin);
        host.manager.registerEvent(PlayerItemBreakEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerItemBreakEvent) raw;
                var item = event.getBrokenItem();
                if (event.getPlayer() == player && item.getType() == Material.IRON_HELMET && item.getAmount() == 1
                    && CraftItemStack.asNMSCopy(item).getDamageValue() == limit) count.incrementAndGet();
            }, plugin);
        var swaps = new AtomicInteger();
        host.manager.registerEvent(PlayerSwapWithEquipmentSlotEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerSwapWithEquipmentSlotEvent) raw;
                var inHand = event.getItemInHand();
                if (event.getPlayer() != player || event.getSlot() != EquipmentSlot.HEAD
                    || CraftItemStack.asNMSCopy(inHand).getDamageValue() != 7) return;
                inHand.setAmount(0);
                if (event.getItemInHand().getAmount() != 1) return;
                if (event.getItemToSwap().getType() == Material.DIAMOND_HELMET) event.setCancelled(true);
                else if (!event.getItemToSwap().isEmpty()) return;
                swaps.incrementAndGet();
            }, plugin);
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            bytes.writeInt(1).writeInt(3);
            encode(bytes, limit - 1);
            if (!"cancel".equals(LifeEvents.dispatch(host, player, 51, bytes.array(), bytes.writerIndex()))
                || !"wear -2".equals(LifeEvents.dispatch(host, player, 51, bytes.array(), bytes.writerIndex()))) {
                throw new AssertionError("Item damage veto or edit");
            }
            bytes.clear();
            encode(bytes, limit);
            if (!"allow".equals(LifeEvents.dispatch(host, player, 52, bytes.array(), bytes.writerIndex()))
                || count.get() != 3) throw new AssertionError("Item break");
            bytes.clear().writeByte(39);
            encode(bytes, 7);
            int before = bytes.writerIndex();
            bytes.writeVarInt(1).writeVarInt(Item.getId(Items.DIAMOND_HELMET)).writeVarInt(0).writeVarInt(0);
            if (!"cancel".equals(LifeEvents.dispatch(host, player, 66, bytes.array(), bytes.writerIndex()))) {
                throw new AssertionError("Equipment veto");
            }
            bytes.writerIndex(before).writeByte(0);
            if (!"allow".equals(LifeEvents.dispatch(host, player, 66, bytes.array(), bytes.writerIndex()))) {
                throw new AssertionError("Equip into empty slot");
            }
            bytes.setByte(0, 36);
            if (!"cancel".equals(LifeEvents.dispatch(host, player, 66, bytes.array(), bytes.writerIndex()))
                || swaps.get() != 2) throw new AssertionError("Equipment slot mismatch");
        } finally {
            bytes.release();
        }
        System.out.println("WEAR PROBE reduction, veto, edit and break");
        System.out.println("EQUIP PROBE occupied veto empty slot and stack copies");
    }
}
