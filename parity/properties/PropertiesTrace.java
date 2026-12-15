import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HexFormat;
import java.util.StringJoiner;
import java.util.TreeMap;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.dedicated.DedicatedServerProperties;
import net.minecraft.server.dedicated.Settings;
import net.minecraft.server.jsonrpc.security.SecurityConfig;

/** Load the actual patched Settings implementation, without starting a server. */
public class PropertiesTrace {
    private static String hex(String s) {
        return HexFormat.of().formatHex(s.getBytes(StandardCharsets.UTF_8));
    }

    private static String read(Path path) {
        var input = Settings.loadFromFile(path);
        boolean generated = !input.containsKey("management-server-secret");
        var p = new DedicatedServerProperties(input, null);
        if (generated) {
            if (!SecurityConfig.isValid(p.managementServerSecret)) throw new AssertionError();
            // The randomized value must never enter logs or fixture files.
            p.properties.setProperty("management-server-secret", "<generated>");
        }
        var data = new TreeMap<String,String>();
        p.properties.forEach((key, value) -> data.put((String) key, (String) value));
        data.put("@rcon", p.rconIp);
        data.put("@announce", String.valueOf(p.announcePlayerAchievements));
        data.put("@sync", Boolean.toString(p.syncChunkWrites));
        data.put("@enabled", String.join("|", p.initialDataPackConfiguration.getEnabled()));
        data.put("@disabled", String.join("|", p.initialDataPackConfiguration.getDisabled()));
        data.put("@sha1", p.serverResourcePackInfo.map(pack -> pack.hash()).orElse(""));
        if (!data.get("level-seed").trim().isEmpty()) {
            data.put("@seed", Long.toString(p.worldOptions.seed()));
        }
        var output = new StringJoiner(",");
        data.forEach((key, value) -> output.add(hex(key) + "=" + hex(value)));
        return output.toString();
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var files = Files.list(Path.of(args[0]))) {
            for (var path : files.sorted().toList()) {
                String result;
                try {
                    result = read(path);
                } catch (RuntimeException ex) {
                    result = "invalid";
                }
                Bootstrap.realStdoutPrintln("TRACE " + path.getFileName() + " " + result);
            }
        }
    }
}
