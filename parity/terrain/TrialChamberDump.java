import java.nio.file.Path;

/** Immutable trial chamber pools and pieces, including block entity configs.
 * Rust selects the aliases, height, rotation and layout for each start. */
public final class TrialChamberDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup) ->
            BastionDump.export(Path.of(args[0]),manager,lookup,"trial_chambers"));
    }
}
