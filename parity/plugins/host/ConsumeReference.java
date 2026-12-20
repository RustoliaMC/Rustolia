import io.canvasmc.canvas.WorldConfig;
import java.nio.file.Path;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundBundlePacket;
import net.minecraft.network.protocol.game.ClientboundEntityEventPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import net.minecraft.util.RandomSource;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.item.ItemStack;
import org.bukkit.command.Command;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.inventory.PlayerInventory;
import org.bukkit.plugin.java.JavaPlugin;
import static org.mockito.Mockito.*;

/** No game world or TCP client. The assembled player completes the active
 * stack through LivingEntity, Consumable and FoodData with the real plugin.
 * Hand storage, menu and packet delivery are instrumented boundaries. */
public final class ConsumeReference {
    private static void run(CraftServer server, ServerLevel level, JavaPlugin listener) throws Exception {
        var config = mock(WorldConfig.class);
        config.disableCriterionTrigger = true;
        when(level.canvasConfig()).thenReturn(config);
        when(level.getCraftServer()).thenReturn(server);
        var minecraft = mock(MinecraftServer.class);
        when(level.getServer()).thenReturn(minecraft);
        when(minecraft.getPlayerList()).thenReturn(mock(PlayerList.class));
        var view = mock(CraftPlayer.class, EntityAdapterDefaults::mockDefault);
        when(view.getServer()).thenReturn(server);
        when(view.getUniqueId()).thenReturn(new UUID(0, 4));
        when(server.isOwnedByCurrentRegion(view)).thenReturn(true);
        var player = mock(ServerPlayer.class);
        when(player.level()).thenReturn(level);
        when(player.getRandom()).thenReturn(RandomSource.create(471));
        when(player.getBukkitEntity()).thenReturn(view);
        var food = new FoodData();
        when(player.getFoodData()).thenReturn(food);
        when(view.getFoodLevel()).thenAnswer(call -> food.getFoodLevel());
        doAnswer(call -> {
            ConsumeClient.trace("food " + food.getFoodLevel() + " " + food.getSaturationLevel());
            return null;
        }).when(view).sendHealthUpdate();
        doAnswer(call -> {
            view.sendHealthUpdate();
            return null;
        }).when(view).updateScaledHealth();
        var command = mock(Command.class);
        when(command.getName()).thenReturn("garden");
        if (!listener.onCommand(view, command, "garden", new String[]{"taste"})) {
            throw new AssertionError("Tasting not enabled");
        }
        doAnswer(call -> {
            ConsumeClient.trace(call.getArgument(0));
            return null;
        }).when(view).sendMessage(anyString());
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doAnswer(call -> {
            if (call.getArgument(0) instanceof ClientboundEntityEventPacket event) {
                ConsumeClient.trace("complete " + event.getEventId());
            } else if (call.getArgument(0) instanceof ClientboundBundlePacket bundle) {
                if (bundle.subPackets().iterator().hasNext()) throw new AssertionError("Unexpected effects");
                ConsumeClient.trace("bundle");
            } else throw new AssertionError("Unexpected direct packet");
            return null;
        }).when(player.connection).send(any(Packet.class));
        player.containerMenu = mock(InventoryMenu.class);
        doAnswer(call -> {
            ConsumeClient.trace("force " + call.getArgument(0));
            return null;
        }).when(player.containerMenu).forceHeldSlot(any());
        var held = new ItemStack[]{ItemStack.EMPTY};
        var inventory = mock(PlayerInventory.class);
        when(view.getInventory()).thenReturn(inventory);
        when(inventory.getItemInMainHand()).thenAnswer(call ->
            CraftItemStack.asBukkitCopy(player.getItemInHand(InteractionHand.MAIN_HAND)));
        when(inventory.getItemInOffHand()).thenAnswer(call ->
            CraftItemStack.asBukkitCopy(player.getItemInHand(InteractionHand.OFF_HAND)));
        when(player.getItemInHand(any())).thenAnswer(call ->
            call.getArgument(0) == player.getUsedItemHand() ? held[0] : ItemStack.EMPTY);
        doAnswer(call -> {
            if (call.getArgument(0) != player.getUsedItemHand()) throw new AssertionError("Incorrect hand");
            held[0] = call.getArgument(1);
            return null;
        }).when(player).setItemInHand(any(), any());
        var use = LivingEntity.class.getDeclaredField("useItem");
        use.setAccessible(true);
        when(player.isUsingItem()).thenAnswer(call -> !((ItemStack) use.get(player)).isEmpty());
        doCallRealMethod().when(player).stopUsingItem();
        doCallRealMethod().when(player).completeUsingItem();
        for (var trial : ConsumeClient.trials()) {
            when(player.getUsedItemHand()).thenReturn(trial.hand());
            when(player.hasInfiniteMaterials()).thenReturn(trial.creative());
            held[0] = new ItemStack(trial.item(), trial.count());
            use.set(player, held[0]);
            player.completeUsingItem();
            if (player.isUsingItem()) throw new AssertionError("Active item left after completion");
            ConsumeClient.result(held[0]);
        }
        Bootstrap.realStdoutPrintln("CANVAS VERIFIED CONSUMPTION");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        PluginProbe.reference(Path.of(args[0]), Path.of(args[1]), ConsumeReference::run);
    }
}
