import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.PlayerInventory;
import org.bukkit.plugin.java.JavaPlugin;
import static org.mockito.Mockito.*;

/** Independent JVM. Run the real factory, including cancellation and the
 * transfer of edited XP into the server player, with the same API listener. */
public final class DeathReference {
    private static void run(CraftServer server, ServerLevel level, JavaPlugin listener) {
        var player = mock(CraftPlayer.class, EntityAdapterDefaults::mockDefault);
        var world = Bukkit.getWorld("fixture");
        when(player.getWorld()).thenReturn(world);
        when(player.getUniqueId()).thenReturn(new UUID(0, 1));
        when(player.getMaxHealth()).thenReturn(20.);
        when(player.isDead()).thenReturn(true);
        var max = mock(org.bukkit.attribute.AttributeInstance.class);
        when(max.getValue()).thenReturn(20.);
        when(player.getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH)).thenReturn(max);
        doReturn(true).when(server).isOwnedByCurrentRegion(player);
        doReturn(true).when(server).isOwnedByCurrentRegion(world, 98, 2);
        var inventory = mock(PlayerInventory.class);
        when(player.getInventory()).thenReturn(inventory);
        var maximum = mock(net.minecraft.world.entity.ai.attributes.AttributeInstance.class);
        when(maximum.getValue()).thenReturn(20.);
        var handle = mock(ServerPlayer.class);
        when(handle.getAttribute(Attributes.MAX_HEALTH)).thenReturn(maximum);
        when(handle.getBukkitEntity()).thenReturn(player);
        when(handle.level()).thenReturn(level);
        when(handle.getSoundSource()).thenReturn(SoundSource.PLAYERS);
        var command = mock(Command.class);
        when(command.getName()).thenReturn("garden");
        var pickaxe = new ItemStack(Items.DIAMOND_PICKAXE);
        pickaxe.setDamageValue(7);
        when(inventory.getItemInMainHand()).thenReturn(CraftItemStack.asBukkitCopy(pickaxe));
        for (String trial : List.of("veto", "retain", "keep")) {
            boolean keep = trial.equals("keep");
            var extra = keep ? new ItemStack(Items.EMERALD, 2) : new ItemStack(Items.APPLE, 3);
            when(inventory.getItem(1)).thenReturn(CraftItemStack.asBukkitCopy(extra));
            when(player.getLevel()).thenReturn(keep ? 3 : 0);
            when(handle.getExpReward(level, null)).thenReturn(keep ? 21 : 0);
            var drops = new ArrayList<Entity.DefaultDrop>();
            drops.add(new Entity.DefaultDrop(pickaxe.copy(), item -> { throw new AssertionError("Dropped tool"); }));
            drops.add(new Entity.DefaultDrop(extra.copy(), item -> { throw new AssertionError("Unedited drop"); }));
            if (!listener.onCommand(player, command, "garden", new String[]{"death", trial})) {
                throw new AssertionError("Trial not armed");
            }
            var event = CraftEventFactory.callPlayerDeathEvent(handle, LifeEvents.source("fall"), drops,
                Component.text("DeathTrial fell from a high place"), true, false);
            boolean valid = switch (trial) {
                case "veto" -> event.isCancelled() && event.getReviveHealth() == 9 && handle.newLevel == 0;
                case "retain" -> !event.isCancelled() && !event.getKeepInventory() && !handle.keepLevel
                    && !event.shouldDropExperience() && handle.expToDrop == 11 && event.getDrops().isEmpty()
                    && handle.newLevel == 2 && handle.newTotalExp == 16 && handle.newExp == 11
                    && event.getItemsToKeep().size() == 2 && event.getItemsToKeep().getFirst().equals(inventory.getItemInMainHand())
                    && event.deathMessage().equals(Component.text("A gardener fell"))
                    && event.deathScreenMessageOverride().equals(Component.text("Plant a new garden"));
                case "keep" -> !event.isCancelled() && event.getKeepInventory() && handle.keepLevel
                    && event.shouldDropExperience() && handle.expToDrop == 7 && !event.getShowDeathMessages()
                    && drops.size() == 1 && drops.getFirst().stack().getType() == org.bukkit.Material.IRON_INGOT
                    && drops.getFirst().stack().getAmount() == 2;
                default -> false;
            };
            if (!valid) throw new AssertionError("Unexpected Canvas death result for " + trial);
            Bootstrap.realStdoutPrintln("DEATH FACTORY " + trial);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        PluginProbe.reference(Path.of(args[0]), Path.of(args[1]), DeathReference::run);
    }
}
