import net.minecraft.server.level.ServerChunkCache;
import net.minecraft.server.level.ServerLevel;
import static org.mockito.Mockito.*;

// HeightRangePredicate resolves the sea-level anchor through the server's chunk source.
// Keep the mock dependency out of the other profile exporters.
public final class NetherFeatureDump {
    public static void main(String[] args) throws java.io.IOException {
        OreDump.levelFactory = generator -> {
            var level = mock(ServerLevel.class);
            var source = mock(ServerChunkCache.class);
            when(level.getChunkSource()).thenReturn(source);
            when(source.getGenerator()).thenReturn(generator);
            return level;
        };
        OreDump.main(args);
    }
}
