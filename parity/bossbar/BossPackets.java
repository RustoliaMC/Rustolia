import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.bossevents.CustomBossEvent;
import net.minecraft.server.level.ServerBossEvent;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.BossEvent.BossBarColor;
import net.minecraft.world.BossEvent.BossBarOverlay;
import static org.mockito.Mockito.*;

/** The pinned server controls visibility, changes and packet generation.
 * Only the player and its final network sink are mocked. */
public final class BossPackets {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        var rows = new ArrayList<String>();
        class Capture {
            StringBuilder row;
            void step(String name, Runnable change) {
                row = new StringBuilder(name);
                change.run();
                rows.add(row.toString());
            }
            void send(Packet<? super ClientGamePacketListener> packet) {
                var data = Unpooled.buffer();
                try {
                    protocol.codec().encode(data, packet);
                    row.append('\t').append(ByteBufUtil.hexDump(data));
                } finally {
                    data.release();
                }
            }
        }
        var trace = new Capture();
        var player = mock(ServerPlayer.class);
        when(player.getUUID()).thenReturn(new UUID(0, 19));
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doAnswer(call -> {
            trace.send(call.getArgument(0));
            return null;
        }).when(player.connection).send(any(Packet.class));
        var bar = new CustomBossEvent(UUID.fromString("00112233-4455-6677-8899-aabbccddeeff"),
            Identifier.parse("rustolia:trial"), Component.literal("Garden 🌱"), () -> {});
        trace.step("unassigned", () -> bar.onPlayerConnect(player));
        trace.step("show", () -> bar.addPlayer(player));
        trace.step("duplicate", () -> bar.addPlayer(player));
        trace.step("value", () -> bar.setValue(37));
        trace.step("maximum", () -> bar.setMax(150));
        trace.step("unchanged", () -> bar.setValue(37));
        trace.step("rename", () -> bar.setName(Component.translatable("container.lectern")));
        trace.step("same_name", () -> bar.setName(Component.translatable("container.lectern")));
        for (var color : BossBarColor.values()) {
            trace.step(color.getName() + "/" + color.getFormatting().name().toLowerCase(java.util.Locale.ROOT),
                () -> bar.setColor(color));
        }
        for (var style : BossBarOverlay.values()) {
            trace.step(style.getName(), () -> bar.setOverlay(style));
        }
        // Exactly one flag changes per step, visiting all combinations.
        for (int flags : new int[] {1, 3, 2, 6, 7, 5, 4, 0}) {
            trace.step("flags" + flags, () -> {
                bar.setDarkenScreen((flags & 1) != 0);
                bar.setPlayBossMusic((flags & 2) != 0);
                bar.setCreateWorldFog((flags & 4) != 0);
            });
        }
        trace.step("hide", () -> bar.setVisible(false));
        trace.step("hidden_edit", () -> {
            bar.setValue(300);
            bar.setDarkenScreen(true);
            bar.setCreateWorldFog(true);
            bar.setColor(BossBarColor.YELLOW);
        });
        trace.step("reshow", () -> bar.setVisible(true));
        trace.step("disconnect", () -> bar.onPlayerDisconnect(player));
        trace.step("reconnect", () -> bar.onPlayerConnect(player));
        var region = new ServerBossEvent(new UUID(0, 7), Component.literal("Region"),
            BossBarColor.GREEN, BossBarOverlay.NOTCHED_10);
        trace.step("region", () -> region.addPlayer(player));
        trace.step("remove", () -> bar.removePlayer(player));
        trace.step("removed_login", () -> bar.onPlayerConnect(player));
        trace.step("region_tick", () -> region.setProgress(0.125F));
        trace.step("clear", region::removeAllPlayers);
        Files.write(Path.of(args[0]), rows);
    }
}
