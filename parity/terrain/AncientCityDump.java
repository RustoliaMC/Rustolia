import java.nio.file.Path;

/** Vanilla ancient city pools, camp layers, degradation rules and block entities. */
public final class AncientCityDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager, lookup) ->
            BastionDump.export(Path.of(args[0]), manager, lookup, "ancient_city"));
    }
}
