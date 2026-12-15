import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.HashedStack;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.HashOps;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.item.crafting.*;
import net.minecraft.world.level.block.entity.BrewingStandBlockEntity;
import org.bukkit.Bukkit;
import static org.mockito.Mockito.*;

public final class BrewingTrace {
    final RegistryAccess.Frozen access;
    final ServerLevel level;
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final ProtocolInfo<ServerGamePacketListener> server;
    final DataOutputStream out;
    final Path path;

    BrewingTrace(RegistryAccess.Frozen access, ServerLevel level, DataOutputStream out, Path path) {
        this.access = access;
        this.level = level;
        this.out = out;
        this.path = path;
        this.buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        server = GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access), new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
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
    void input(ItemStack stack) throws Exception {
        if (stack.isEmpty()) { out.writeInt(-1); return; }
        out.writeInt(BuiltInRegistries.ITEM.getId(stack.getItem()));
        out.writeInt(stack.getCount());
        DataComponentPatch.DELIMITED_STREAM_CODEC.encode(buf, stack.getComponentsPatch());
        flush();
    }
    void recipes() throws Exception {
        var manager = level.recipeAccess();
        var reagents = BrewingDump.reagents(manager);
        int cases = 0, matches = 0;
        for (var bottle : BrewingDump.bottles(manager)) {
            for (var variant : BrewingDump.variants(bottle)) for (var reagent : reagents) {
                var grid = new BrewingInput(variant, reagent);
                var output = manager.getRecipeFor(RecipeType.BREWING, grid, level)
                    .map(recipe -> recipe.value().assemble(grid)).orElse(ItemStack.EMPTY);
                input(variant);
                input(reagent);
                ItemStack.OPTIONAL_STREAM_CODEC.encode(buf, output);
                flush();
                cases++;
                if (!output.isEmpty()) matches++;
            }
        }
        input(ItemStack.EMPTY);
        Bootstrap.realStdoutPrintln("TRACE brewing grid " + cases + " matches " + matches);
        var hashes = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
        for (var holder : BuiltInRegistries.POTION.listElements().toList()) {
            var stack = PotionContents.createItemStack(Items.POTION, holder);
            input(stack);
            var changes = new Int2ObjectOpenHashMap<HashedStack>();
            changes.put(36, HashedStack.EMPTY);
            var carried = HashedStack.create(stack, component -> component.encodeValue(hashes).getOrThrow().asInt());
            server.codec().encode(buf, new ServerboundContainerClickPacket(0, 0, (short)36, (byte)0, ContainerInput.PICKUP, changes, carried));
            flush();
        }
    }

    void ticks() throws Exception {
        var owner = mock(org.bukkit.inventory.InventoryHolder.class);
        var inventory = mock(org.bukkit.inventory.BrewerInventory.class);
        when(owner.getInventory()).thenReturn(inventory);
        var water = PotionContents.createItemStack(Items.POTION, Potions.WATER);
        var splash = PotionContents.createItemStack(Items.SPLASH_POTION, Potions.AWKWARD);
        var linger = PotionContents.createItemStack(Items.LINGERING_POTION, Potions.AWKWARD);
        var awkward = PotionContents.createItemStack(Items.POTION, Potions.AWKWARD);
        for (int row=0; row<6; row++) {
            var stand = new BrewingDump.Stand() {
                @Override public org.bukkit.inventory.InventoryHolder getOwner() { return owner; }
            };
            stand.setLevel(level);
            stand.setItem(0, (row == 2 ? splash : row == 3 || row == 4 ? awkward : water).copy());
            if (row == 0 || row == 3) {
                stand.setItem(1,splash.copy());
                stand.setItem(2,linger.copy());
            }
            if (row != 5) {
                stand.setItem(3, switch(row) {
                    case 0 -> new ItemStack(Items.NETHER_WART, 2);
                    case 1 -> new ItemStack(Items.GUNPOWDER);
                    case 2 -> new ItemStack(Items.DRAGON_BREATH);
                    default -> new ItemStack(Items.SUGAR, 2);
                });
            }
            stand.setItem(4,new ItemStack(Items.BLAZE_POWDER, 2));
            for (int i=0; i<5; i++) input(stand.getItem(i));
            for (int tick=0; tick<440; tick++) {
                if (row == 4 && tick == 20) stand.setItem(3, new ItemStack(Items.GHAST_TEAR));
                if (row == 5 && tick == 10) stand.setItem(3, new ItemStack(Items.NETHER_WART));
                if (row == 5 && tick == 40) stand.setItem(0, ItemStack.EMPTY);
                BrewingStandBlockEntity.serverTick(level, BrewingDump.POS, stand.getBlockState(), stand);
                for (int i=0; i<4; i++) out.writeInt(stand.data(i));
                for (int i=0; i<5; i++) input(stand.getItem(i));
            }
            var tag = stand.saveWithFullMetadata(access);
            tag.putBoolean("keepPacked", false);
            net.minecraft.nbt.NbtIo.write(tag, path.resolve(row + ".nbt"));
        }
        Bootstrap.realStdoutPrintln("TRACE brewing ticks " + (6 * 440));
    }

    void menu() throws Exception {
        var player = mock(Player.class);
        when(player.level()).thenReturn(level);
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        var menu = new BrewingStandMenu(14, inventory);
        packet(new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.brewing")));
        int[] data = {217,19,400,20};
        for (int i=0; i<4; ++i) packet(new ClientboundContainerSetDataPacket(14,i,data[i]));
        int slot = 5;
        var stacks = List.of(PotionContents.createItemStack(Items.POTION, Potions.WATER),
            PotionContents.createItemStack(Items.SPLASH_POTION, Potions.STRENGTH),
            PotionContents.createItemStack(Items.LINGERING_POTION, Potions.POISON),
            new ItemStack(Items.BLAZE_POWDER, 63),new ItemStack(Items.BLAZE_POWDER, 4),
            new ItemStack(Items.NETHER_WART, 5),new ItemStack(Items.GLASS_BOTTLE, 5),
            new ItemStack(Items.DIRT, 5));
        for (var stack : stacks) {
            input(stack);
            menu.getSlot(slot++).set(stack.copy());
        }
        for (int index : new int[]{5,6,7,8,9,9,10,11,12,0,1,2,11,4,3,10,11,0,1,2}) {
            out.writeInt(index);
            menu.clicked(index, 0, ContainerInput.QUICK_MOVE, player);
            packet(new ClientboundContainerSetContentPacket(14, menu.incrementStateId(), menu.getItems(), menu.getCarried()));
        }
    }

    static void run(RegistryAccess.Frozen access, ServerLevel level, MinecraftServer server, Path path) throws Exception {
        Files.createDirectories(path);
        var plugins = mock(org.bukkit.plugin.PluginManager.class);
        try (var bukkit = mockStatic(Bukkit.class);
             var facade = mockStatic(MinecraftServer.class);
             var out = new DataOutputStream(Files.newOutputStream(path.resolve("trace")))) {
            facade.when(MinecraftServer::getServer).thenReturn(server);
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            var trace = new BrewingTrace(access, level, out, path);
            try {
                trace.recipes();
                trace.ticks();
                trace.menu();
            } finally {
                trace.buf.release();
            }
        }
    }
}
