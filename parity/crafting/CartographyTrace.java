import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.TimeUnit;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.chat.Component;
import net.minecraft.server.Bootstrap;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.Util;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.CartographyTableMenu;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.ContainerLevelAccess;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.saveddata.maps.MapBanner;
import net.minecraft.world.level.saveddata.maps.MapFrame;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import net.minecraft.world.level.storage.LevelResource;
import net.minecraft.world.level.storage.SavedDataStorage;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import static org.mockito.Mockito.*;

/** Run the pinned menu's slot logic, including the instant at which a
 * transient LOCK or SCALE becomes a new saved map. No plugin listeners. */
public final class CartographyTrace {
    private final RegistryAccess.Frozen access;
    private final MapTrace maps;
    private final Player player = mock(Player.class);
    private int sounds, cases;

    private CartographyTrace(RegistryAccess.Frozen access, MapTrace maps) {
        this.access = access;
        this.maps = maps;
        var view = mock(CraftPlayer.class);
        when(player.getBukkitEntity()).thenReturn(view);
        when(player.level()).thenReturn(maps.level);
        when(player.registryAccess()).thenReturn(access);
        when(maps.level.registryAccess()).thenReturn(access);
        when(maps.level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(maps.level.getGameTime()).thenReturn(77L);
        doAnswer(call -> { ++sounds; return null; }).when(maps.level).playSound(null, BlockPos.ZERO,
            SoundEvents.UI_CARTOGRAPHY_TABLE_TAKE_RESULT, SoundSource.BLOCKS, 1.0F, 1.0F);
    }

    private MapItemSavedData markers(MapItemSavedData map) {
        var ops = access.createSerializationContext(NbtOps.INSTANCE);
        var tag = (CompoundTag)MapItemSavedData.CODEC.encodeStart(ops, map).getOrThrow();
        var banner = new MapBanner(new BlockPos(-80, 64, 81), DyeColor.BLUE, Optional.of(Component.literal("Bay")));
        var frame = new MapFrame(new BlockPos(-79, 67, 82), 90, 312);
        tag.put("banners", MapBanner.CODEC.listOf().encodeStart(ops, List.of(banner)).getOrThrow());
        tag.put("frames", MapFrame.CODEC.listOf().encodeStart(ops, List.of(frame)).getOrThrow());
        return MapItemSavedData.CODEC.parse(ops, tag).getOrThrow();
    }

    private static JsonObject state(MapItemSavedData map) {
        var value = MapTrace.state(map);
        var colors = new JsonArray();
        for (int i = 0; i < map.colors.length; ++i) {
            if (map.colors[i] == 0) continue;
            var pixel = new JsonArray();
            pixel.add(i);
            pixel.add(Byte.toUnsignedInt(map.colors[i]));
            colors.add(pixel);
        }
        value.add("colors", colors);
        return value;
    }

    private JsonArray slots(CartographyTableMenu menu, int count) {
        var result = new JsonArray();
        for (int i = 0; i < count; ++i) result.add(maps.item(menu.getSlot(i).getItem()));
        return result;
    }

    private JsonArray inventory(CartographyTableMenu menu) {
        var result = new JsonArray();
        for (int i = 3; i < menu.slots.size(); ++i) {
            var slot = menu.getSlot(i);
            if (!slot.hasItem()) continue;
            var entry = new JsonArray();
            entry.add(i);
            entry.add(maps.item(slot.getItem()));
            result.add(entry);
        }
        return result;
    }

    private void run(BufferedWriter out, String name, Item material, int scale, boolean locked,
                     int count, ContainerInput action, boolean full) throws IOException {
        boolean creative = action == ContainerInput.CLONE;
        var source = MapItemSavedData.createFresh(-65, 64, (byte)scale, true, scale != 0, Level.OVERWORLD);
        source.setColor(0, 0, (byte)17);
        source.setColor(37, 116, (byte)182);
        source.setColor(127, 127, (byte)83);
        if (locked) source = source.locked();
        if (name.equals("lock_markers")) source = markers(source);
        maps.level.setMapData(maps.level.getFreeMapId(), source);
        var stack = MapTrace.filled(source.id.id()).copyWithCount(count);
        if (name.equals("lock_markers") || name.equals("scale_named"))
            stack.set(DataComponents.CUSTOM_NAME, Component.literal("Bay chart"));
        var extra = new ItemStack(material, count);
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        when(player.hasInfiniteMaterials()).thenReturn(creative);
        var menu = new CartographyTableMenu(14, inventory, ContainerLevelAccess.create(maps.level, BlockPos.ZERO));
        player.containerMenu = menu;
        menu.getSlot(30).set(stack);
        menu.getSlot(31).set(extra);
        menu.clicked(30, 0, ContainerInput.QUICK_MOVE, player);
        menu.clicked(31, 0, ContainerInput.QUICK_MOVE, player);
        if (menu.getSlot(0).getItem().getCount() != count || menu.getSlot(1).getItem().getCount() != count)
            throw new AssertionError("Failed input transfer for " + name);
        if (full) {
            for (int i = 3; i < 39; ++i) menu.getSlot(i).set(new ItemStack(Items.STONE, 64));
            if (material == Items.MAP) menu.getSlot(38).set(MapTrace.filled(source.id.id()).copyWithCount(63));
        }
        var row = new JsonObject();
        row.addProperty("name", name);
        row.addProperty("quick", action == ContainerInput.QUICK_MOVE);
        row.addProperty("creative", creative);
        row.add("source", state(source));
        row.add("initial", inventory(menu));
        row.add("before", slots(menu, 2));
        row.add("preview", maps.item(menu.getSlot(2).getItem()));
        int allocated = maps.maps.size();
        sounds = 0;
        menu.clicked(2, creative ? 2 : 0, action, player);
        row.addProperty("sounds", sounds);
        row.add("after", slots(menu, 3));
        row.add("carried", maps.item(menu.getCarried()));
        row.add("inventory", inventory(menu));
        if (maps.maps.size() != allocated) {
            if (maps.maps.size() != allocated + 1) throw new AssertionError("Unexpected allocations for " + name);
            row.add("map", state(maps.maps.lastEntry().getValue()));
        }
        out.write(row.toString());
        out.newLine();
        ++cases;
    }

    private void cases(BufferedWriter out) throws IOException {
        var pickup = ContainerInput.PICKUP;
        var shift = ContainerInput.QUICK_MOVE;
        run(out, "scale_named", Items.PAPER, 0, false, 2, pickup, false);
        run(out, "scale_quick", Items.PAPER, 3, false, 1, shift, false);
        run(out, "scale_limit", Items.PAPER, 4, false, 1, pickup, false);
        run(out, "scale_locked", Items.PAPER, 1, true, 1, shift, false);
        run(out, "lock_markers", Items.GLASS_PANE, 1, false, 1, pickup, false);
        run(out, "lock_quick", Items.GLASS_PANE, 4, false, 1, shift, false);
        run(out, "lock_locked", Items.GLASS_PANE, 0, true, 1, pickup, false);
        run(out, "duplicate", Items.MAP, 1, false, 2, pickup, false);
        run(out, "duplicate_locked", Items.MAP, 4, true, 1, shift, false);
        run(out, "duplicate_repeat", Items.MAP, 0, false, 3, shift, false);
        run(out, "scale_clone", Items.PAPER, 0, false, 1, ContainerInput.CLONE, false);
        run(out, "lock_clone", Items.GLASS_PANE, 2, false, 1, ContainerInput.CLONE, false);
        run(out, "scale_full", Items.PAPER, 1, false, 1, shift, true);
        run(out, "lock_full", Items.GLASS_PANE, 0, false, 1, shift, true);
        run(out, "duplicate_partial", Items.MAP, 0, false, 1, shift, true);
        if (mockingDetails(player).getInvocations().stream().anyMatch(call -> call.getMethod().getName().equals("drop")))
            throw new AssertionError("Unrecorded item drop");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        CraftRegistry.setMinecraftRegistry(access);
        var root = Files.createDirectories(Path.of(args[0]));
        var dir = Files.createDirectory(root.resolve("java")).resolve(LevelResource.DATA.id());
        try (var components = new CraftingComponents(access);
             var events = mockStatic(CraftEventFactory.class);
             var out = Files.newBufferedWriter(root.resolve("trace.jsonl"));
             var store = new SavedDataStorage(dir, DataFixers.getDataFixer(), access)) {
            var maps = new MapTrace(access, components, out);
            maps.store = store;
            var trace = new CartographyTrace(access, maps);
            trace.cases(out);
            Bootstrap.realStdoutPrintln("TRACE cartography " + trace.cases + " cases, " + maps.maps.size() + " maps");
        } finally {
            Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5, TimeUnit.SECONDS);
        }
    }
}
