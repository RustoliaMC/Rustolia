import com.mojang.authlib.GameProfile;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.threadedregions.RegionizedServer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Queue;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.network.Connection;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.PacketUtils;
import net.minecraft.network.protocol.common.ClientboundDisconnectPacket;
import net.minecraft.network.protocol.common.ServerboundClientInformationPacket;
import net.minecraft.network.protocol.common.ServerboundResourcePackPacket;
import net.minecraft.network.protocol.configuration.ConfigurationProtocols;
import net.minecraft.network.protocol.configuration.ServerboundAcceptCodeOfConductPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.server.dedicated.DedicatedServerProperties;
import net.minecraft.server.dedicated.Settings;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.network.CommonListenerCookie;
import net.minecraft.server.network.ConfigurationTask;
import net.minecraft.server.network.ServerCommonPacketListenerImpl;
import net.minecraft.server.network.ServerConfigurationPacketListenerImpl;
import net.minecraft.server.network.config.JoinWorldTask;
import net.minecraft.server.network.config.ServerCodeOfConductConfigurationTask;
import net.minecraft.server.network.config.ServerResourcePackConfigurationTask;
import org.bukkit.Bukkit;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Drive the real configuration queue between registry sync and joining the world. */
public final class ConfigurationTrace {
    private static <T extends PacketListener> String encode(ProtocolInfo<T> protocol, Packet<? super T> packet) {
        var buffer = Unpooled.buffer();
        try {
            protocol.codec().encode(buffer, packet);
            return ByteBufUtil.hexDump(buffer);
        } finally {
            buffer.release();
        }
    }

    @SuppressWarnings("unchecked")
    private static void trace(MinecraftServer server, DedicatedServerProperties properties,
            boolean matching, ServerboundResourcePackPacket.Action action, List<String> trace) throws Exception {
        var output = new ArrayList<String>();
        var connected = new boolean[]{true};
        var connection = mock(Connection.class, call -> {
            switch (call.getMethod().getName()) {
                case "isConnected" -> { return connected[0]; }
                case "send" -> output.add(encode(ConfigurationProtocols.CLIENTBOUND, call.getArgument(0)));
                case "setReadOnly" -> connected[0] = false;
            }
            return RETURNS_DEFAULTS.answer(call);
        });
        var cookie = CommonListenerCookie.createInitial(new GameProfile(new UUID(0, 1), "Trace"), false);
        var listener = spy(new ServerConfigurationPacketListenerImpl(server, connection, cookie));
        var language = properties.properties.getProperty("trace-language");
        if (language != null) {
            var info = cookie.clientInformation();
            listener.clientInformation = new ClientInformation(language, info.viewDistance(), info.chatVisibility(),
                info.chatColors(), info.modelCustomisation(), info.mainHand(), info.textFilteringEnabled(),
                info.allowsListing(), info.particleStatus());
            output.add(">" + encode(ConfigurationProtocols.SERVERBOUND,
                new ServerboundClientInformationPacket(listener.clientInformation)));
        }
        doAnswer(call -> {
            output.add(encode(ConfigurationProtocols.CLIENTBOUND, call.getArgument(0)));
            return null;
        }).when(listener).send(any(Packet.class));
        var type = ServerConfigurationPacketListenerImpl.class;
        var add = type.getDeclaredMethod("addOptionalTasks");
        add.setAccessible(true);
        add.invoke(listener);
        var queue = type.getDeclaredField("configurationTasks");
        queue.setAccessible(true);
        ((Queue<ConfigurationTask>)queue.get(listener)).add(new JoinWorldTask());
        var start = type.getDeclaredMethod("startNextTask");
        start.setAccessible(true);
        start.invoke(listener);
        if (connected[0] && listener.currentTask instanceof ServerCodeOfConductConfigurationTask) {
            var accept = ServerboundAcceptCodeOfConductPacket.INSTANCE;
            output.add(">" + encode(ConfigurationProtocols.SERVERBOUND, accept));
            listener.handleAcceptCodeOfConduct(accept);
        }
        if (connected[0] && listener.currentTask instanceof ServerResourcePackConfigurationTask) {
            var id = properties.serverResourcePackInfo.orElseThrow().id();
            var packet = new ServerboundResourcePackPacket(matching ? id : new UUID(1, 2), action);
            output.add(">" + encode(ConfigurationProtocols.SERVERBOUND, packet));
            listener.handleResourcePackResponse(packet);
            if (connected[0] && listener.currentTask instanceof ServerResourcePackConfigurationTask) {
                var success = new ServerboundResourcePackPacket(id, ServerboundResourcePackPacket.Action.SUCCESSFULLY_LOADED);
                output.add(">" + encode(ConfigurationProtocols.SERVERBOUND, success));
                listener.handleResourcePackResponse(success);
            }
        }
        if (connected[0] && !(listener.currentTask instanceof JoinWorldTask)) throw new AssertionError(output);
        trace.add(String.join(" ", output));
    }

    @SuppressWarnings("unchecked")
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var server = mock(MinecraftServer.class);
        // KeepAliveTrace compares the listener's dispatch decisions. Capture
        // the corresponding disconnect component and packet ID here.
        var timeout = ServerCommonPacketListenerImpl.class.getDeclaredField("TIMEOUT_DISCONNECTION_MESSAGE");
        timeout.setAccessible(true);
        Files.writeString(Path.of("timeout.trace"), encode(ConfigurationProtocols.CLIENTBOUND,
            new ClientboundDisconnectPacket((Component)timeout.get(null))));
        var read = DedicatedServer.class.getDeclaredMethod("readCodeOfConducts");
        read.setAccessible(true);
        when(server.isResourcePackRequired()).thenCallRealMethod();
        try (var threads = mockStatic(PacketUtils.class);
             var globals = mockStatic(GlobalConfiguration.class);
             var bukkit = mockStatic(Bukkit.class);
             var region = mockStatic(RegionizedServer.class);
             var files = Files.list(Path.of("."))) {
            var config = new GlobalConfiguration();
            config.misc = config.new Misc();
            globals.when(GlobalConfiguration::get).thenReturn(config);
            var manager = mock(PluginManager.class);
            bukkit.when(Bukkit::getPluginManager).thenReturn(manager);
            region.when(RegionizedServer::isGlobalTickThread).thenReturn(true);
            for (var file : files.filter(path -> path.toString().endsWith(".properties")).sorted().toList()) {
                var p = new DedicatedServerProperties(Settings.loadFromFile(file), null);
                var codes = p.codeOfConduct ? (Map<String, String>)read.invoke(null) : Map.<String, String>of();
                when(server.getCodeOfConducts()).thenReturn(codes);
                when(server.getServerResourcePack()).thenReturn(p.serverResourcePackInfo);
                var lines = new ArrayList<String>();
                for (var action : ServerboundResourcePackPacket.Action.values()) {
                    trace(server, p, true, action, lines);
                    if (!file.getFileName().toString().startsWith("matrix")) break;
                    trace(server, p, false, action, lines);
                }
                Files.write(Path.of(file + ".trace"), lines);
            }
        }
    }
}
