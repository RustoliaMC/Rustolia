import java.net.Socket;
import net.minecraft.SharedConstants;
import net.minecraft.network.protocol.game.ClientboundCommandSuggestionsPacket;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundCommandSuggestionPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.phys.Vec3;

/** A command guarded by a built-in permission must reach the plugin on a
 * non-operator login. Use the same login again to check attachment cleanup. */
public final class PermissionClient {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Integer.parseInt(args[0]), "PermitTrial", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.initialView(false);
            client.next(ClientboundCommandsPacket.class);
            client.send(client.server, new ServerboundCommandSuggestionPacket(731, "/gra"));
            var roots = client.next(ClientboundCommandSuggestionsPacket.class);
            if (roots.id() != 731 || roots.suggestions().stream().noneMatch(entry -> entry.text().equals("grants"))) {
                throw new AssertionError("Missing command for non-operator");
            }
            client.command("grants");
            for (int i = 0; i < 4; ++i) {
                var line = client.next(ClientboundSystemChatPacket.class);
                Bootstrap.realStdoutPrintln("PERMISSION " + line.content().getString());
            }
            client.command("garden echo restored");
            client.message("restored");
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED PERMISSIONS");
        }
    }
}
