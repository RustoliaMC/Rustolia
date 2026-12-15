import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.HashedStack;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.HashOps;
import net.minecraft.world.CompoundContainer;
import net.minecraft.world.Container;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.HopperMenu;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChestBlock;
import net.minecraft.world.level.block.EntityBlock;
import net.minecraft.world.level.block.HopperBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.HopperBlockEntity;
import net.minecraft.world.level.block.state.properties.ChestType;
import org.spigotmc.SpigotWorldConfig;
import static net.minecraft.world.inventory.ContainerInput.*;
import static net.minecraft.world.level.block.state.properties.ChestType.*;
import static org.mockito.Mockito.*;

/** Real Canvas hopper tick, save/load and player menu. The mock level supplies
 * a loaded source and destination, a fixed redstone tick and no event listeners.
 * Only the central hopper receives the measured tick. */
public final class HopperTrace {
    private static final BlockPos POS = new BlockPos(47, 64, 40);
    private final RegistryAccess.Frozen access;
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private final HashMap<BlockPos, BlockEntity> blocks = new HashMap<>();
    private final HashSet<BlockPos> stone = new HashSet<>();
    private final Path root;
    private final BufferedWriter transfers;
    private int menus, ticks;

    private HopperTrace(RegistryAccess.Frozen access, MinecraftServer server, Path root, BufferedWriter transfers)
            throws Exception {
        this.access = access;
        this.root = root;
        this.transfers = transfers;
        var spigot = mock(SpigotWorldConfig.class);
        spigot.hopperTransfer = 8;
        spigot.hopperCheck = 1;
        spigot.hopperAmount = 1;
        var field = Level.class.getDeclaredField("spigotConfig");
        field.setAccessible(true);
        field.set(level, spigot);
        var config = mock(WorldConfiguration.class);
        config.hopper = config.new Hopper();
        region.skipHopperEvents = true;
        var recipes = new RecipeManager(access);
        recipes.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        when(server.registryAccess()).thenReturn(access);
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        when(level.registryAccess()).thenReturn(access);
        when(level.getServer()).thenReturn(server);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.recipeAccess()).thenReturn(recipes);
        when(level.paperConfig()).thenReturn(config);
        when(level.getCurrentWorldData()).thenReturn(region);
        when(level.getRedstoneGameTime()).thenReturn(180L);
        when(level.hasChunkAt(any(BlockPos.class))).thenReturn(true);
        when(level.getBlockEntity(any(BlockPos.class))).thenAnswer(call -> blocks.get(call.getArgument(0)));
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            if (stone.contains(pos)) return Blocks.STONE.defaultBlockState();
            var entity = blocks.get(pos);
            return entity == null ? Blocks.AIR.defaultBlockState() : entity.getBlockState();
        });
        when(level.getBlockStateIfLoaded(any(BlockPos.class))).thenAnswer(call -> level.getBlockState(call.getArgument(0)));
    }

    private static JsonElement item(ItemStack item) {
        if (item.isEmpty()) return JsonNull.INSTANCE;
        var stack = new JsonArray();
        stack.add(BuiltInRegistries.ITEM.getKey(item.getItem()).toString());
        stack.add(item.getCount());
        return stack;
    }

    private static JsonArray slots(List<ItemStack> stacks) {
        var result = new JsonArray();
        for (int i = 0; i < stacks.size(); ++i) {
            if (stacks.get(i).isEmpty()) continue;
            var pair = new JsonArray();
            pair.add(i);
            pair.add(item(stacks.get(i)));
            result.add(pair);
        }
        return result;
    }

    private static <T extends PacketListener> String packet(ProtocolInfo<T> protocol, Packet<? super T> value) {
        var buf = Unpooled.buffer();
        try {
            protocol.codec().encode(buf, value);
            return ByteBufUtil.hexDump(buf);
        } finally {
            buf.release();
        }
    }

    private void menu() throws Exception {
        var decorator = RegistryFriendlyByteBuf.decorator(access);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        var server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return false; }
            public boolean canUseCommandBlocks() { return false; }
        });
        var hashes = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
        var player = mock(Player.class);
        when(player.level()).thenReturn(level);
        when(player.registryAccess()).thenReturn(access);
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        var hopper = new HopperBlockEntity(POS, Blocks.HOPPER.defaultBlockState());
        var menu = new HopperMenu(14, inventory, hopper);
        player.containerMenu = menu;
        var open = packet(client, new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.hopper")));
        menu.getSlot(0).set(new ItemStack(Items.STONE, 61));
        menu.getSlot(2).set(new ItemStack(Items.DIRT, 8));
        menu.getSlot(4).set(new ItemStack(Items.DIAMOND));
        menu.getSlot(32).set(new ItemStack(Items.STONE, 8));
        menu.getSlot(33).set(new ItemStack(Items.IRON_INGOT, 7));
        menu.getSlot(34).set(new ItemStack(Items.DIRT, 3));
        record Click(int slot, int button, ContainerInput mode) {}
        var actions = new Click[]{
            new Click(32, 0, QUICK_MOVE), new Click(0, 0, QUICK_MOVE), new Click(2, 1, PICKUP),
            new Click(3, 1, PICKUP), new Click(34, 0, PICKUP), new Click(4, 1, SWAP),
            new Click(33, 0, QUICK_MOVE), new Click(2, 0, QUICK_MOVE), new Click(34, 0, QUICK_MOVE),
            new Click(1, 0, PICKUP), new Click(5, 0, PICKUP), new Click(4, 0, QUICK_MOVE)
        };
        try (var out = Files.newBufferedWriter(root.resolve("menu.jsonl"))) {
            for (var action : actions) {
                var row = new JsonObject();
                row.addProperty("open", open);
                row.addProperty("slot", action.slot);
                row.addProperty("button", action.button);
                row.addProperty("click", action.mode.name());
                var before = menu.getItems().stream().map(ItemStack::copy).toList();
                row.add("before", slots(before));
                row.add("cursor", item(menu.getCarried()));
                int state = menu.getStateId();
                menu.clicked(action.slot, action.button, action.mode, player);
                var changes = new Int2ObjectOpenHashMap<HashedStack>();
                for (int i = 0; i < before.size(); ++i) {
                    var now = menu.getSlot(i).getItem();
                    if (!ItemStack.matches(before.get(i), now))
                        changes.put(i, HashedStack.create(now, c -> c.encodeValue(hashes).getOrThrow().asInt()));
                }
                var carried = HashedStack.create(menu.getCarried(), c -> c.encodeValue(hashes).getOrThrow().asInt());
                row.addProperty("prediction", packet(server, new ServerboundContainerClickPacket(
                    menu.containerId, state, (short)action.slot, (byte)action.button, action.mode, changes, carried)));
                row.add("after", slots(menu.getItems()));
                row.add("carried", item(menu.getCarried()));
                row.addProperty("content", packet(client, new ClientboundContainerSetContentPacket(
                    menu.containerId, menu.incrementStateId(), menu.getItems(), menu.getCarried())));
                out.write(row.toString());
                out.newLine();
                ++menus;
            }
        }
    }

    private Container neighbor(BlockPos pos, Block block, ChestType type) {
        if (type != SINGLE) {
            // Place the partner east of the touched half, across x=47/48
            // for vertical transfers. Hopper access ignores a blocked lid.
            var state = block.defaultBlockState().setValue(ChestBlock.TYPE, type)
                .setValue(ChestBlock.FACING, type == LEFT ? Direction.NORTH : Direction.SOUTH);
            var other = ChestBlock.getConnectedBlockPos(pos, state);
            for (var half : List.of(pos, other)) {
                var entity = ((EntityBlock)block).newBlockEntity(half,
                    state.setValue(ChestBlock.TYPE, half.equals(pos) ? type : type.getOpposite()));
                entity.setLevel(level);
                blocks.put(half, entity);
            }
            stone.add(other.above());
            var inventory = HopperBlockEntity.getContainerAt(level, pos);
            if (!(inventory instanceof CompoundContainer) || inventory.getContainerSize() != 54)
                throw new AssertionError("Did not resolve double chest at " + pos);
            return inventory;
        }
        var entity = ((EntityBlock)block).newBlockEntity(pos, block.defaultBlockState());
        entity.setLevel(level);
        blocks.put(pos, entity);
        return (Container)entity;
    }

    private static JsonObject state(Container inventory, boolean ticked) {
        var result = new JsonObject();
        if (inventory instanceof CompoundContainer pair) {
            result.addProperty("id", "minecraft:chest");
            var halves = new JsonArray();
            for (var part : List.of(pair.container1, pair.container2)) {
                var entity = (BlockEntity)part;
                var pos = entity.getBlockPos();
                var half = new JsonObject();
                var xyz = new JsonArray();
                xyz.add(pos.getX());
                xyz.add(pos.getY());
                xyz.add(pos.getZ());
                half.add("pos", xyz);
                half.addProperty("side", entity.getBlockState().getValue(ChestBlock.TYPE).getSerializedName());
                half.addProperty("facing", entity.getBlockState().getValue(ChestBlock.FACING).getSerializedName());
                half.add("slots", slots(part.getContents()));
                halves.add(half);
            }
            result.add("halves", halves);
        } else {
            var block = ((BlockEntity)inventory).getBlockState().getBlock();
            result.addProperty("id", BuiltInRegistries.BLOCK.getKey(block).toString());
        }
        result.add("slots", slots(inventory.getContents()));
        if (inventory instanceof HopperBlockEntity hopper) {
            result.addProperty("cooldown", hopper.cooldownTime);
            result.addProperty("ticked", ticked);
        }
        return result;
    }

    private HopperBlockEntity saveAndReload(HopperBlockEntity hopper, String file) throws Exception {
        var path = root.resolve(file);
        var tag = hopper.saveWithFullMetadata(access);
        tag.putBoolean("keepPacked", false);
        NbtIo.writeCompressed(tag, path);
        var data = NbtIo.readCompressed(path, NbtAccounter.uncompressedQuota());
        var loaded = (HopperBlockEntity)BlockEntity.loadStatic(POS, hopper.getBlockState(), data, access);
        loaded.setLevel(level);
        var resaved = loaded.saveWithFullMetadata(access);
        resaved.putBoolean("keepPacked", false);
        if (!tag.equals(resaved))
            throw new AssertionError("Hopper reload mismatch " + file);
        return loaded;
    }

    @FunctionalInterface
    private interface Setup {
        void seed(HopperBlockEntity hopper, Container source, Container target);
    }

    private void tick(String name, Block above, Block attached, Direction facing, boolean enabled,
                      int cooldown, Setup setup) throws Exception {
        tick(name, above, attached, facing, enabled, cooldown, SINGLE, SINGLE, setup);
    }

    private void tick(String name, Block above, Block attached, Direction facing, boolean enabled,
                      int cooldown, ChestType input, ChestType output, Setup setup) throws Exception {
        blocks.clear();
        stone.clear();
        var state = Blocks.HOPPER.defaultBlockState().setValue(HopperBlock.FACING, facing).setValue(HopperBlock.ENABLED, enabled);
        var hopper = new HopperBlockEntity(POS, state);
        hopper.setLevel(level);
        hopper.setCooldown(cooldown);
        var source = neighbor(POS.above(), above, input);
        var target = neighbor(POS.relative(facing), attached, output);
        setup.seed(hopper, source, target);
        // A receiver visited first this tick records the same redstone time.
        boolean ticked = name.equals("chain_visited");
        if (ticked) {
            var receiver = (HopperBlockEntity)target;
            receiver.setCooldown(2);
            HopperBlockEntity.pushItemsTick(level, receiver.getBlockPos(), receiver.getBlockState(), receiver);
        }
        var row = new JsonObject();
        row.addProperty("name", name);
        row.addProperty("enabled", enabled);
        row.addProperty("facing", facing.getSerializedName());
        row.addProperty("check", level.spigotConfig.hopperCheck);
        row.addProperty("amount", level.spigotConfig.hopperAmount);
        row.addProperty("transfer", level.spigotConfig.hopperTransfer);
        row.addProperty("cooldown_when_full", level.paperConfig().hopper.cooldownWhenFull);
        row.addProperty("before", name + "-before.dat");
        row.addProperty("after", name + "-after.dat");
        row.add("source", state(source, false));
        row.add("target", state(target, ticked));
        hopper = saveAndReload(hopper, name + "-before.dat");
        blocks.put(POS, hopper);
        HopperBlockEntity.pushItemsTick(level, POS, state, hopper);
        saveAndReload(hopper, name + "-after.dat");
        row.add("source_after", state(source, false));
        row.add("target_after", state(target, ticked));
        transfers.write(row.toString());
        transfers.newLine();
        ++ticks;
    }

    private static void fill(Container container, Item item, int count) {
        for (int i = 0; i < container.getContainerSize(); ++i) container.setItem(i, new ItemStack(item, count));
    }

    private void cases() throws Exception {
        var barrel = Blocks.BARREL;
        var east = Direction.EAST;
        Setup push = (h, s, t) -> h.setItem(2, new ItemStack(Items.STONE, 3));
        tick("idle", barrel, barrel, east, true, -1, (h, s, t) -> {});
        tick("waiting", barrel, barrel, east, true, 2, push);
        tick("disabled", barrel, barrel, east, false, 1, push);
        tick("disabled_waiting", barrel, barrel, east, false, 2, push);
        tick("merge", barrel, barrel, east, true, 1, (h, s, t) -> {
            h.setItem(4, new ItemStack(Items.STONE, 2));
            t.setItem(0, new ItemStack(Items.STONE, 63));
        });
        tick("pull", Blocks.CHEST, barrel, east, true, 0, (h, s, t) -> s.setItem(3, new ItemStack(Items.DIAMOND, 2)));
        tick("both", barrel, Blocks.CHEST, east, true, -1, (h, s, t) -> {
            h.setItem(0, new ItemStack(Items.DIRT));
            s.setItem(26, new ItemStack(Items.IRON_INGOT, 5));
        });
        tick("full_both", barrel, barrel, east, true, 0, (h, s, t) -> {
            fill(h, Items.STONE, 64);
            s.setItem(0, new ItemStack(Items.STONE, 2));
        });
        tick("full_target", barrel, barrel, east, true, 0, (h, s, t) -> {
            push.seed(h, s, t);
            fill(t, Items.DIRT, 64);
        });
        tick("incompatible", barrel, barrel, east, true, 0, (h, s, t) -> {
            push.seed(h, s, t);
            fill(t, Items.DIRT, 63);
        });
        tick("blocked_pull", barrel, barrel, east, true, 0, (h, s, t) -> {
            fill(h, Items.DIRT, 63);
            fill(t, Items.DIRT, 64);
            s.setItem(2, new ItemStack(Items.STONE));
        });
        tick("chain", barrel, Blocks.HOPPER, east, true, 0, push);
        tick("chain_visited", barrel, Blocks.HOPPER, east, true, 0, push);
        tick("chain_custom", barrel, Blocks.HOPPER, east, true, 0, (h, s, t) -> {
            push.seed(h, s, t);
            ((HopperBlockEntity)t).setCooldown(13);
        });
        tick("chain_occupied", barrel, Blocks.HOPPER, east, true, 0, (h, s, t) -> {
            push.seed(h, s, t);
            t.setItem(0, new ItemStack(Items.STONE, 7));
            ((HopperBlockEntity)t).setCooldown(2);
        });
        tick("chain_pull", Blocks.HOPPER, barrel, east, true, 0, (h, s, t) -> {
            s.setItem(1, new ItemStack(Items.DIAMOND));
            ((HopperBlockEntity)s).setCooldown(6);
        });
        tick("smelt", barrel, Blocks.FURNACE, Direction.DOWN, true, 0,
            (h, s, t) -> h.setItem(3, new ItemStack(Items.RAW_IRON, 4)));
        tick("fuel", barrel, Blocks.FURNACE, east, true, 0, (h, s, t) -> {
            h.setItem(0, new ItemStack(Items.STONE));
            h.setItem(1, new ItemStack(Items.COAL, 2));
        });
        tick("output", Blocks.FURNACE, barrel, east, true, 0, (h, s, t) -> {
            s.setItem(1, new ItemStack(Items.BUCKET));
            s.setItem(2, new ItemStack(Items.IRON_INGOT, 5));
        });
        tick("bucket", Blocks.FURNACE, barrel, east, true, 0,
            (h, s, t) -> s.setItem(1, new ItemStack(Items.BUCKET)));
        tick("bottle", barrel, Blocks.BREWING_STAND, east, true, 0,
            (h, s, t) -> h.setItem(1, new ItemStack(Items.GLASS_BOTTLE, 2)));
        tick("powder", barrel, Blocks.BREWING_STAND, east, true, 0,
            (h, s, t) -> h.setItem(0, new ItemStack(Items.BLAZE_POWDER, 3)));
        tick("returned_bottle", Blocks.BREWING_STAND, barrel, east, true, 0,
            (h, s, t) -> s.setItem(3, new ItemStack(Items.GLASS_BOTTLE)));

        tick("double_push_left", barrel, Blocks.CHEST, Direction.DOWN, true, 0, SINGLE, LEFT, push);
        tick("double_push_second", barrel, Blocks.CHEST, east, true, 0, SINGLE, LEFT, (h, s, t) -> {
            push.seed(h, s, t);
            fill(((CompoundContainer)t).container1, Items.DIRT, 64);
        });
        tick("double_merge_last", barrel, Blocks.CHEST, Direction.DOWN, true, 0, SINGLE, RIGHT, (h, s, t) -> {
            push.seed(h, s, t);
            fill(t, Items.DIRT, 64);
            t.setItem(53, new ItemStack(Items.STONE, 63));
        });
        tick("double_full", barrel, Blocks.CHEST, east, true, 0, SINGLE, RIGHT, (h, s, t) -> {
            push.seed(h, s, t);
            fill(t, Items.DIRT, 64);
        });
        tick("double_pull_left", Blocks.CHEST, barrel, east, true, 0, LEFT, SINGLE, (h, s, t) -> {
            s.setItem(26, new ItemStack(Items.DIAMOND, 2));
            s.setItem(27, new ItemStack(Items.IRON_INGOT, 3));
        });
        tick("double_pull_second", Blocks.CHEST, barrel, east, true, 0, RIGHT, SINGLE,
            (h, s, t) -> s.setItem(53, new ItemStack(Items.STONE, 3)));
        tick("double_both", Blocks.CHEST, Blocks.CHEST, Direction.DOWN, true, 0, LEFT, RIGHT, (h, s, t) -> {
            h.setItem(0, new ItemStack(Items.DIRT));
            s.setItem(26, new ItemStack(Items.IRON_INGOT, 2));
            s.setItem(27, new ItemStack(Items.DIAMOND));
            fill(t, Items.STONE, 64);
            t.setItem(27, new ItemStack(Items.DIRT, 63));
        });
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var root = Files.createDirectories(Path.of(args[0]));
        var server = mock(MinecraftServer.class);
        try (var facade = mockStatic(MinecraftServer.class);
             var scheduler = mockStatic(TickRegionScheduler.class);
             var out = Files.newBufferedWriter(root.resolve("transfer.jsonl"))) {
            facade.when(MinecraftServer::getServer).thenReturn(server);
            var trace = new HopperTrace(access, server, root, out);
            scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(trace.region);
            trace.menu();
            trace.cases();
            Bootstrap.realStdoutPrintln("TRACE hopper " + trace.menus + " clicks, " + trace.ticks + " ticks");
        }
    }
}
