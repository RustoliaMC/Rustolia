import java.net.Socket;
import java.time.Instant;
import java.util.BitSet;
import java.util.Optional;
import net.minecraft.ChatFormatting;
import net.minecraft.SharedConstants;
import net.minecraft.network.chat.ChatType;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.chat.LastSeenMessagesValidator;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.network.protocol.common.ClientboundDisconnectPacket;
import net.minecraft.network.protocol.common.ServerboundClientInformationPacket;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerInfoRemovePacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundChatAckPacket;
import net.minecraft.network.protocol.game.ServerboundChatPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.entity.player.ChatVisiblity;
import net.minecraft.world.phys.Vec3;

/** Two independent connections use the actual Canvas codecs. Neither client
 * can inspect the plugin's state or call its event handlers directly. */
public final class ChatClient {
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);

    private static ClientInformation settings(ChatVisiblity visibility) {
        var d = ClientInformation.createDefault();
        return new ClientInformation(d.language(), d.viewDistance(), visibility, d.chatColors(),
            d.modelCustomisation(), d.mainHand(), d.textFilteringEnabled(), d.allowsListing(), d.particleStatus());
    }

    private static void visibility(LocalClient client, ChatVisiblity visibility) throws Exception {
        client.send(client.server, new ServerboundClientInformationPacket(settings(visibility)));
        client.checkQuiet(501);
    }

    private static void send(LocalClient client, String text, LastSeenMessages.Update update) throws Exception {
        client.send(client.server, new ServerboundChatPacket(text, Instant.ofEpochMilli(1234), 42,
            Optional.empty(), update));
    }

    private static void say(LocalClient client, String text) throws Exception {
        if (ServerGamePacketListenerImpl.isChatMessageIllegal(text)) throw new AssertionError("Illegal test message");
        var update = new LastSeenMessages.Update(0, new BitSet(), LastSeenMessages.EMPTY.computeChecksum());
        new LastSeenMessagesValidator(20).applyUpdate(update);
        send(client, text, update);
    }

    private static void expectKey(Component message, String key) {
        if (!(message.getContents() instanceof TranslatableContents contents) || !contents.getKey().equals(key)) {
            throw new AssertionError("Expected " + key + ", got " + message);
        }
    }

    private static void denied(LocalClient client, String key) throws Exception {
        var packet = client.next(ClientboundSystemChatPacket.class);
        var red = Component.translatable(key).withStyle(ChatFormatting.RED).getStyle();
        if (packet.overlay() || !packet.content().getStyle().equals(red)) {
            throw new AssertionError("Incorrect chat warning style " + packet);
        }
        expectKey(packet.content(), key);
    }

    private static void rejected(LocalClient a, LocalClient b) throws Exception {
        var invalid = "§red";
        if (!ServerGamePacketListenerImpl.isChatMessageIllegal(invalid)) throw new AssertionError("Legal character");
        send(b, invalid, new LastSeenMessages.Update(0, new BitSet(), (byte) 0));
        expectKey(b.next(ClientboundDisconnectPacket.class).reason(), "multiplayer.disconnect.illegal_characters");
        a.message(Component.translatable("multiplayer.player.left", "ChatB").getString());
        a.checkRemoval(b);
        a.next(ClientboundPlayerInfoRemovePacket.class);

        var bad = new LastSeenMessages.Update(0, new BitSet(), (byte) 2);
        try {
            new LastSeenMessagesValidator(20).applyUpdate(bad);
            throw new AssertionError("Unexpectedly valid checksum");
        } catch (LastSeenMessagesValidator.ValidationException expected) {
            send(a, "bad checksum", bad);
            expectKey(a.next(ClientboundDisconnectPacket.class).reason(), "multiplayer.disconnect.chat_validation_failed");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int port = Integer.parseInt(args[0]);
        try (var first = new Socket(); var second = new Socket()) {
            var a = new LocalClient(first, port, "ChatA", null);
            var positionA = a.join(SPAWN);
            a.initialView(false);
            var b = new LocalClient(second, port, "ChatB", a, settings(ChatVisiblity.SYSTEM));
            var positionB = b.join(SPAWN);
            b.initialView(false);
            a.accept(positionA);
            a.next(ClientboundCommandsPacket.class);
            // B has a loaded view but no joined player. Existing players
            // must not appear ahead of B's own join and command refresh.
            b.checkQuiet(509);
            b.accept(positionB);
            b.next(ClientboundCommandsPacket.class);
            a.checkTabEntry(b);
            a.checkSpawn(b);
            b.checkTabEntry(a);
            b.checkSpawn(a);
            a.send(a.server, new ServerboundChatAckPacket(0));

            say(a, "hello");
            a.unsignedPluginChat("ChatA", "hello", "<ChatA> hello");
            b.checkQuiet(511);
            say(b, "blocked");
            denied(b, "chat.cannotSend");
            a.command("say announcement");
            a.unsignedChat("ChatA", ChatType.SAY_COMMAND, "announcement", "[ChatA] announcement");
            b.checkQuiet(513);

            visibility(b, ChatVisiblity.FULL);
            say(b, "  café 🌿  ");
            a.unsignedPluginChat("ChatB", "  café 🌿  ", "<ChatB>   café 🌿  ");
            b.unsignedPluginChat("ChatB", "  café 🌿  ", "<ChatB>   café 🌿  ");
            say(a, "seed");
            a.unsignedPluginChat("ChatA", "seed", "<ChatA> bloom 🌱");
            b.unsignedPluginChat("ChatA", "seed", "<ChatA> bloom 🌱");
            say(b, "legacy");
            a.unsignedPluginChat("ChatB", "legacy", "[ChatB] legacy");
            b.unsignedPluginChat("ChatB", "legacy", "[ChatB] legacy");
            say(a, "preview");
            a.unsignedPluginChat("ChatA", "preview", "for ChatA");
            b.unsignedPluginChat("ChatA", "preview", "for ChatB");
            say(b, "private");
            b.unsignedPluginChat("ChatB", "private", "<ChatB> private");
            a.checkQuiet(521);
            for (String noOutput : new String[] {"silence", "mute", ""}) {
                say(a, noOutput);
                a.checkQuiet(531);
                b.checkQuiet(541);
            }

            visibility(b, ChatVisiblity.HIDDEN);
            say(b, "also blocked");
            denied(b, "chat.disabled.options");
            say(a, "invisible");
            a.unsignedPluginChat("ChatA", "invisible", "<ChatA> invisible");
            a.command("say hidden");
            a.unsignedChat("ChatA", ChatType.SAY_COMMAND, "hidden", "[ChatA] hidden");
            b.checkQuiet(551);
            rejected(a, b);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED UNSIGNED CHAT");
        }
    }
}
