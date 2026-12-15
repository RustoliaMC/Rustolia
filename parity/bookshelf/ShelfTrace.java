import com.google.gson.Gson;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChiseledBookShelfBlock;
import net.minecraft.world.level.block.HopperBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.ChiseledBookShelfBlockEntity;
import net.minecraft.world.level.block.entity.HopperBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.spigotmc.SpigotWorldConfig;
import static org.mockito.Mockito.*;

/** Real shelf mutations and hopper ticks. Only the level, scheduler and
 * plugin-free region configuration are substituted. */
public final class ShelfTrace {
    private static final BlockPos POS = new BlockPos(-17, 64, 31);
    private static final Gson JSON = new Gson();
    private final Path root;
    private final RegistryAccess.Frozen access;
    private final ServerLevel level = mock(ServerLevel.class);
    private final RegionizedWorldData region = mock(RegionizedWorldData.class);
    private ChiseledBookShelfBlockEntity shelf;
    private int writes;

    private ShelfTrace(Path root, RegistryAccess.Frozen access) throws Exception {
        this.root = root;
        this.access = access;
        var config = mock(WorldConfiguration.class);
        config.hopper = config.new Hopper();
        var spigot = mock(SpigotWorldConfig.class);
        spigot.hopperTransfer = 8;
        spigot.hopperCheck = 1;
        spigot.hopperAmount = 1;
        var field = Level.class.getDeclaredField("spigotConfig");
        field.setAccessible(true);
        field.set(level, spigot);
        region.skipHopperEvents = true;
        when(level.registryAccess()).thenReturn(access);
        when(level.paperConfig()).thenReturn(config);
        when(level.getCurrentWorldData()).thenReturn(region);
        when(level.hasChunkAt(any(BlockPos.class))).thenReturn(true);
        when(level.getBlockEntity(POS)).thenAnswer(call -> shelf);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call ->
            POS.equals(call.getArgument(0)) ? shelf.getBlockState() : Blocks.STONE.defaultBlockState());
        when(level.getBlockStateIfLoaded(any(BlockPos.class))).thenAnswer(call -> level.getBlockState(call.getArgument(0)));
        when(level.setBlockAndUpdate(eq(POS), any(BlockState.class))).thenAnswer(call -> {
            ++writes;
            shelf.setBlockState(call.getArgument(1));
            return true;
        });
    }

    private void hits() throws Exception {
        var block = (ChiseledBookShelfBlock) Blocks.CHISELED_BOOKSHELF;
        record Hit(String facing, int face, float[] hit, int slot) {}
        var rows = new ArrayList<String>();
        float a = 1F / 3, b = 2F / 3;
        for (var facing : Direction.Plane.HORIZONTAL) {
            for (var face : Direction.values()) {
                for (float x : new float[]{0, Math.nextDown(a), a, Math.nextUp(a), 0.5F,
                                          Math.nextDown(b), b, Math.nextUp(b), 1}) {
                    for (float y : new float[]{0, Math.nextDown(0.5F), 0.5F, Math.nextUp(0.5F), 1}) {
                        if (face != facing && (x != 0.5F || y != 0.5F)) continue;
                        float[] hit = {x, y, x};
                        hit[face.getAxis().ordinal()] = face.getAxisDirection() == Direction.AxisDirection.POSITIVE ? 1 : 0;
                        var location = Vec3.atLowerCornerOf(POS).add(hit[0], hit[1], hit[2]);
                        var result = new BlockHitResult(location, face, POS, false);
                        rows.add(JSON.toJson(new Hit(facing.getSerializedName(), face.get3DDataValue(), hit,
                            block.getHitSlot(result, facing).orElse(-1))));
                    }
                }
            }
        }
        Files.write(root.resolve("hits.jsonl"), rows);
    }

    private void reset() {
        var state = Blocks.CHISELED_BOOKSHELF.defaultBlockState().setValue(ChiseledBookShelfBlock.FACING, Direction.EAST);
        shelf = new ChiseledBookShelfBlockEntity(POS, state);
        shelf.setLevel(level);
    }

    private void save(String name, BlockEntity entity) throws Exception {
        var tag = entity.saveWithFullMetadata(access);
        tag.putBoolean("keepPacked", false);
        NbtIo.write(tag, root.resolve(name + ".nbt"));
    }

    private int signal() {
        return shelf.getBlockState().getAnalogOutputSignal(level, POS, Direction.NORTH);
    }

    private void actions() throws Exception {
        reset();
        record Action(int slot, String item, boolean accepts, boolean place, boolean updated, int state, int signal) {}
        var rows = new ArrayList<String>();
        int[] slots = {0, 5, 5, 0, 1, 2, 3, 4, 3, 5, 0, 0, 2, 3, 4, 5, 1};
        Item[] items = {null, Items.BOOK, Items.BOOK, Items.WRITABLE_BOOK, Items.ENCHANTED_BOOK,
            Items.WRITTEN_BOOK, Items.KNOWLEDGE_BOOK, Items.BOOK, Items.PAPER, Items.STONE,
            null, null, null, null, null, null, null};
        for (int i = 0; i < items.length; ++i) {
            var item = items[i];
            var stack = item == null ? ItemStack.EMPTY : item.getDefaultInstance();
            int slot = slots[i];
            boolean accepts = shelf.acceptsItemType(stack);
            boolean place = shelf.canPlaceItem(slot, stack);
            writes = 0;
            if (item == null) shelf.removeItem(slot, 1);
            else shelf.setItem(slot, stack);
            save("action" + i, shelf);
            var state = shelf.getBlockState();
            shelf = (ChiseledBookShelfBlockEntity) BlockEntity.loadStatic(POS, state,
                NbtIo.read(root.resolve("action" + i + ".nbt")), access);
            shelf.setLevel(level);
            rows.add(JSON.toJson(new Action(slot, item == null ? null : BuiltInRegistries.ITEM.getKey(item).toString(),
                accepts, place, writes > 0, Block.getId(state), signal())));
        }
        Files.write(root.resolve("actions.jsonl"), rows);
    }

    private void transfers() throws Exception {
        record Flow(String name, boolean pull, int facing, boolean updated, int state, int signal) {}
        var rows = new ArrayList<String>();
        for (var name : List.of("down", "north", "south", "west", "east", "skip", "reject", "full", "drafts",
                                "pull", "pull_merge", "pull_blocked", "pull_skip")) {
            reset();
            boolean pull = name.startsWith("pull");
            var facing = switch (name) {
                case "north" -> Direction.NORTH;
                case "south" -> Direction.SOUTH;
                case "west" -> Direction.WEST;
                case "east" -> Direction.EAST;
                default -> Direction.DOWN;
            };
            var pos = pull ? POS.below() : POS.relative(facing.getOpposite());
            var state = Blocks.HOPPER.defaultBlockState().setValue(HopperBlock.FACING, facing);
            var hopper = new HopperBlockEntity(pos, state);
            hopper.setLevel(level);
            hopper.setCooldown(0);
            if (pull) {
                shelf.setItem(2, new ItemStack(Items.BOOK));
                shelf.setItem(5, new ItemStack(Items.WRITABLE_BOOK));
                if (name.equals("pull_merge")) hopper.setItem(0, new ItemStack(Items.BOOK, 63));
                if (name.equals("pull_blocked")) {
                    for (int i = 0; i < 5; ++i) hopper.setItem(i, new ItemStack(Items.STONE, 1));
                }
                if (name.equals("pull_skip")) {
                    shelf.setItem(0, new ItemStack(Items.WRITABLE_BOOK));
                    for (int i = 0; i < 5; ++i) hopper.setItem(i, new ItemStack(Items.BOOK, 63));
                }
            } else {
                if (name.equals("east")) shelf.setItem(0, new ItemStack(Items.BOOK));
                if (name.equals("full") || name.equals("drafts")) {
                    var item = name.equals("full") ? Items.BOOK : Items.WRITABLE_BOOK;
                    for (int i = 0; i < 6; ++i) shelf.setItem(i, new ItemStack(item));
                }
                hopper.setItem(0, new ItemStack(name.equals("reject") || name.equals("skip") ? Items.DIRT : Items.BOOK, 3));
                if (name.equals("skip")) hopper.setItem(1, new ItemStack(Items.BOOK));
                if (name.equals("west")) {
                    var journal = new ItemStack(Items.WRITABLE_BOOK);
                    journal.set(net.minecraft.core.component.DataComponents.WRITABLE_BOOK_CONTENT,
                        new net.minecraft.world.item.component.WritableBookContent(List.of(
                            net.minecraft.server.network.Filterable.passThrough("Page one 雪"))));
                    hopper.setItem(0, journal);
                }
            }
            save(name + "-in", shelf);
            save(name + "-hopper-in", hopper);
            writes = 0;
            HopperBlockEntity.pushItemsTick(level, pos, state, hopper);
            save(name + "-out", shelf);
            save(name + "-hopper-out", hopper);
            rows.add(JSON.toJson(new Flow(name, pull, facing.get3DDataValue(), writes > 0,
                Block.getId(shelf.getBlockState()), signal())));
        }
        Files.write(root.resolve("flows.jsonl"), rows);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var trace = new ShelfTrace(Path.of(args[0]), RegistryDump.load().compositeAccess());
        trace.hits();
        trace.actions();
        try (var scheduler = mockStatic(TickRegionScheduler.class)) {
            scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(trace.region);
            trace.transfers();
        }
    }
}
