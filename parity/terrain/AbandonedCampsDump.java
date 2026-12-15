import java.nio.file.Path;

/** Biome-specific tent, campsite and tree pools from the vanilla registries. */
public final class AbandonedCampsDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager, lookup) ->
            BastionDump.export(Path.of(args[0]), manager, lookup, "abandoned_camp"));
    }
}
