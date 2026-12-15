import java.nio.file.Path;

/** Trail ruin pools, template order and archaeology processor definitions. */
public final class TrailRuinsDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager, lookup) ->
            BastionDump.export(Path.of(args[0]), manager, lookup, "trail_ruins"));
    }
}
