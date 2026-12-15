import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.chat.Component;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.DirectoryLock;
import net.minecraft.util.RandomSource;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.SingleRecipeInput;
import net.minecraft.world.level.block.AbstractFurnaceBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.BrewingStandBlock;
import net.minecraft.world.level.block.StandingSignBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.entity.SignBlockEntity;
import net.minecraft.world.level.block.entity.SignText;
import net.minecraft.world.level.block.entity.SignTextSlot;
import net.minecraft.world.level.block.entity.AbstractFurnaceBlockEntity;
import net.minecraft.world.level.block.entity.BaseContainerBlockEntity;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.BrewingStandBlockEntity;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.Strategy;
import org.bukkit.Bukkit;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Populate SaveFixture's full spawn chunk using real machine ticks and
 * reload the four machines and three signs before and after the Rust socket sessions. */
public final class MachineFixture {
    private record Cooker(int x, AbstractFurnaceBlock block, Item input, Item output) {
        int fuel() { return x == 38 ? 1600 : 800; }
        int progress() { return x == 38 ? 80 : 30; }
    }

    private final List<Cooker> cookers = List.of(
        new Cooker(38, (AbstractFurnaceBlock)Blocks.FURNACE, Items.RAW_IRON, Items.IRON_INGOT),
        new Cooker(39, (AbstractFurnaceBlock)Blocks.SMOKER, Items.BEEF, Items.COOKED_BEEF),
        new Cooker(42, (AbstractFurnaceBlock)Blocks.BLAST_FURNACE, Items.RAW_GOLD, Items.GOLD_INGOT));
    private final RegistryAccess.Frozen access;
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());

    private MachineFixture(RegistryAccess.Frozen access, MinecraftServer server) {
        this.access = access;
        var recipes = new RecipeManager(access);
        recipes.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        when(server.registryAccess()).thenReturn(access);
        when(level.getServer()).thenReturn(server);
        when(level.registryAccess()).thenReturn(access);
        when(level.getRandom()).thenReturn(RandomSource.create(777));
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.recipeAccess()).thenReturn(recipes);
    }

    private AbstractFurnaceBlockEntity start(Cooker cooker) {
        var pos = new BlockPos(cooker.x, 64, 40);
        var state = cooker.block.defaultBlockState().setValue(AbstractFurnaceBlock.LIT, true);
        var furnace = (AbstractFurnaceBlockEntity)cooker.block.newBlockEntity(pos, state);
        furnace.setLevel(level);
        furnace.setItem(0, new ItemStack(cooker.input));
        furnace.setItem(1, new ItemStack(Items.COAL));
        AbstractFurnaceBlockEntity.serverTick(level, pos, state, furnace);
        // Let the coal burn briefly without input, then start a fresh cook.
        furnace.setItem(0, ItemStack.EMPTY);
        int elapsed = cooker.fuel() / 8;
        for (int i = 0; i < elapsed; ++i) {
            if (i == elapsed - cooker.progress()) furnace.setItem(0, new ItemStack(cooker.input));
            AbstractFurnaceBlockEntity.serverTick(level, pos, state, furnace);
        }
        return furnace;
    }

    private BrewingStandBlockEntity brew() {
        var pos = new BlockPos(41, 64, 40);
        var state = Blocks.BREWING_STAND.defaultBlockState().setValue(BrewingStandBlock.HAS_BOTTLE[0], true);
        var stand = new BrewingStandBlockEntity(pos, state);
        stand.setLevel(level);
        stand.setItem(0, PotionContents.createItemStack(Items.POTION, Potions.AWKWARD));
        stand.setItem(3, new ItemStack(Items.MAGMA_CREAM));
        stand.setItem(4, new ItemStack(Items.BLAZE_POWDER));
        for (int i = 0; i <= 200; ++i) BrewingStandBlockEntity.serverTick(level, pos, state, stand);
        return stand;
    }

    private SignBlockEntity sign(int x, boolean initial) {
        var state = Blocks.OAK_SIGN.defaultBlockState().setValue(StandingSignBlock.ROTATION, x == 43 ? 0 : 8);
        var sign = new SignBlockEntity(new BlockPos(x, 64, 42), state);
        for (var side : SignTextSlot.values()) {
            boolean front = side == SignTextSlot.FRONT;
            boolean edited = !initial && (front ? x == 40 : x == 43);
            var label = Component.literal(front ? "Front" : "Back");
            List<Component> messages = List.of(label, Component.literal(edited ? "Rewritten" : "raw"),
                Component.literal("世界"), Component.empty());
            List<Component> filtered = edited ? messages
                : List.of(label, Component.literal("filtered"), messages.get(2), messages.get(3));
            sign.setText(new SignText(messages, filtered, front ? DyeColor.CYAN : DyeColor.RED, front), side);
        }
        return sign;
    }

    private CompoundTag save(BlockEntity entity) {
        var tag = entity.saveWithFullMetadata(access);
        tag.putBoolean("keepPacked", false);
        int x = entity.getBlockPos().getX();
        // One opaque sign must stay intact and never open a live editor.
        if (!(entity instanceof SignBlockEntity) || x == 37) tag.putString("fixture:private", "retained " + x);
        return tag;
    }

    private void verify(CompoundTag tag, BlockState state, boolean initial) {
        int x = tag.getInt("x").orElseThrow();
        var pos = new BlockPos(x, 64, 40);
        var entity = BlockEntity.loadStatic(pos, state, tag, access);
        if (!(entity instanceof BaseContainerBlockEntity machine) || !entity.getType().isValid(state)
            || !tag.equals(save(entity))) throw new AssertionError("Machine round trip at " + pos + " " + tag);
        if (x == 41) {
            var stand = (BrewingStandBlockEntity)machine;
            if (state != Blocks.BREWING_STAND.defaultBlockState().setValue(BrewingStandBlock.HAS_BOTTLE[0], initial)
                || stand.brewTime != (initial ? 200 : 0) || stand.totalBrewTime != 400 || stand.fuel != 19
                || tag.getInt("total_fuel").orElseThrow() != 20 || tag.getFloat("speed_multiplier").orElseThrow() != 1F)
                throw new AssertionError("Brewing state " + tag);
            for (int slot = 0; slot < 5; ++slot) {
                var expected = !initial ? ItemStack.EMPTY : switch (slot) {
                    case 0 -> PotionContents.createItemStack(Items.POTION, Potions.AWKWARD);
                    case 3 -> new ItemStack(Items.MAGMA_CREAM);
                    default -> ItemStack.EMPTY;
                };
                if (!ItemStack.matches(stand.getItem(slot), expected)) throw new AssertionError("Brewing inventory " + tag);
            }
            return;
        }
        var furnace = (AbstractFurnaceBlockEntity)machine;
        var cooker = cookers.stream().filter(c -> c.x == x).findFirst().orElseThrow();
        int remaining = furnace.litTimeRemaining;
        int start = cooker.fuel() * 7 / 8;
        int duration = x == 38 ? 200 : 100;
        if (state != cooker.block.defaultBlockState().setValue(AbstractFurnaceBlock.LIT, remaining > 0)
            || tag.getInt("lit_total_time").orElseThrow() != cooker.fuel()
            || tag.getFloat("speed_multiplier").orElseThrow() != (x == 38 ? 1F : 2F)
            || (initial ? remaining != start : remaining < 0 || remaining > start - duration + cooker.progress())
            || furnace.cookingTimer != (initial ? cooker.progress() : 0) || furnace.cookingTotalTime != duration)
            throw new AssertionError("Cook state " + tag);
        // The socket peer takes the gold and its experience, leaving the
        // other results in place together with their unclaimed recipes.
        boolean unclaimed = !initial && x != 42;
        var input = new ItemStack(cooker.input);
        var recipe = furnace.quickCheck.getRecipeFor(new SingleRecipeInput(input), level).orElseThrow().id();
        if (!ItemStack.matches(furnace.getItem(0), initial ? input : ItemStack.EMPTY)
            || !furnace.getItem(1).isEmpty()
            || !ItemStack.matches(furnace.getItem(2), unclaimed ? new ItemStack(cooker.output) : ItemStack.EMPTY)
            || furnace.recipesUsed.size() != (unclaimed ? 1 : 0)
            || furnace.recipesUsed.getInt(recipe) != (unclaimed ? 1 : 0))
            throw new AssertionError("Cook inventory or recipe ledger " + tag);
    }

    private void visit(Path root, boolean write, boolean initial) throws Exception {
        try (var region = SaveFixture.region(root)) {
            CompoundTag chunk;
            try (var input = region.getChunkDataInputStream(SaveFixture.POS)) {
                chunk = NbtIo.read(input);
            }
            var codec = PalettedContainer.codecRW(BlockState.CODEC,
                Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY), Blocks.AIR.defaultBlockState(), null);
            var section = chunk.getList("sections").orElseThrow().stream().map(CompoundTag.class::cast)
                .filter(s -> s.getByte("Y").orElseThrow() == 4).findFirst().orElseThrow();
            var blocks = codec.parse(NbtOps.INSTANCE, section.get("block_states")).getOrThrow();
            var entities = chunk.getList("block_entities").orElseThrow();
            if (write) {
                for (var cooker : cookers) {
                    var machine = start(cooker);
                    blocks.set(cooker.x & 15, 0, 8, machine.getBlockState());
                    entities.add(save(machine));
                }
                for (int x : List.of(37, 40, 43)) {
                    var sign = sign(x, true);
                    blocks.set(x & 15, 0, 10, sign.getBlockState());
                    entities.add(save(sign));
                }
                var stand = brew();
                blocks.set(9, 0, 8, stand.getBlockState());
                entities.add(save(stand));
                section.put("block_states", codec.encodeStart(NbtOps.INSTANCE, blocks).getOrThrow());
                try (var output = region.getChunkDataOutputStream(SaveFixture.POS)) {
                    NbtIo.write(chunk, output);
                }
                return;
            }
            if (!chunk.getString("custom:chunk").orElseThrow().equals("preserved")
                || !blocks.get(13, 0, 13).is(Blocks.CHEST)) throw new AssertionError("Lost fixture data");
            var positions = new java.util.HashSet<Integer>();
            for (var raw : entities) {
                var tag = (CompoundTag)raw;
                int x = tag.getInt("x").orElseThrow();
                if (!positions.add(x)) throw new AssertionError("Duplicate block entity " + x);
                if (x == 45) {
                    if (!tag.getString("test:private").orElseThrow().equals("retained")) throw new AssertionError("Chest field");
                } else if (x == 37 || x == 40 || x == 43) {
                    var expected = sign(x, initial);
                    var state = blocks.get(x & 15, 0, 10);
                    var loaded = BlockEntity.loadStatic(expected.getBlockPos(), state, tag, access);
                    if (state != expected.getBlockState() || !(loaded instanceof SignBlockEntity)
                        || !tag.equals(save(expected)) || !tag.equals(save(loaded)))
                        throw new AssertionError("Copied sign round trip at " + x + " " + tag);
                } else {
                    verify(tag, blocks.get(x & 15, 0, 8), initial);
                }
            }
            if (!positions.equals(java.util.Set.of(37, 38, 39, 40, 41, 42, 43, 45))) throw new AssertionError(positions);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var server = mock(MinecraftServer.class, withSettings().stubOnly());
        var fixture = new MachineFixture(access, server);
        var plugins = mock(PluginManager.class);
        var root = Path.of(args[0]);
        boolean create = args[1].equals("create");
        if (create) {
            Files.createDirectories(root);
            try (var entries = Files.list(root)) {
                if (entries.findAny().isPresent()) throw new IllegalArgumentException("Expected a fresh fixture directory");
            }
        } else if (!args[1].equals("verify") || !Files.isRegularFile(root.resolve("level.dat"))) {
            throw new IllegalArgumentException("Expected a copied fixture");
        }
        try (var lock = DirectoryLock.create(root);
             var bukkit = mockStatic(Bukkit.class);
             var facade = mockStatic(MinecraftServer.class)) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            facade.when(MinecraftServer::getServer).thenReturn(server);
            if (create) {
                SaveFixture.create(root);
                fixture.visit(root, true, true);
            }
            fixture.visit(root, false, create);
        }
        Bootstrap.realStdoutPrintln("TRACE machines " + args[1] + " 4 signs 3");
    }
}
