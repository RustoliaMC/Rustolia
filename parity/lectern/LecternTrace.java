import com.google.gson.Gson;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.Filterable;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.ContainerSynchronizer;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.inventory.LecternMenu;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.WritableBookContent;
import net.minecraft.world.item.component.WrittenBookContent;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LecternBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.LecternBlockEntity;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Detached lecterns exercise storage and menu callbacks, without simulating
 * selector resolution, region scheduling, redstone ticks or plugin vetoes. */
public final class LecternTrace {
    private static final BlockPos POS = new BlockPos(-17, 64, 31);
    private static final Gson JSON = new Gson();
    private record State(boolean book, int page, int signal, int comparator) {}
    private record Save(int pages, State fresh, State saved, State loaded, List<State> turns) {}
    private record Click(int source, String request, boolean build, boolean accepted, State after,
                         boolean taken, List<String> sent) {}

    private static State state(ServerLevel level, LecternBlockEntity entity) {
        var block = Blocks.LECTERN.defaultBlockState().setValue(LecternBlock.HAS_BOOK, entity.hasBook());
        int output = block.getAnalogOutputSignal(level, POS, Direction.EAST);
        return new State(entity.hasBook(), entity.getPage(), entity.getRedstoneSignal(), output);
    }

    private static ItemStack book(int pages, boolean signed) {
        var lines = new ArrayList<Filterable<String>>();
        for (int i = 0; i < pages; ++i) {
            lines.add(i == 1 ? new Filterable<>("Raw", Optional.of("Edited"))
                : Filterable.passThrough("Page " + (i + 1) + " 雪 🌙"));
        }
        if (signed) {
            var stack = new ItemStack(Items.WRITTEN_BOOK);
            var text = lines.stream().map(line -> line.<Component>map(Component::literal)).toList();
            stack.set(DataComponents.WRITTEN_BOOK_CONTENT, new WrittenBookContent(
                Filterable.passThrough("Calendar"), "Ada", 1, text, true));
            return stack;
        }
        var stack = new ItemStack(Items.WRITABLE_BOOK);
        stack.set(DataComponents.WRITABLE_BOOK_CONTENT, new WritableBookContent(lines));
        return stack;
    }

    private static <T extends PacketListener> String packet(ProtocolInfo<T> protocol, Packet<? super T> packet) {
        var buf = Unpooled.buffer();
        try {
            protocol.codec().encode(buf, packet);
            return ByteBufUtil.hexDump(buf);
        } finally {
            buf.release();
        }
    }

    private static void buttons(RegistryAccess.Frozen access, ServerLevel level, LecternBlockEntity entity,
                                int index, List<String> clicks) throws Exception {
        var decorator = RegistryFriendlyByteBuf.decorator(access);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        var server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return false; }
            public boolean canUseCommandBlocks() { return false; }
        });
        var player = mock(ServerPlayer.class);
        when(player.registryAccess()).thenReturn(access);
        when(player.level()).thenReturn(level);
        var api = mock(CraftPlayer.class);
        when(player.getBukkitEntity()).thenReturn(api);
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        var hidden = Player.class.getDeclaredField("inventoryMenu");
        hidden.setAccessible(true);
        hidden.set(player, new InventoryMenu(inventory, true, player));
        var sent = new ArrayList<String>();
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doAnswer(call -> {
            sent.add(packet(client, call.getArgument(0)));
            return null;
        }).when(player.connection).send(any(Packet.class));

        // Use the pinned player's actual container synchronizer, including
        // Paper's hidden offhand sync, and intercept only its network sink.
        var ctor = Class.forName(ServerPlayer.class.getName() + "$1")
            .asSubclass(ContainerSynchronizer.class).getDeclaredConstructor(ServerPlayer.class);
        ctor.setAccessible(true);
        var original = entity.getBook().copy();
        var menu = (LecternMenu) entity.createMenu(7, inventory, player);
        player.containerMenu = menu;
        player.connection.send(new ClientboundOpenScreenPacket(7, menu.getType(), entity.getDisplayName()));
        menu.setSynchronizer(ctor.newInstance(player));
        clicks.add(JSON.toJson(new Click(index, "", true, true, state(level, entity), false, sent)));
        boolean build = false;
        for (int id : new int[]{0, 2, 1, 100, 1, 101, 999, 2, 3, 3}) {
            sent.clear();
            when(player.mayBuild()).thenReturn(build);
            var request = packet(server, new ServerboundContainerButtonClickPacket(7, id));
            boolean accepted = menu.clickMenuButton(player, id);
            if (accepted) menu.broadcastChanges();
            if (entity.hasBook() != !menu.getBook().isEmpty() || entity.getPage() != menu.getPage()) {
                throw new AssertionError("detached menu");
            }
            boolean taken = ItemStack.matches(original, inventory.getItem(0));
            clicks.add(JSON.toJson(new Click(index, request, build, accepted, state(level, entity), taken, sent)));
            if (id == 3) build = true;
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var level = mock(ServerLevel.class);
        when(level.registryAccess()).thenReturn(access);
        var saves = new ArrayList<String>();
        var clicks = new ArrayList<String>();
        var root = Path.of(args[0]);
        var plugins = mock(PluginManager.class);
        var server = mock(MinecraftServer.class);
        when(server.registryAccess()).thenReturn(access);
        try (var facade = mockStatic(MinecraftServer.class);
             var bukkit = mockStatic(Bukkit.class)) {
            facade.when(MinecraftServer::getServer).thenReturn(server);
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            for (int index = 0; index < 7; ++index) {
                int pages = new int[]{0, 0, 0, 1, 1, 4, 17}[index];
                var block = Blocks.LECTERN.defaultBlockState().setValue(LecternBlock.HAS_BOOK, index != 0);
                var original = new LecternBlockEntity(POS, block);
                when(level.getBlockEntity(POS)).thenReturn(original);
                if (index != 0) original.setBook(book(pages, index % 2 == 0));
                var fresh = state(level, original);
                if (pages > 1) original.setPage(pages / 2);
                var saved = state(level, original);
                var tag = original.saveWithFullMetadata(access);
                tag.putBoolean("keepPacked", false);
                var file = root.resolve(index + ".nbt");
                NbtIo.write(tag, file);
                var loaded = (LecternBlockEntity) BlockEntity.loadStatic(POS, block, NbtIo.read(file), access);
                when(level.getBlockEntity(POS)).thenReturn(loaded);
                var initial = state(level, loaded);
                var turns = new ArrayList<State>();
                for (int page : new int[]{-9, 0, 1, 3, 8, 15, 1000}) {
                    loaded.setPage(page);
                    turns.add(state(level, loaded));
                }
                saves.add(JSON.toJson(new Save(pages, fresh, saved, initial, turns)));
                when(level.getBlockEntity(POS)).thenReturn(original);
                if (pages > 1) buttons(access, level, original, index, clicks);
            }
        }
        Files.write(root.resolve("saves.jsonl"), saves);
        Files.write(root.resolve("buttons.jsonl"), clicks);
    }
}
