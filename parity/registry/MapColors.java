import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;

/** MapItem descends through NONE before applying its fluid surface correction. */
public final class MapColors {
    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var states = Block.BLOCK_STATE_REGISTRY;
        var level = EmptyBlockGetter.INSTANCE;
        var pos = BlockPos.ZERO;
        var bytes = new ByteArrayOutputStream();
        var crc = new CRC32();
        try (var out = new DataOutputStream(new CheckedOutputStream(bytes, crc))) {
            out.writeBytes("RMCO");
            out.writeInt(1);
            out.writeInt(SharedConstants.getCurrentVersion().protocolVersion());
            out.writeInt(SharedConstants.getCurrentVersion().dataVersion().version());
            out.writeInt(states.size());
            for (int i = 0; i < states.size(); i++) {
                var state = states.byId(i);
                var fluid = state.getFluidState();
                var surface = !fluid.isEmpty() && !state.isFaceSturdy(level, pos, Direction.UP)
                    ? fluid.createLegacyBlock() : state;
                out.writeShort(BuiltInRegistries.BLOCK.getId(state.getBlock()));
                out.writeByte(state.getMapColor(level, pos).id);
                out.writeByte(surface.getMapColor(level, pos).id);
            }
            out.writeInt((int) crc.getValue());
        }
        var path = Path.of(args[0]).toAbsolutePath();
        Files.createDirectories(path.getParent());
        var temp = Files.createTempFile(path.getParent(), "map_colors-", ".tmp");
        try {
            Files.write(temp, bytes.toByteArray());
            Files.move(temp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
        Bootstrap.realStdoutPrintln("TRACE map colors " + states.size() + " states");
    }
}
