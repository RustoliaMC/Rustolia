import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.*;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.view.CraftStonecutterView;
import static org.mockito.Mockito.*;

public final class StonecutterTrace {
    final Player player = mock(Player.class);
    final ServerLevel level = mock(ServerLevel.class);
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final ProtocolInfo<ServerGamePacketListener> server;
    final DataOutputStream out;
    final RecipeManager recipes;
    StonecutterMenu menu;
    int row;
    final java.util.List<ItemStack> drops = new java.util.ArrayList<>();

    StonecutterTrace(RegistryAccess.Frozen access, RecipeManager recipes, DataOutputStream out) {
        this.recipes = recipes;
        this.out = out;
        buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        server = GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access), new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return false; }
            public boolean canUseCommandBlocks() { return false; }
        });
        when(level.recipeAccess()).thenReturn(recipes);
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(player.level()).thenReturn(level);
        when(player.canDropItems()).thenReturn(true);
        var dropped = mock(net.minecraft.world.entity.item.ItemEntity.class);
        when(player.drop(any(ItemStack.class), anyBoolean(), any())).thenAnswer(call -> {
            ItemStack stack = call.getArgument(0);
            if (!stack.isEmpty()) drops.add(stack.copy());
            return dropped;
        });
    }
    void flush() throws Exception {
        out.writeInt(buf.readableBytes());
        buf.readBytes(out, buf.readableBytes());
        buf.clear();
    }
    void packet(Packet<? super ClientGamePacketListener> packet) throws Exception {
        client.codec().encode(buf, packet);
        flush();
    }
    void snapshot() throws Exception {
        out.writeInt(menu.getNumberOfVisibleRecipes());
        packet(new ClientboundContainerSetDataPacket(14, 0, menu.getSelectedRecipeIndex()));
        packet(new ClientboundContainerSetContentPacket(14, menu.incrementStateId(), menu.getItems(), menu.getCarried()));
    }
    void scenario(ItemStack stack, int selection) throws Exception {
        scenario(stack, selection, 0);
    }
    void scenario(ItemStack stack, int selection, int test) throws Exception {
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        var view = mock(CraftStonecutterView.class);
        menu = new StonecutterMenu(14, inventory) {
            @Override public CraftStonecutterView getBukkitView() { return view; }
        };
        player.containerMenu = menu;
        out.writeInt(BuiltInRegistries.ITEM.getId(stack.getItem()));
        out.writeInt(stack.getCount());
        menu.getSlot(29).set(stack.copy());
        packet(new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.stonecutter")));
        snapshot();
        menu.clicked(29, 0, ContainerInput.QUICK_MOVE, player);
        snapshot();
        server.codec().encode(buf, new ServerboundContainerButtonClickPacket(14, selection));
        flush();
        menu.clickMenuButton(player, selection);
        int fill = test == 1 ? 63 : (test == 2 ? 64 : 0);
        out.writeInt(fill);
        if (fill != 0) {
            for (int slot = 2; slot < 37; ++slot) menu.getSlot(slot).set(new ItemStack(Items.DIRT, 64));
            menu.getSlot(37).set(new ItemStack(Items.STONE_SLAB, fill));
        }
        snapshot();
        var mode = switch (row++ % 4) {
            case 1 -> ContainerInput.QUICK_MOVE;
            case 2 -> ContainerInput.SWAP;
            default -> ContainerInput.PICKUP;
        };
        if (test != 0) mode = test <= 2 ? ContainerInput.QUICK_MOVE : ContainerInput.THROW;
        int button = mode == ContainerInput.SWAP ? 3 : row % 2;
        if (mode == ContainerInput.THROW) button = test - 3;
        out.writeInt(mode.ordinal());
        out.writeInt(button);
        menu.clicked(1, button, mode, player);
        out.writeInt(drops.size());
        for (var stackDrop : drops) {
            out.writeInt(BuiltInRegistries.ITEM.getId(stackDrop.getItem()));
            out.writeInt(stackDrop.getCount());
        }
        drops.clear();
        snapshot();
        menu.clicked(0, 0, ContainerInput.QUICK_MOVE, player);
        snapshot();
    }
    void scenarios() throws Exception {
        packet(StonecutterDump.update(recipes));
        var all = recipes.stonecutterRecipes();
        for (var item : BuiltInRegistries.ITEM) {
            var stack = new ItemStack(item, 4);
            int choices = all.selectByInput(stack).size();
            for (int i = 0; i < choices; ++i) scenario(stack, i);
        }
        scenario(new ItemStack(Items.STONE, 64), 256);
        scenario(new ItemStack(Items.COBBLESTONE), 0);
        scenario(new ItemStack(Items.DIRT), 0);
        scenario(new ItemStack(Items.STONE), 0);
        var stone = new ItemStack(Items.STONE, 4);
        var choices = all.selectByInput(stone).entries();
        for (int i = 0; i < choices.size(); i++) {
            var recipe = choices.get(i).recipe().recipe().orElseThrow().value();
            if (recipe.assemble(new SingleRecipeInput(stone)).is(Items.STONE_SLAB)) {
                for (int test = 1; test <= 4; test++) scenario(stone, i, test);
            }
        }
    }
    static void run(RegistryAccess.Frozen access, RecipeManager manager, Path path) throws Exception {
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        var plugins = mock(org.bukkit.plugin.PluginManager.class);
        try (var bukkit = mockStatic(Bukkit.class);
             var facade = mockStatic(MinecraftServer.class);
             var events = mockStatic(CraftEventFactory.class);
             var out = new DataOutputStream(Files.newOutputStream(path.resolve("trace")))) {
            facade.when(MinecraftServer::getServer).thenReturn(instance);
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            var trace = new StonecutterTrace(access, manager, out);
            try {
                trace.scenarios();
                Bootstrap.realStdoutPrintln("TRACE stonecutter menus " + trace.row);
            } finally {
                trace.buf.release();
            }
        }
    }
}
