import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.chunk.storage.RegionFile;
import net.minecraft.world.level.chunk.storage.RegionFileVersion;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;

// Supply one payload independently of the NBT codec, to isolate the exact
// region layout and compression framing in both directions.
public class RegionFiles {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var info = new RegionStorageInfo("fixture", Level.OVERWORLD, "chunk");
        var dir = Path.of(args[0]);
        var input = dir.resolve("rust");
        var output = dir.resolve("java");
        for (int i = 0; i < 5; i++) {
            var pos = new ChunkPos(-32 + i, 63);
            var expected = Files.readAllBytes(dir.resolve("input-" + i));
            var version = RegionFileVersion.fromId(i == 4 ? 3 : i + 1);
            try (var region = new RegionFile(info, input.resolve("r.-1.1.mca"), input, version, false);
                 var data = region.getChunkDataInputStream(pos)) {
                if (data == null || !Arrays.equals(data.readAllBytes(), expected)) {
                    throw new IOException("wrong Rust region payload at " + pos);
                }
            }
            try (var region = new RegionFile(info, output.resolve("r.-1.1.mca"), output, version, false);
                 var data = region.getChunkDataOutputStream(pos)) {
                data.write(expected);
            }
        }
        Bootstrap.realStdoutPrintln("TRACE 5 region records");
    }
}
