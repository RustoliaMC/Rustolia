import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.TimeUnit;
import net.minecraft.SharedConstants;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.Util;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.saveddata.WeatherData;
import net.minecraft.world.level.storage.SavedDataStorage;
import static org.mockito.Mockito.*;

// Constructor-time initialization only. The mock supplies the overworld's
// weather capability and does not construct a running server or tick thread.
public class WeatherTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var registry = VanillaRegistries.createWorldLookup();
        var fixer = DataFixers.getDataFixer();
        var dir = Path.of(args[0]);
        var prepare = ServerLevel.class.getDeclaredMethod("prepareWeather",WeatherData.class);
        prepare.setAccessible(true);
        var cases = new WeatherData[] {
            new WeatherData(),
            new WeatherData(0,8000,14001,true,false),
            new WeatherData(0,15000,3510,true,true),
            new WeatherData(300,0,500,false,true),
            new WeatherData(42,-7,Integer.MAX_VALUE,true,true)
        };
        try (var out = new DataOutputStream(Files.newOutputStream(dir.resolve("weather.bin")))) {
            out.writeInt(cases.length);
            for (int i=0; i<cases.length; i++) {
                var path = DimensionType.getStorageFolder(Level.OVERWORLD, dir.resolve("world" + i)).resolve("data");
                try (var storage = new SavedDataStorage(path,fixer,registry)) {
                    storage.set(WeatherData.TYPE,cases[i]);
                }
                try (var storage = new SavedDataStorage(path,fixer,registry)) {
                    var saved = storage.get(WeatherData.TYPE);
                    var level = mock(ServerLevel.class);
                    when(level.canHaveWeather()).thenReturn(true);
                    doCallRealMethod().when(level).getRainLevel(anyFloat());
                    doCallRealMethod().when(level).getThunderLevel(anyFloat());
                    doCallRealMethod().when(level).isRaining();
                    doCallRealMethod().when(level).isThundering();
                    prepare.invoke(level,saved);
                    out.writeInt(saved.getClearWeatherTime());
                    out.writeInt(saved.getRainTime());
                    out.writeInt(saved.getThunderTime());
                    out.writeBoolean(saved.isRaining());
                    out.writeBoolean(saved.isThundering());
                    out.writeFloat(level.rainLevel);
                    out.writeFloat(level.thunderLevel);
                    out.writeBoolean(level.isRaining());
                    out.writeBoolean(level.isThundering());
                }
            }
        } finally {
            Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5L,TimeUnit.SECONDS);
        }
        Bootstrap.realStdoutPrintln("TRACE weather " + cases.length);
    }
}
