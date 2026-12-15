import io.canvasmc.canvas.GlobalConfiguration;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.ItemStackWithSlot;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.ChestMenu;
import net.minecraft.world.inventory.PlayerEnderChestContainer;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.EnderChestBlock;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import static org.mockito.Mockito.*;

/** Exercise the actual Canvas permission resolver and player storage codecs. */
public final class EnderTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var registry = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(registry).forEach(entry -> entry.apply());
        var root = Path.of(args[0]);
        var original = NbtIo.read(root.resolve("input.nbt"));
        var config = GlobalConfiguration.getInstance().purpurContainers;
        var open = EnderChestBlock.class.getDeclaredMethod("getEnderChestSixRows",
            int.class, Inventory.class, Player.class, PlayerEnderChestContainer.class);
        open.setAccessible(true);
        var result = new StringBuilder();
        int id = 0;
        for (var line : Files.readAllLines(root.resolve("cases"))) {
            var fields = line.split(" ");
            config.enderChestSixRows = Boolean.parseBoolean(fields[0]);
            config.enderChestPermissionRows = Boolean.parseBoolean(fields[1]);
            config.enderChestPersistHiddenRows = Boolean.parseBoolean(fields[2]);
            var grants = Arrays.asList(fields).subList(3, fields.length);
            var player = mock(ServerPlayer.class);
            var view = mock(CraftPlayer.class);
            when(player.getBukkitEntity()).thenReturn(view);
            when(view.hasPermission(anyString())).thenAnswer(call -> grants.contains((String) call.getArgument(0)));
            player.sixRowEnderchestSlotCount = -1;
            var container = new PlayerEnderChestContainer(player);
            var inventory = new Inventory(player, new EntityEquipment());
            when(player.getInventory()).thenReturn(inventory);
            var reporter = new ProblemReporter.Collector();
            var input = TagValueInput.create(reporter, registry, original);
            container.fromSlots(input.listOrEmpty("EnderItems", ItemStackWithSlot.CODEC));
            ChestMenu menu = config.enderChestSixRows
                ? (ChestMenu) open.invoke(Blocks.ENDER_CHEST, 1, inventory, player, container)
                : ChestMenu.threeRows(1, inventory, container);
            int visible = menu.getRowCount();
            if (menu.slots.size() != visible * 9 + 36 || container.getContainerSize() != visible * 9) {
                throw new AssertionError("Wrong menu shape");
            }
            container.setItem(visible * 9 - 1, new ItemStack(Items.GOLD_INGOT, 9));
            var output = TagValueOutput.createWithContext(reporter, registry);
            container.storeAsSlots(output.list("EnderItems", ItemStackWithSlot.CODEC));
            if (!reporter.isEmpty()) throw new AssertionError(reporter.getReport());
            NbtIo.write(output.buildResult(), root.resolve(id++ + ".nbt"));
            result.append(visible).append('\n');
        }
        Files.writeString(root.resolve("rows"), result);
    }
}
