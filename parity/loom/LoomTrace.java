import com.google.gson.Gson;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.stream.IntStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundContainerSetContentPacket;
import net.minecraft.network.protocol.game.ClientboundContainerSetDataPacket;
import net.minecraft.network.protocol.game.ClientboundOpenScreenPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.LoomMenu;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.entity.BannerPatternLayers;
import net.minecraft.world.level.block.entity.BannerPatterns;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import static org.mockito.Mockito.*;

/** Real menu slots, tagged pattern providers, button code and packet codecs.
 * The isolated player has no connection or plugin listeners. */
public final class LoomTrace {
    record Step(String action, int index, boolean accepted, List<String> options, int selection,
                int[] data, int[] content) {}
    record Scenario(String template, int layers, int[] open, List<Step> steps) {}

    private final RegistryAccess.Frozen access;
    private final Player player = mock(Player.class);
    private final ProtocolInfo<ClientGamePacketListener> client;
    private final List<Scenario> rows = new ArrayList<>();
    private LoomMenu menu;

    private LoomTrace(RegistryAccess.Frozen access) {
        this.access = access;
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var level = mock(ServerLevel.class);
        var view = mock(CraftPlayer.class);
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(player.registryAccess()).thenReturn(access);
        when(player.level()).thenReturn(level);
        when(player.getBukkitEntity()).thenReturn(view);
    }

    private int[] packet(Packet<? super ClientGamePacketListener> packet) {
        var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        try {
            client.codec().encode(buf, packet);
            return IntStream.range(0, buf.readableBytes()).map(buf::getUnsignedByte).toArray();
        } finally {
            buf.release();
        }
    }

    private void step(String action, int index) {
        boolean accepted = false;
        if (action.equals("button")) {
            accepted = menu.clickMenuButton(player, index);
        } else if (!action.equals("open")) {
            int before = menu.getBannerSlot().getItem().getCount();
            var mode = action.equals("shift") ? ContainerInput.QUICK_MOVE : ContainerInput.PICKUP;
            menu.clicked(index, 0, mode, player);
            accepted = index == 3 && menu.getBannerSlot().getItem().getCount() < before;
        }
        var options = menu.getSelectablePatterns().stream().map(pattern -> pattern.getRegisteredName()).toList();
        int selection = menu.getSelectedBannerPatternIndex();
        rows.getLast().steps.add(new Step(action, index, accepted, options, selection,
            packet(new ClientboundContainerSetDataPacket(14, 0, selection)),
            packet(new ClientboundContainerSetContentPacket(14, menu.incrementStateId(),
                menu.getItems(), menu.getCarried()))));
    }

    private void scenario(ItemStack template, int layers) {
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        menu = new LoomMenu(14, inventory);
        player.containerMenu = menu;
        var banner = new ItemStack(Items.BANNER.white(), 2);
        if (layers != 0) {
            var cross = access.lookupOrThrow(Registries.BANNER_PATTERN).getOrThrow(BannerPatterns.CROSS);
            var patterns = new BannerPatternLayers.Builder();
            for (int i = 0; i < layers; ++i) patterns.add(cross, DyeColor.RED);
            banner.set(DataComponents.BANNER_PATTERNS, patterns.build());
        }
        menu.getSlot(31).set(banner);
        menu.getSlot(32).set(new ItemStack(Items.DYE.lightBlue(), 2));
        menu.getSlot(33).set(template.copy());
        String key = template.isEmpty() ? "" : template.typeHolder().getRegisteredName();
        var open = new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.loom"));
        rows.add(new Scenario(key, layers, packet(open), new ArrayList<>()));
        step("open", 0);
        step("button", 0);
        step("shift", 31);
        step("shift", 32);
        if (!template.isEmpty()) step("shift", 33);
        int size = menu.getSelectablePatterns().size();
        step("button", -1);
        step("button", size);
        for (int i = 0; i < (template.isEmpty() && layers == 0 ? size : 1); ++i) step("button", i);
        step("pickup", 3);
        step("pickup", 34);
        step("shift", 3);
        if (menu.getPatternSlot().hasItem()) step("shift", 2);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        CraftRegistry.setMinecraftRegistry(access);
        var server = mock(MinecraftServer.class);
        when(server.registryAccess()).thenReturn(access);
        var plugins = mock(org.bukkit.plugin.PluginManager.class);
        try (var facade = mockStatic(MinecraftServer.class);
             var bukkit = mockStatic(Bukkit.class);
             var events = mockStatic(CraftEventFactory.class)) {
            facade.when(MinecraftServer::getServer).thenReturn(server);
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            var trace = new LoomTrace(access);
            trace.scenario(ItemStack.EMPTY, 0);
            for (var item : BuiltInRegistries.ITEM) {
                var stack = new ItemStack(item);
                if (stack.is(ItemTags.LOOM_PATTERNS)) trace.scenario(stack, 5);
            }
            trace.scenario(ItemStack.EMPTY, 6);
            trace.scenario(new ItemStack(Items.CREEPER_BANNER_PATTERN), 6);
            trace.scenario(new ItemStack(Items.DIRT), 0);
            Files.writeString(Path.of(args[0]), new Gson().toJson(trace.rows));
            Bootstrap.realStdoutPrintln("TRACE loom menus " + trace.rows.size());
        }
    }
}
