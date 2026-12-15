import java.net.Socket;
import net.minecraft.SharedConstants;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerLoadedPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.GameType;
import net.minecraft.world.phys.Vec3;

/** The Rust harness resumes the delayed connection only after observing
 * the timeout in the plugin. No wall-clock guess is needed in this client. */
public final class LoadedClient {
    private static void resume() throws Exception {
        if (System.in.read() != 1) throw new AssertionError("Missing plugin checkpoint");
    }

    private static void distantFall(LocalClient client, boolean acknowledge) throws Exception {
        var landing = new Vec3(1576.5, 64, 40.5);
        client.travelWithPostTeleport("tp 1576.5 64 40.5", landing, 2, 98);
        client.command("garden freefall");
        client.message("Next fall unmodified");
        client.fatalFall(landing, acknowledge);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int port = Integer.parseInt(args[0]);
        var spawn = new Vec3(40.5, 64, 40.5);
        LocalClient first;
        try (var socket = new Socket()) {
            first = new LocalClient(socket, port, "FreshLoad", null);
            first.accept(first.join(spawn));
            first.initialView(false);
            first.next(ClientboundCommandsPacket.class);
            first.send(first.server, new ServerboundPlayerLoadedPacket());
            first.checkQuiet(11);
            first.switchMode(GameType.SURVIVAL, "Survival", true);
            distantFall(first, true);
            first.send(first.server, new ServerboundPlayerLoadedPacket());
            first.checkQuiet(14);
            distantFall(first, false);
            Bootstrap.realStdoutPrintln("CLIENT WAITING FOR RESPAWN TIMEOUT");
            resume();
            first.send(first.server, new ServerboundPlayerLoadedPacket());
            first.send(first.server, new ServerboundPlayerLoadedPacket());
            first.checkQuiet(17);
        }
        Bootstrap.realStdoutPrintln("CLIENT SENT DUPLICATE LOAD");
        resume();
        try (var socket = new Socket()) {
            var slow = new LocalClient(socket, port, "SlowLoad", first);
            slow.acceptOnly(slow.join(spawn));
            slow.initialView(false);
            slow.next(ClientboundCommandsPacket.class);
            Bootstrap.realStdoutPrintln("CLIENT WAITING FOR TIMEOUT");
            resume();
            slow.send(slow.server, new ServerboundPlayerLoadedPacket());
            slow.send(slow.server, new ServerboundPlayerLoadedPacket());
            slow.checkQuiet(22);
        }
        Bootstrap.realStdoutPrintln("CLIENT SENT LATE LOAD");
    }
}
