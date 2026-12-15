import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerClientLoadedWorldEvent;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

public class ClientLoadTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var protocol = GameProtocols.SERVERBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()),
            new GameProtocols.Context() {
                public boolean hasInfiniteMaterials() { return false; }
                public boolean canUseCommandBlocks() { return false; }
            });
        var wire = Unpooled.buffer();
        protocol.codec().encode(wire,new ServerboundPlayerLoadedPacket());
        if (wire.readableBytes()!=1 || wire.readUnsignedByte()!=44) throw new AssertionError("player_loaded ID");
        wire.release();
        var owner = mock(ServerPlayer.class);
        var player = mock(CraftPlayer.class);
        when(owner.getBukkitEntity()).thenReturn(player);
        var listener = mock(ServerGamePacketListenerImpl.class, CALLS_REAL_METHODS);
        listener.player = owner;
        owner.connection = listener;
        var accept = ServerGamePacketListenerImpl.class.getDeclaredMethod("markClientLoaded", boolean.class);
        accept.setAccessible(true);
        var seen = new ArrayList<Boolean>();
        var manager = mock(PluginManager.class);
        doAnswer(call -> {
            PlayerClientLoadedWorldEvent event = call.getArgument(0);
            if (event.getPlayer() != player) throw new AssertionError("wrong player");
            seen.add(event.isTimeout());
            return null;
        }).when(manager).callEvent(any(PlayerClientLoadedWorldEvent.class));
        int steps = 0;
        try (var bukkit = mockStatic(Bukkit.class);
             var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(manager);
            String tick = "t".repeat(59);
            // R starts a load, t advances one player tick, A invokes the
            // client packet's callback and D marks the death transition.
            String script = "RAAttDR" + tick + "AttDR" + tick + "tAttDR" + tick + "tttDRtAADDRtAA";
            for (char step : script.toCharArray()) {
                seen.clear();
                switch (step) {
                    case 'R' -> listener.restartClientLoadTimerAfterRespawn();
                    case 't' -> listener.tickClientLoadTimeout();
                    case 'A' -> accept.invoke(listener, false);
                    case 'D' -> listener.markClientUnloadedAfterDeath();
                    default -> throw new AssertionError(step);
                }
                if (seen.size() > 1) throw new AssertionError("duplicate notification");
                out.writeByte(step);
                out.writeBoolean(listener.hasClientLoaded());
                out.writeByte(seen.isEmpty() ? 0 : seen.getFirst() ? 2 : 1);
                ++steps;
            }
        }
        Bootstrap.realStdoutPrintln("TRACE world load steps " + steps);
    }
}
