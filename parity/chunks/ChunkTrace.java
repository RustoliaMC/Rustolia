import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.HexFormat;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.Direction;
import net.minecraft.core.IdMapper;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.SimpleBitStorage;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.RotatedPillarBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.DataLayer;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.Strategy;

public class ChunkTrace {
    private static void fixture() throws Exception {
        var root = new CompoundTag();
        root.putInt("DataVersion", SharedConstants.getCurrentVersion().dataVersion().version());
        root.putInt("xPos", -2);
        root.putInt("yPos", -4);
        root.putInt("zPos", 3);
        root.putString("Status", "minecraft:full");

        var heights = new SimpleBitStorage(9, 256);
        for (int i = 0; i < 256; i++) heights.set(i, (i * 129 + 3) % 385);
        var maps = new CompoundTag();
        maps.putLongArray("WORLD_SURFACE", heights.getRaw());
        root.put("Heightmaps", maps);

        var strategy = Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY);
        var air = Blocks.AIR.defaultBlockState();
        var blocks = new PalettedContainer<>(air, strategy, null);
        blocks.set(3, 5, 7, Blocks.OAK_LOG.defaultBlockState().setValue(RotatedPillarBlock.AXIS, Direction.Axis.X));
        blocks.set(15, 0, 1, Blocks.STONE.defaultBlockState());
        var section = new CompoundTag();
        section.putByte("Y", (byte)-4);
        var codec = PalettedContainer.codecRW(BlockState.CODEC, strategy, air, null);
        section.put("block_states", codec.encodeStart(NbtOps.INSTANCE, blocks).getOrThrow());
        var light = new DataLayer();
        for (int i = 0; i < 4096; i++) light.set(i & 15, i >> 8, (i >> 4) & 15, (i * 11 + 7) & 15);
        section.putByteArray("BlockLight", light.getData());
        var sections = new ListTag();
        sections.add(section);
        root.put("sections", sections);

        var bytes = new ByteArrayOutputStream();
        NbtIo.write(root, new DataOutputStream(bytes));
        Bootstrap.realStdoutPrintln("TRACE " + HexFormat.of().formatHex(bytes.toByteArray()));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        fixture();
        // The synthetic registry exercises all storage widths independently
        // of the number of built-in blocks or biomes in this version.
        var registry = new IdMapper<String>();
        for (int i = 0; i < 8192; ++i) registry.add("test:block_" + i);
        for (boolean biomes : List.of(false, true)) {
            Strategy<String> strategy = biomes ? Strategy.createForBiomes(registry) : Strategy.createForBlockStates(registry);
            var container = new PalettedContainer<>(registry.byId(0), strategy, null);
            int side = biomes ? 4 : 16;
            int previous = 0;
            for (int count : new int[]{1, 2, 3, 5, 8, 9, 16, 17, 32, 33, 64, 65, 129, 256, 257, 513, 1025, 2049, 4096}) {
                if (count > strategy.entryCount()) break;
                for (int i = previous; i < count; i++) {
                    int index = i * 113 % strategy.entryCount();
                    container.set(index % side, index / (side * side), index / side % side, registry.byId(i));
                }
                previous = count;
                var packed = container.pack(strategy);
                StringBuilder line = new StringBuilder("TRACE ").append(packed.bitsPerEntry());
                for (String entry : packed.paletteEntries()) line.append(' ').append(registry.getId(entry));
                packed.storage().ifPresent(stream -> stream.forEach(value -> line.append(' ').append(value)));
                Bootstrap.realStdoutPrintln(line.toString());
            }
        }
    }
}
