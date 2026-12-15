import ca.spottedleaf.moonrise.patches.chunk_system.queue.ChunkUnloadQueue;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.NewChunkHolder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Locale;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ChunkLevel;
import net.minecraft.world.level.chunk.status.ChunkPyramid;
import net.minecraft.world.level.chunk.status.ChunkStatus;

// Query the patched steps and NewChunkHolder's private static readiness rule
// without constructing a mock Minecraft server or generating a world.
public class HolderTrace {
    private static String name(ChunkStatus status) {
        return status.getName().replace("minecraft:", "").replace("_", "");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        for (ChunkPyramid pyramid : new ChunkPyramid[]{ChunkPyramid.GENERATION_PYRAMID, ChunkPyramid.LOADING_PYRAMID}) {
            for (var step : pyramid.steps()) {
                StringBuilder line = new StringBuilder(name(step.targetStatus()));
                line.append(" ").append(ChunkLevel.byStatus(step.targetStatus()));
                for (int i = 0; i <= step.getAccumulatedRadiusOf(ChunkStatus.EMPTY); i++) {
                    line.append(" ").append(name(step.moonrise$getRequiredStatusAtRadius(i)));
                }
                Bootstrap.realStdoutPrintln("TRACE " + line);
            }
        }

        var status = NewChunkHolder.class.getDeclaredMethod("getStatusForBitset", long.class);
        status.setAccessible(true);
        var queue = new ChunkUnloadQueue(4);
        for (String command : Files.readAllLines(Path.of(args[0]))) {
            String[] fields = command.split(" ");
            if (fields[0].equals("mask")) {
                String result = status.invoke(null, Long.parseLong(fields[1])).toString();
                Bootstrap.realStdoutPrintln("TRACE " + result.toLowerCase(Locale.ROOT).replace("_", ""));
                continue;
            }
            int x = Integer.parseInt(fields[1]);
            int z = Integer.parseInt(fields[2]);
            switch (fields[0]) {
                case "queue" -> queue.addChunk(x, z);
                case "revive" -> queue.removeChunk(x, z);
                default -> throw new IllegalArgumentException(command);
            }
        }
        for (var entry : queue.retrieveForAllRegions()) {
            var section = queue.getSectionUnsynchronized(entry.sectionX(), entry.sectionZ());
            for (long key : section.chunks) {
                Bootstrap.realStdoutPrintln("TRACE " + key);
            }
        }
    }
}
