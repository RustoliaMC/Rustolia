import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.BitSet;
import net.minecraft.SharedConstants;
import net.minecraft.core.IdMapper;
import net.minecraft.core.RegistryAccess;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundLevelChunkWithLightPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.SimpleBitStorage;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.levelgen.Heightmap;

public class ChunkWireTrace {
    private static void check(boolean value, String message) {
        if (!value) throw new AssertionError(message);
    }

    private static IdMapper<String> registry(int bits) {
        var registry = new IdMapper<String>();
        for (int i = 0; i < (1 << bits); i++) registry.add("test:" + i);
        return registry;
    }

    private static int expectedBlock(int layer, int index) {
        return switch (layer) {
            case 0 -> 1;
            case 1 -> index < 3 * 256 ? 2 : 0;
            case 2 -> index <= 256 ? 1000 + index : 0;
            case 3 -> index == 3 * 256 + 114 ? 3 : index == 4 * 256 + 115 ? 4 : 0;
            default -> 0;
        };
    }

    private static void verify(Path file, boolean fullSky) throws Exception {
        byte[] bytes = Files.readAllBytes(file);
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes), RegistryAccess.EMPTY);
        var codec = ClientboundLevelChunkWithLightPacket.STREAM_CODEC;
        var packet = codec.decode(input);
        check(!input.isReadable(), "unconsumed packet bytes");
        check(packet.x() == -4 && packet.z() == -9, "wrong signed chunk coordinates");
        packet.chunkData().forEachBlockEntityTag(-4, -9, (pos, type, tag) -> {
            throw new AssertionError("unexpected block entity");
        });
        var output = new RegistryFriendlyByteBuf(Unpooled.buffer(), RegistryAccess.EMPTY);
        codec.encode(output, packet);
        check(Arrays.equals(bytes, ByteBufUtil.getBytes(output)), "packet codec roundtrip");

        var maps = packet.chunkData().getHeightmaps();
        check(maps.size() == 3, "client heightmap count");
        for (var type : Heightmap.Types.values()) {
            check(maps.containsKey(type) == type.sendToClient(), "wrong heightmap type");
            if (!type.sendToClient()) continue;
            var heights = new SimpleBitStorage(fullSky ? 9 : 5, 256, maps.get(type));
            for (int i = 0; i < 256; ++i) {
                int expected = 0;
                if (fullSky) {
                    expected = i == 0 ? 34 : 33;
                    if (i == 114) expected = 52;
                    if (i == 115 && type != Heightmap.Types.MOTION_BLOCKING_NO_LEAVES) expected = 53;
                } else if (i == 0 && type == Heightmap.Types.WORLD_SURFACE) {
                    expected = 16;
                }
                check(heights.get(i) == expected, "height " + type + " at " + i);
            }
        }

        // ClientboundLevelChunkPacketData stores its section array as opaque
        // bytes. Decode and re-encode the actual inner PalettedContainers too.
        var sectionInput = packet.chunkData().getReadBuffer();
        var sectionOutput = new FriendlyByteBuf(Unpooled.buffer());
        byte[] originalSections = ByteBufUtil.getBytes(sectionInput);
        var blocks = registry(15);
        var biomes = registry(7);
        var blockStrategy = Strategy.createForBlockStates(blocks);
        var biomeStrategy = Strategy.createForBiomes(biomes);
        for (int layer = 0; layer < (fullSky ? 24 : 1); ++layer) {
            int nonempty = sectionInput.readShort();
            int fluids = sectionInput.readShort();
            var states = new PalettedContainer<>(blocks.byId(0), blockStrategy, null);
            var noise = new PalettedContainer<>(biomes.byId(0), biomeStrategy, null);
            states.read(sectionInput);
            noise.read(sectionInput);
            int count = 0;
            for (int i = 0; i < 4096; ++i) {
                int expected = fullSky ? expectedBlock(layer, i) : 0;
                if (expected != 0) ++count;
                check(states.get(i) == blocks.byId(expected), "block " + layer + " at " + i);
            }
            check(nonempty == count && fluids == (layer == 3 ? 1 : 0), "wrong section counts at " + layer);
            for (int i = 0; i < 64; ++i) {
                int expected = layer == 2 && i < 9 ? 20 + i : layer == 1 && i == 0 ? 9 : 7;
                check(noise.get(i) == biomes.byId(expected), "biome " + layer + " at " + i);
            }
            sectionOutput.writeShort(count);
            sectionOutput.writeShort(fluids);
            states.write(sectionOutput, null, layer);
            noise.write(sectionOutput, null, layer);
        }
        check(!sectionInput.isReadable(), "unconsumed section bytes");
        check(Arrays.equals(originalSections, ByteBufUtil.getBytes(sectionOutput)), "section codec roundtrip");

        var lighting = packet.lightData();
        BitSet sky = new BitSet(), block = new BitSet(), emptyBlock = new BitSet();
        if (fullSky) {
            sky.set(0, 26);
            emptyBlock.set(0, 26);
        } else {
            sky.set(2);
            block.set(0);
        }
        check(lighting.skyYMask().equals(sky) && lighting.blockYMask().equals(block), "wrong data masks");
        check(lighting.emptySkyYMask().isEmpty() && lighting.emptyBlockYMask().equals(emptyBlock), "wrong empty masks");
        check(lighting.skyUpdates().size() == sky.cardinality() && lighting.blockUpdates().size() == block.cardinality(), "wrong layer count");
        byte[] expected = new byte[2048];
        Arrays.fill(expected, (byte)(fullSky ? 0xff : 0x7c));
        for (byte[] layer : lighting.skyUpdates()) check(Arrays.equals(expected, layer), "sky values");
        Arrays.fill(expected, (byte)0xb4);
        for (byte[] layer : lighting.blockUpdates()) check(Arrays.equals(expected, layer), "block values");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path path = Path.of(args[0]);
        verify(path.resolve("full.bin"), true);
        verify(path.resolve("stored.bin"), false);
        Bootstrap.realStdoutPrintln("TRACE passed");
    }
}
