import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.event.inventory.PaperInventoryMoveItemEvent;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.Container;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.HopperBlock;
import net.minecraft.world.level.block.entity.BarrelBlockEntity;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.HopperBlockEntity;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.plugin.PluginManager;
import org.spigotmc.SpigotWorldConfig;
import static org.mockito.Mockito.*;

/** Real HopperBlockEntity tick and PaperInventoryMoveItemEvent. Only the
 * level lookups, block owners and plugin-manager dispatch are replaced. */
public final class HopperMoves {
    static final BlockPos POS = new BlockPos(47, 64, 40);
    final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    final RegionizedWorldData region = mock(RegionizedWorldData.class);
    final HashMap<BlockPos, BlockEntity> blocks = new HashMap<>();
    final List<String> rows = new ArrayList<>();
    JsonArray calls;
    String onPush, onPull;
    boolean changed;

    HopperMoves() throws Exception {
        var spigot = mock(SpigotWorldConfig.class);
        spigot.hopperTransfer = 8;
        spigot.hopperCheck = 1;
        spigot.hopperAmount = 1;
        var field = Level.class.getDeclaredField("spigotConfig");
        field.setAccessible(true);
        field.set(level, spigot);
        var config = mock(WorldConfiguration.class);
        config.hopper = config.new Hopper();
        when(level.paperConfig()).thenReturn(config);
        when(level.getCurrentWorldData()).thenReturn(region);
        when(level.getRedstoneGameTime()).thenReturn(180L);
        when(level.hasChunkAt(any(BlockPos.class))).thenReturn(true);
        when(level.getBlockEntity(any(BlockPos.class))).thenAnswer(call -> blocks.get(call.getArgument(0)));
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> {
            var entity = blocks.get(call.getArgument(0));
            return entity == null ? Blocks.AIR.defaultBlockState() : entity.getBlockState();
        });
        // A vetoed pull still calls setChanged after its count is restored.
        doAnswer(call -> {
            changed = true;
            return null;
        }).when(level).blockEntityChanged(POS);
    }

    private <T extends BlockEntity & Container> T own(T block) {
        T self = spy(block);
        self.setLevel(level);
        blocks.put(self.getBlockPos(), self);
        InventoryHolder holder = block instanceof HopperBlockEntity ?
            mock(org.bukkit.block.Hopper.class) : mock(org.bukkit.block.Barrel.class);
        when(holder.getInventory()).thenReturn(new CraftInventory(self));
        doReturn(holder).when(self).getOwner(false);
        doReturn(holder).when(self).getOwner();
        return self;
    }

    private static JsonArray slots(Container container) {
        var slots = new JsonArray();
        for (int i = 0; i < container.getContainerSize(); ++i) {
            var item = container.getItem(i);
            if (!item.isEmpty()) {
                var tuple = new JsonArray();
                tuple.add(i);
                tuple.add(BuiltInRegistries.ITEM.getKey(item.getItem()).toString());
                tuple.add(item.getCount());
                slots.add(tuple);
            }
        }
        return slots;
    }

    @SuppressWarnings("deprecation")
    void listen(PaperInventoryMoveItemEvent event) throws Exception {
        var from = (CraftInventory)event.getSource();
        var to = (CraftInventory)event.getDestination();
        boolean push = event.getInitiator() == from;
        if (!push && event.getInitiator() != to) throw new AssertionError("initiator");
        if ((push ? from : to).getInventory() != blocks.get(POS)) throw new AssertionError("wrong initiator");
        if (to.getInventory() instanceof HopperBlockEntity &&
                !(to.getHolder() instanceof org.bukkit.block.Hopper)) throw new AssertionError("wrong holder");
        // Observe the mirror without accidentally setting calledGetItem.
        var field = InventoryMoveItemEvent.class.getDeclaredField("itemStack");
        field.setAccessible(true);
        var candidate = (CraftItemStack)field.get(event);
        int slot = 0;
        while (slot < from.getSize() && from.getInventory().getItem(slot) != candidate.handle) slot++;
        if (slot == from.getSize() || from.getItem(slot).getAmount() != 1 || candidate.getAmount() != 1)
            throw new AssertionError("event did not expose one shared item");
        var call = new JsonObject();
        call.addProperty("push", push);
        call.addProperty("slot", slot);
        call.addProperty("source_type", from.getType().name());
        call.addProperty("destination_type", to.getType().name());
        call.add("source", slots(from.getInventory()));
        call.add("destination", slots(to.getInventory()));
        var action = push ? onPush : onPull;
        call.addProperty("action", action);
        switch (action) {
            case "skip" -> {}
            case "allow" -> event.getItem();
            case "cancel" -> event.setCancelled(true);
            case "replace" -> event.setItem(CraftItemStack.asBukkitMirror(new ItemStack(Items.EMERALD)));
            case "mirror", "mirror_cancel", "dual", "dual_cancel" -> {
                event.getItem().setType(org.bukkit.Material.DIAMOND);
                if (action.startsWith("dual"))
                    event.setItem(CraftItemStack.asBukkitMirror(new ItemStack(Items.EMERALD)));
                event.setCancelled(action.endsWith("_cancel"));
            }
            default -> throw new AssertionError(action);
        }
        call.addProperty("get", event.calledGetItem);
        call.addProperty("set", event.calledSetItem);
        calls.add(call);
    }

    interface Seed { void setup(HopperBlockEntity hopper, Container source, Container destination); }

    private void tick(String name, String push, String pull, Seed seed) {
        blocks.clear();
        var state = Blocks.HOPPER.defaultBlockState().setValue(HopperBlock.FACING, Direction.EAST);
        var hopper = own(new HopperBlockEntity(POS, state));
        var source = own(new BarrelBlockEntity(POS.above(), Blocks.BARREL.defaultBlockState()));
        Container target = name.equals("chain") ? own(new HopperBlockEntity(POS.east(), state)) :
            own(new BarrelBlockEntity(POS.east(), Blocks.BARREL.defaultBlockState()));
        seed.setup(hopper, source, target);
        calls = new JsonArray();
        onPush = push;
        onPull = pull;
        changed = false;
        var row = new JsonObject();
        row.addProperty("name", name);
        row.add("hopper", slots(hopper));
        row.add("source", slots(source));
        row.add("target", slots(target));
        HopperBlockEntity.pushItemsTick(level, POS, state, hopper);
        row.add("events", calls);
        row.add("hopper_after", slots(hopper));
        row.add("source_after", slots(source));
        row.add("target_after", slots(target));
        row.addProperty("cooldown", hopper.cooldownTime);
        row.addProperty("changed", changed);
        if (target instanceof HopperBlockEntity receiver) row.addProperty("receiver", receiver.cooldownTime);
        rows.add(row.toString());
    }

    private static void fill(Container inventory, Item item, int count) {
        for (int i = 0; i < inventory.getContainerSize(); i++) inventory.setItem(i, new ItemStack(item, count));
    }

    private void cases() {
        Seed push = (h, s, t) -> h.setItem(3, new ItemStack(Items.STONE, 4));
        Seed pull = (h, s, t) -> s.setItem(8, new ItemStack(Items.COAL, 5));
        Seed both = (h, s, t) -> {
            push.setup(h, s, t);
            pull.setup(h, s, t);
        };
        Seed skip = (h, s, t) -> {
            h.setItem(0, new ItemStack(Items.STONE, 2));
            h.setItem(1, new ItemStack(Items.DIAMOND, 2));
            s.setItem(0, new ItemStack(Items.COAL, 3));
            s.setItem(1, new ItemStack(Items.GOLD_INGOT, 2));
            fill(t, Items.DIAMOND, 63);
        };
        Seed skipPull = (h, s, t) -> {
            fill(h, Items.DIAMOND, 63);
            fill(t, Items.STONE, 64);
            s.setItem(0, new ItemStack(Items.COAL, 3));
            s.setItem(1, new ItemStack(Items.DIAMOND, 2));
        };
        tick("push", "allow", "allow", push);
        tick("pull", "allow", "allow", pull);
        tick("chain", "allow", "allow", push);
        tick("cancel_push", "cancel", "allow", push);
        tick("cancel_pull", "allow", "cancel", pull);
        tick("replace_push", "replace", "allow", push);
        tick("replace_pull", "allow", "replace", pull);
        tick("skip_cancel", "skip", "cancel", skip);
        tick("retry_cancel", "allow", "cancel", skip);
        tick("cancel_replace", "cancel", "replace", both);
        tick("replace_cancel", "replace", "cancel", both);
        tick("skip_pull", "allow", "skip", skipPull);
        tick("retry_pull", "allow", "allow", skipPull);
        tick("mirror_push", "mirror", "allow", push);
        tick("mirror_pull", "allow", "mirror", pull);
        tick("mirror_cancel", "mirror_cancel", "allow", push);
        tick("dual_push", "dual", "allow", push);
        tick("dual_pull", "allow", "dual", pull);
        tick("dual_cancel_push", "dual_cancel", "allow", push);
        tick("dual_cancel_pull", "allow", "dual_cancel", pull);
        tick("mirror_refused_push", "mirror", "allow", (h, s, t) -> {
            push.setup(h, s, t);
            fill(t, Items.COAL, 63);
        });
        tick("mirror_refused_pull", "allow", "mirror", (h, s, t) -> {
            pull.setup(h, s, t);
            fill(t, Items.COAL, 64);
            fill(h, Items.STONE, 63);
        });
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var probe = new HopperMoves();
        var plugins = mock(PluginManager.class);
        doAnswer(call -> { probe.listen(call.getArgument(0)); return null; })
            .when(plugins).callEvent(any(PaperInventoryMoveItemEvent.class));
        try (var scheduler = mockStatic(TickRegionScheduler.class);
             var bukkit = mockStatic(Bukkit.class)) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(probe.region);
            probe.cases();
            Files.write(Files.createDirectories(Path.of(args[0])).resolve("moves.jsonl"), probe.rows);
        }
    }
}
