import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.world.item.Items;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.craftbukkit.entity.CraftArmorStand;
import org.bukkit.craftbukkit.entity.CraftExperienceOrb;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.damage.DamageSource;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.player.PlayerItemMendEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionDefault;
import org.bukkit.plugin.Plugin;

import static org.mockito.Mockito.*;

final class LaneARegression {
    interface Tick {
        void run() throws Exception;
    }

    static void run(ConsoleCommandSender console, Tick tick) throws Exception {
        consolePermissions(console, tick);
        pass(471);
        experienceEdits();
        pass(489);
        tradeEdits();
        pass(490);
        standDeathEdits();
        pass(492);
    }

    private static void consolePermissions(ConsoleCommandSender console, Tick tick) throws Exception {
        var node = new Permission("rustolia.regression.console", PermissionDefault.FALSE);
        console.getServer().getPluginManager().addPermission(node);
        var plugin = mock(Plugin.class);
        when(plugin.isEnabled()).thenReturn(true);

        check(console.isOp() && !console.hasPermission(node) && !console.hasPermission(node.getName()));
        var attachment = console.addAttachment(plugin);
        attachment.setPermission(node, true);
        console.recalculatePermissions();
        check(console.isPermissionSet(node) && console.isPermissionSet(node.getName()));
        check(console.hasPermission(node) && console.hasPermission(node.getName()));
        check(console.getEffectivePermissions().stream().anyMatch(info ->
            info.getAttachment() == attachment && info.getPermission().equals(node.getName())));
        console.removeAttachment(attachment);
        check(!console.isPermissionSet(node) && !console.hasPermission(node.getName()));

        var named = console.addAttachment(plugin, node.getName(), true);
        check(console.hasPermission(node));
        check(named.remove());
        var timed = console.addAttachment(plugin, 2);
        timed.setPermission(node, true);
        var timedNamed = console.addAttachment(plugin, node.getName(), true, 2);
        check(console.hasPermission(node) && timedNamed != timed);
        tick.run();
        check(!console.isPermissionSet(node) && !console.hasPermission(node.getName()));
    }

    private static void experienceEdits() {
        var tag = new CompoundTag();
        tag.store("UUID", net.minecraft.core.UUIDUtil.CODEC, UUID.randomUUID());
        tag.store("Pos", Vec3.CODEC, Vec3.ZERO);
        tag.putInt("Value", 8);
        tag.putInt("Count", 3);
        CraftExperienceOrb orb = ExperienceEvents.snapshot(23, tag, mock(World.class));
        check(orb.getExperience() == 8 && orb.getCount() == 3);
        orb.setExperience(14);
        orb.setCount(5);
        check(orb.getExperience() == 14 && orb.getCount() == 5);

        var item = new net.minecraft.world.item.ItemStack(Items.IRON_PICKAXE);
        item.setDamageValue(12);
        var original = item.copy();
        var event = new PlayerItemMendEvent(mock(org.bukkit.entity.Player.class),
            CraftItemStack.asBukkitMirror(item), EquipmentSlot.HAND, orb, 8, 4);
        event.getItem().editMeta(Damageable.class, meta -> meta.setDamage(17));
        event.setRepairAmount(6);
        check(ExperienceEvents.mendReply(ExperienceEvents.mending(event, original), orb)
            .startsWith("repair 6 14 5 "));
        event.setCancelled(true);
        check(ExperienceEvents.mendReply(ExperienceEvents.mending(event, original), orb)
            .startsWith("repair_cancel 14 5 "));
    }

    private static void tradeEdits() {
        var offer = new MerchantRecipe(new ItemStack(Material.APPLE, 2), 3, 9, false, 11, 0.5f, 2, -1, true);
        offer.addIngredient(new ItemStack(Material.EMERALD, 4));
        offer.addIngredient(new ItemStack(Material.GOLD_INGOT));
        var reply = VillagerEvents.tradeReply(1, offer, true);
        check(reply.startsWith("trade 9|"));
        var bytes = io.netty.buffer.Unpooled.wrappedBuffer(java.util.HexFormat.of().parseHex(reply.substring(8)));
        try {
            check(bytes.readInt() == 3 && bytes.readInt() == 9 && bytes.readInt() == 11);
            check(bytes.readInt() == 2 && bytes.readInt() == -1 && bytes.readFloat() == 0.5f);
            check(bytes.readUnsignedByte() == 2 && bytes.isReadable());
        } finally {
            bytes.release();
        }
    }

    private static void standDeathEdits() {
        var drops = new ArrayList<>(List.of(new ItemStack(Material.ARMOR_STAND)));
        var event = new EntityDeathEvent(mock(CraftArmorStand.class), mock(DamageSource.class), drops);
        drops.clear();
        event.setDroppedExp(17);
        check(StandEvents.deathReply(event).equals("death 17 0 "));
        drops.add(new ItemStack(Material.DIAMOND, 2));
        check(StandEvents.deathReply(event).startsWith("death 17 1 "));
        event.setCancelled(true);
        check(StandEvents.deathReply(event).equals("cancel"));
    }

    private static void check(boolean condition) {
        if (!condition) throw new AssertionError("Plugin callback regression");
    }

    private static void pass(int issue) {
        net.minecraft.server.Bootstrap.realStdoutPrintln("PASS #" + issue);
    }
}
