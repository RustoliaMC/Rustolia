import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import io.canvasmc.canvas.GlobalConfiguration;
import io.canvasmc.canvas.WorldConfig;
import io.canvasmc.canvas.configuration.ConfigurationProvider;
import io.canvasmc.canvas.configuration.Part;
import io.canvasmc.canvas.configuration.Validator;
import io.canvasmc.canvas.util.TimeSpan;
import java.lang.reflect.InvocationTargetException;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.Level;
import org.yaml.snakeyaml.nodes.MappingNode;
import org.yaml.snakeyaml.nodes.Node;
import org.yaml.snakeyaml.nodes.ScalarNode;
import org.yaml.snakeyaml.nodes.SequenceNode;
import org.yaml.snakeyaml.nodes.Tag;

import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.when;

/**
 * Run Canvas's config provider on disposable copies. Run its field validators
 * and time parser without invoking the global log cleaner on fixture values.
 * The only ServerLevel call in WorldConfig.onLoad is dimension() for logging.
 */
public class ConfigTrace {
    private static JsonElement snapshot(Part part) throws ReflectiveOperationException {
        var method = ConfigurationProvider.class.getDeclaredMethod("represent", Part.class);
        method.setAccessible(true);
        return json((Node) method.invoke(null, part));
    }

    private static JsonElement json(Node node) {
        if (node instanceof MappingNode map) {
            var result = new JsonObject();
            for (var tuple : map.getValue()) {
                result.add(((ScalarNode) tuple.getKeyNode()).getValue(), json(tuple.getValueNode()));
            }
            return result;
        }
        if (node instanceof SequenceNode sequence) {
            var result = new JsonArray();
            for (var item : sequence.getValue()) result.add(json(item));
            return result;
        }
        var value = ((ScalarNode) node).getValue();
        if (node.getTag().equals(Tag.INT)) return new JsonPrimitive(Long.parseLong(value));
        if (node.getTag().equals(Tag.FLOAT)) return new JsonPrimitive(Double.parseDouble(value));
        if (node.getTag().equals(Tag.BOOL)) return new JsonPrimitive(Boolean.parseBoolean(value));
        return new JsonPrimitive(value);
    }

    private static Object field(Part part, String name) throws ReflectiveOperationException {
        var field = part.getClass().getDeclaredField(name);
        field.setAccessible(true);
        return field.get(part);
    }

    private static JsonArray read(Path directory, ServerLevel level) throws ReflectiveOperationException {
        var result = new JsonArray();
        Path base = directory.resolve("canvas-worlds.yml");
        var config = new GlobalConfiguration[1];
        var worlds = new WorldConfig[1];
        var effective = new WorldConfig[1];
        var onLoad = WorldConfig.class.getDeclaredMethod("onLoad", ServerLevel.class);
        onLoad.setAccessible(true);
        // Return snapshots only through the last successful load. In
        // particular, distinguish rejected base settings from a bad patch.
        try {
            ConfigurationProvider.buildSolidConfiguration(
                directory.resolve("canvas-server.yml"), GlobalConfiguration::new, 90, c -> config[0] = c);
            Validator.validateObject(config[0]);
            TimeSpan.parse((String) field(config[0].autosave, "autosaveFrequency")).verifyIsntLargeUnit();
            if ((boolean) field(config[0].logs, "enableLogCleaner")) {
                TimeSpan.parse((String) field(config[0].logs, "cleanerTimeSpan")).acceptLargeUnits();
            }
            ConfigurationProvider.buildSolidConfiguration(base, WorldConfig::new, 90, c -> worlds[0] = c);
            Validator.validateObject(worlds[0]);
        } catch (RuntimeException invalid) {
            return result;
        }
        result.add(snapshot(config[0]));
        result.add(snapshot(worlds[0]));
        try {
            ConfigurationProvider.buildPatchableConfiguration(
                directory.resolve("canvas-patch.yml"), base, WorldConfig::new, c -> effective[0] = c);
            onLoad.invoke(effective[0], level);
        } catch (InvocationTargetException | RuntimeException invalid) {
            return result;
        }
        result.add(snapshot(effective[0]));
        return result;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var level = mock(ServerLevel.class);
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        try (var directories = Files.list(Path.of(args[0]))) {
            for (Path directory : directories.sorted().toList()) {
                var snapshot = read(directory.resolve("config"), level);
                Files.writeString(directory.resolve("result.json"), snapshot.toString());
            }
        }
    }
}
