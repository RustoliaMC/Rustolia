import ca.spottedleaf.moonrise.common.util.TickThread;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import io.netty.buffer.Unpooled;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.concurrent.TimeUnit;
import net.minecraft.SharedConstants;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.ClientboundMapItemDataPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Util;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.MapItem;
import net.minecraft.world.item.component.MapPostProcessing;
import net.minecraft.world.item.crafting.CraftingInput;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.RecipeType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import net.minecraft.world.level.storage.LevelResource;
import net.minecraft.world.level.storage.SavedDataStorage;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import static org.mockito.Mockito.*;

/** Map creation, crafting preview and take, persistent map IDs and carried-map updates. */
public final class MapTrace {
    private final RegistryAccess.Frozen access;
    private final CraftingComponents components;
    private final RecipeManager recipes;
    private final BufferedWriter out;
    final ServerLevel level = mock(ServerLevel.class);
    final LinkedHashMap<MapId, MapItemSavedData> maps = new LinkedHashMap<>();
    SavedDataStorage store;
    private int matched, rejected;

    MapTrace(RegistryAccess.Frozen access, CraftingComponents components, BufferedWriter out) {
        this.access = access;
        this.components = components;
        this.recipes = new RecipeManager(access);
        this.out = out;
        var server = MinecraftServer.getServer();
        when(server.getDataStorage()).thenAnswer(c -> store);
        when(level.getServer()).thenReturn(server);
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        when(level.getFreeMapId()).thenCallRealMethod();
        // Bypass MapInitializeEvent and the weak cache, retaining its saved-data
        // types and ID binding. No Bukkit server or live world is involved.
        doAnswer(c -> {
            MapId id = c.getArgument(0);
            MapItemSavedData data = c.getArgument(1);
            data.id = id;
            store.set(MapItemSavedData.type(id), data);
            maps.put(id, data);
            return null;
        }).when(level).setMapData(any(), any());
        when(level.getMapData(any())).thenAnswer(c -> {
            MapId id = c.getArgument(0);
            var data = store.get(MapItemSavedData.type(id));
            if (data != null) data.id = id;
            return data;
        });
    }

    private static JsonObject op(String name) {
        var row = new JsonObject();
        row.addProperty("op", name);
        return row;
    }

    private static void write(BufferedWriter out, JsonObject row) throws IOException {
        out.write(row.toString());
        out.newLine();
    }

    private JsonArray ids() {
        var values = new JsonArray();
        for (var id : maps.keySet()) values.add(id.id());
        return values;
    }

    static JsonObject state(MapItemSavedData map) {
        var value = new JsonObject();
        value.addProperty("id", map.id.id());
        value.addProperty("x", map.centerX);
        value.addProperty("z", map.centerZ);
        value.addProperty("scale", map.scale);
        value.addProperty("tracking", map.trackingPosition);
        value.addProperty("unlimited", map.unlimitedTracking);
        value.addProperty("locked", map.locked);
        return value;
    }

    JsonElement item(ItemStack stack) {
        if (stack.isEmpty()) return JsonNull.INSTANCE;
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var value = ItemStack.CODEC.encodeStart(ops, stack).getOrThrow().getAsJsonObject();
        value.add("nbt", components.saved(stack));
        try {
            components.record(value, stack);
        } catch (IllegalStateException e) {
            // HashOps requires a persistent codec. The transient preview has
            // already been encoded by both packet codecs at this point.
            if (!stack.has(DataComponents.MAP_POST_PROCESSING) || !value.has("creative")
                    || !e.getMessage().contains("map_post_processing is not encodable")) throw e;
        }
        return value;
    }

    static ItemStack filled(int id) {
        var stack = new ItemStack(Items.FILLED_MAP);
        stack.set(DataComponents.MAP_ID, new MapId(id));
        return stack;
    }

    private ItemStack create(int x, int z) throws IOException {
        var row = op("create");
        row.addProperty("x", x);
        row.addProperty("z", z);
        var result = MapItem.create(level, x, z, (byte)0, true, false);
        row.add("result", item(result));
        row.add("map", state(MapItem.getSavedData(result, level)));
        write(out, row);
        return result;
    }

    private ItemStack craft(String expected, ItemStack... grid) throws IOException {
        var row = op("craft");
        row.add("known", ids());
        int side = grid.length == 9 ? 3 : 2;
        var positioned = CraftingInput.ofPositioned(side, side, List.of(grid));
        var input = positioned.input();
        var found = recipes.getRecipeFor(RecipeType.CRAFTING, input, level);
        var items = new JsonArray();
        for (var stack : grid) items.add(item(stack));
        row.add("grid", items);
        var taken = ItemStack.EMPTY;
        if (found.isPresent() != (expected != null)) throw new AssertionError(row);
        if (found.isPresent()) {
            var holder = found.get();
            String name = holder.id().identifier().toString();
            if (!name.equals("minecraft:" + expected)) throw new AssertionError(name);
            var recipe = holder.value();
            var result = recipe.assemble(input);
            row.addProperty("recipe", name);
            row.add("result", item(result));
            var remaining = recipe.getRemainingItems(input);
            var remainders = new JsonArray();
            for (int i = 0; i < grid.length; ++i) {
                int x = i % side - positioned.left(), y = i / side - positioned.top();
                remainders.add(x >= 0 && y >= 0 && x < input.width() && y < input.height()
                    ? item(remaining.get(x + y * input.width())) : JsonNull.INSTANCE);
            }
            row.add("remaining", remainders);
            taken = result.copy();
            taken.onCraftedBySystem(level);
            row.add("taken", item(taken));
            if (result.has(DataComponents.MAP_POST_PROCESSING)) row.add("map", state(MapItem.getSavedData(taken, level)));
            ++matched;
        } else {
            ++rejected;
        }
        write(out, row);
        return taken;
    }

    private static ItemStack[] surround(ItemStack stack) {
        var grid = new ItemStack[9];
        Arrays.setAll(grid, i -> i == 4 ? stack : new ItemStack(Items.PAPER));
        return grid;
    }

    private void cases(Path root) throws Exception {
        var dir = root.resolve("java").resolve(LevelResource.DATA.id());
        var fixer = DataFixers.getDataFixer();
        ItemStack source;
        try (var storage = new SavedDataStorage(dir, fixer, access)) {
            store = storage;
            var first = create(-65, -64);
            source = create(63, 64);
            create(64, -65);
            var replacement = create(-193, 191);
            var next = first;
            for (int i = 0; i < 4; ++i) next = craft("map_extending", surround(next));
            craft(null, surround(next));

            // Direct scaling is clamped even though the recipe refuses this map.
            var direct = op("scale");
            direct.addProperty("id", next.get(DataComponents.MAP_ID).id());
            next.set(DataComponents.MAP_POST_PROCESSING, MapPostProcessing.SCALE);
            next.onCraftedBySystem(level);
            direct.add("map", state(MapItem.getSavedData(next, level)));
            write(out, direct);

            var named = source.copy();
            named.set(DataComponents.CUSTOM_NAME, Component.literal("North ridge"));
            var grid = surround(named);
            grid[6].setCount(32);
            craft("map_extending", grid);
            grid[0] = ItemStack.EMPTY;
            craft(null, grid);
            grid[0] = new ItemStack(Items.BOOK);
            craft(null, grid);
            grid = surround(source);
            grid[4] = grid[3];
            grid[3] = source;
            craft(null, grid);
            craft(null, surround(filled(899)));
            craft(null, surround(new ItemStack(Items.FILLED_MAP)));
            craft(null, ItemStack.EMPTY, source, new ItemStack(Items.PAPER), ItemStack.EMPTY);
            craft("map_cloning", ItemStack.EMPTY, filled(-19), new ItemStack(Items.MAP), new ItemStack(Items.MAP));

            // Stand in for an existing locked map with prior pixels. Reopening
            // this special map exercises codec fields absent on a fresh map.
            var seed = MapItemSavedData.createFresh(-193, 191, (byte)1, false, true, Level.OVERWORLD).locked();
            seed.setColor(0, 0, (byte)17);
            seed.setColor(127, 127, (byte)83);
            level.setMapData(replacement.get(DataComponents.MAP_ID), seed);
            var row = op("seed");
            row.addProperty("id", seed.id.id());
            row.add("map", state(seed));
            write(out, row);
        }
        try (var storage = new SavedDataStorage(dir, fixer, access)) {
            store = storage;
            for (var entry : maps.entrySet()) {
                var loaded = level.getMapData(entry.getKey());
                var expected = entry.getValue();
                if (loaded == null || loaded == expected || loaded.dimension != Level.OVERWORLD
                        || !state(expected).equals(state(loaded)) || !Arrays.equals(expected.colors, loaded.colors))
                    throw new AssertionError(entry.getKey());
            }
            var row = op("restart");
            row.add("ids", ids());
            write(out, row);
            craft("map_extending", surround(filled(3)));
            craft("map_extending", surround(source));
            create(-64, -65);
        }
    }

    private void examples(Path root) throws IOException {
        try (var file = Files.newBufferedWriter(root.resolve("examples.jsonl"))) {
            for (var stack : List.of(new ItemStack(Items.FILLED_MAP), filled(-19), filled(128))) {
                write(file, item(stack).getAsJsonObject());
                for (var processing : MapPostProcessing.values()) {
                    var preview = stack.copy();
                    preview.set(DataComponents.MAP_POST_PROCESSING, processing);
                    write(file, item(preview).getAsJsonObject());
                }
            }
        }
    }

    private void packets(Path root) throws Exception {
        var player = mock(ServerPlayer.class);
        // Constructor-owned sets are missing on the mock. Tick the real holder
        // through inventory delivery, including Paper's two independent timers.
        for (String name : List.of("inventoryMaps", "subscribedMaps")) {
            var field = Player.class.getField(name);
            field.setAccessible(true);
            field.set(player, new HashSet<MapItemSavedData>());
        }
        var bukkit = mock(CraftPlayer.class);
        when(bukkit.getName()).thenReturn("Mira");
        when(player.getBukkitEntity()).thenReturn(bukkit);
        when(player.getPlainTextName()).thenReturn("Mira");
        when(player.getItemBySlot(any(EquipmentSlot.class))).thenReturn(ItemStack.EMPTY);
        when(player.level()).thenReturn(level);
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        try (var file = Files.newBufferedWriter(root.resolve("packets.jsonl"));
             var thread = mockStatic(TickThread.class);
             var visibility = mockStatic(Bukkit.class)) {
            for (boolean unlimited : new boolean[]{false, true}) {
                var data = MapItemSavedData.createFresh(-65, 64, (byte)(unlimited ? 2 : 0), true, unlimited, Level.OVERWORLD);
                if (unlimited) data = data.locked();
                data.id = new MapId(unlimited ? 301 : 300);
                var stack = filled(data.id.id());
                for (int tick = 0; tick <= 20; ++tick) {
                    var row = state(data);
                    row.addProperty("tick", tick);
                    // The marker moves inside the map, onto its exact edges,
                    // just outside, past the tracking limit, then returns.
                    int scale = 1 << data.scale;
                    double x = data.centerX + scale * (tick == 0 ? 0.5 : tick <= 5 ? -63 : tick <= 10 ? 64 : tick <= 15 ? 320 : -2.75);
                    double z = data.centerZ + scale * (tick <= 5 ? 63 : 0.75);
                    float yaw = tick <= 5 ? -90 : 179;
                    var pose = new JsonArray();
                    pose.add(x);
                    pose.add(z);
                    pose.add(yaw);
                    row.add("pose", pose);
                    player.mapUpdateTick = tick;
                    when(player.getX()).thenReturn(x);
                    when(player.getZ()).thenReturn(z);
                    when(player.getYRot()).thenReturn(yaw);
                    var updates = new JsonArray();
                    if (tick == 2) {
                        for (var pixel : new int[][]{{7, 4, 17}, {10, 6, 181}}) {
                            data.setColor(pixel[0], pixel[1], (byte)pixel[2]);
                            var change = new JsonArray();
                            change.add(pixel[0] + pixel[1] * 128);
                            change.add(pixel[2]);
                            updates.add(change);
                        }
                    }
                    row.add("updates", updates);
                    data.tickCarriedBy(player, stack);
                    if (!data.checkStillInInventory(player)) throw new AssertionError("Lost holder");
                    var packet = (ClientboundMapItemDataPacket)data.getUpdatePacket(data.id, player);
                    var wire = new JsonArray();
                    if (packet != null) {
                        protocol.codec().encode(buf, packet);
                        row.addProperty("packet", buf.readVarInt());
                        while (buf.isReadable()) wire.add(buf.readUnsignedByte());
                        buf.clear();
                    } else {
                        row.addProperty("packet", -1);
                    }
                    row.add("wire", wire);
                    write(file, row);
                }
            }
        } finally {
            buf.release();
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var root = Path.of(args[0]);
        Files.createDirectories(root);
        Files.createDirectory(root.resolve("java"));
        try (var components = new CraftingComponents(access);
             var out = Files.newBufferedWriter(root.resolve("trace.jsonl"))) {
            var trace = new MapTrace(access, components, out);
            trace.examples(root);
            trace.cases(root);
            trace.packets(root);
            Bootstrap.realStdoutPrintln("TRACE maps " + trace.maps.size() + " matched " + trace.matched + " rejected " + trace.rejected);
        } finally {
            Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5, TimeUnit.SECONDS);
        }
    }
}
