import io.canvasmc.canvas.GlobalConfiguration;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.chat.Component;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChestBlock;
import net.minecraft.world.level.block.entity.BarrelBlockEntity;
import net.minecraft.world.level.block.entity.BaseContainerBlockEntity;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import net.minecraft.world.level.block.state.properties.ChestType;
import net.minecraft.world.level.chunk.storage.RegionFile;
import net.minecraft.world.level.chunk.storage.RegionFileVersion;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;

// A Rust fixture supplies the disposable level, ordinary block palettes and
// positions. Canvas supplies actual container saves, then reads Rust's edits.
public class CopiedStorage {
    private static CompoundTag container(HolderLookup.Provider lookup, CompoundTag tag, boolean seed) {
        int x = tag.getInt("x").orElseThrow();
        var pos = new BlockPos(x, 64, 8);
        var state = switch (x) {
            case -8 -> Blocks.CHEST.defaultBlockState();
            case -6 -> Blocks.BARREL.defaultBlockState();
            case -1 -> Blocks.CHEST.defaultBlockState().setValue(ChestBlock.TYPE, ChestType.LEFT);
            case 0 -> Blocks.CHEST.defaultBlockState().setValue(ChestBlock.TYPE, ChestType.RIGHT);
            default -> throw new AssertionError(pos);
        };
        var label = "Crate " + x + " 雪";
        if (seed) {
            BaseContainerBlockEntity entity = x == -6
                ? new BarrelBlockEntity(pos, state) : new ChestBlockEntity(pos, state);
            entity.name = Component.literal(label);
            entity.setItem(0, new ItemStack(Items.STONE, 42));
            var tool = new ItemStack(Items.DIAMOND_PICKAXE);
            tool.setDamageValue(131);
            entity.setItem(entity.getContainerSize() - 1, tool);
            var result = entity.saveWithFullMetadata(lookup);
            result.putBoolean("keepPacked", false);
            result.putString("fixture:private", "preserve " + x);
            return result;
        }
        var entity = (BaseContainerBlockEntity)BlockEntity.loadStatic(pos, state, tag, lookup);
        int expected = switch (x) { case -8 -> 7; case -6 -> 9; case 0 -> 11; default -> 13; };
        int last = x == -6 ? 53 : 26;
        if (entity == null || !entity.getName().getString().equals(label)
            || !entity.getItem(0).is(Items.STONE) || entity.getItem(0).getCount() != expected
            || !entity.getItem(last).is(Items.DIAMOND_PICKAXE) || entity.getItem(last).getDamageValue() != 131
            || !tag.getString("fixture:private").orElseThrow().equals("preserve " + x)) {
            throw new AssertionError("unexpected copied inventory at " + pos + " " + tag);
        }
        return tag;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        GlobalConfiguration.getInstance().purpurContainers.barrelRows = 6;
        var dir = Path.of(args[0]);
        boolean seed = args[1].equals("seed");
        var info = new RegionStorageInfo("copied-storage", Level.OVERWORLD, "chunk");
        int checked = 0;
        for (int x = -1; x <= 0; ++x) {
            var pos = new ChunkPos(x,0);
            try (var region = new RegionFile(info, dir.resolve("r." + x + ".0.mca"), dir, RegionFileVersion.fromId(2), false)) {
                CompoundTag chunk;
                try (var input = region.getChunkDataInputStream(pos)) {
                    chunk = NbtIo.read(input);
                }
                var entities = new ListTag();
                for (var entry : chunk.getList("block_entities").orElseThrow()) {
                    entities.add(container(lookup, (CompoundTag)entry, seed));
                    ++checked;
                }
                if (seed) {
                    chunk.put("block_entities", entities);
                    try (var output = region.getChunkDataOutputStream(pos)) {
                        NbtIo.write(chunk, output);
                    }
                }
            }
        }
        if (checked != 4) throw new AssertionError("missing copied inventories");
        Bootstrap.realStdoutPrintln("TRACE copied " + args[1] + " " + checked);
    }
}
