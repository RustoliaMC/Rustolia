import java.nio.file.Path;

/** Vanilla outpost pools, including both template layers of the watchtower. */
public final class OutpostDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager, lookup) ->
            BastionDump.export(Path.of(args[0]), manager, lookup, "pillager_outpost"));
    }
}
