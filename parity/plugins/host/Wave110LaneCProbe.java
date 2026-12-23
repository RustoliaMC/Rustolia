import com.destroystokyo.paper.profile.ProfileProperty;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.builder.ArgumentBuilder;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.builder.RequiredArgumentBuilder;
import io.papermc.paper.command.brigadier.Commands;
import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.player.ChatEvent;
import io.papermc.paper.event.server.ServerResourcesReloadedEvent;
import io.papermc.paper.plugin.lifecycle.event.PaperLifecycleEventManager;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEvents;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.lang.foreign.Arena;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.time.Instant;
import java.util.BitSet;
import java.util.List;
import java.util.Optional;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.logging.Logger;
import java.util.stream.Collectors;
import net.minecraft.SharedConstants;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerInfoUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.ClientboundRespawnPacket;
import net.minecraft.network.protocol.game.ServerboundChatPacket;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerChatEvent;
import org.bukkit.event.player.PlayerPreLoginEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.event.world.ChunkPopulateEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;
import static org.mockito.Mockito.*;

/** Run with the JVM library and a fresh flat laboratory server directory.
 * Pass --profile-only to run the live profile check independently. */
public final class Wave110LaneCProbe implements Listener {
    private static final String PLAYER = "ProfileProbe";
    private static final String CHAT = "lifecycle probe chat";
    private static final int CHUNK_X = -48;
    private static final int CHUNK_Z = 65;
    private static final ProfileProperty ADMITTED = new ProfileProperty("probe", "login", "login-signature");
    private static final ProfileProperty UPDATED = new ProfileProperty("probe", "play", "play-signature");
    private final boolean profileOnly;
    private final JavaPlugin plugin = mock(JavaPlugin.class);
    private final CompletableFuture<Void> done = new CompletableFuture<>();
    private final CompletableFuture<Void> reloaded = new CompletableFuture<>();
    private final CompletableFuture<CraftPlayer> joined = new CompletableFuture<>();
    private final CompletableFuture<Void> chatted = new CompletableFuture<>();
    private final CompletableFuture<Void> populated = new CompletableFuture<>();
    private final AtomicInteger syncPreLogin = new AtomicInteger();
    private final AtomicInteger syncChat = new AtomicInteger();
    private final AtomicInteger population = new AtomicInteger();

    private Wave110LaneCProbe(boolean profileOnly) {
        this.profileOnly = profileOnly;
    }

    private static void check(boolean result, String detail) {
        if (!result) throw new AssertionError(detail);
    }

    private <T extends Event> void listen(Class<T> type, java.util.function.Consumer<T> run) {
        Bukkit.getPluginManager().registerEvent(type, this, EventPriority.NORMAL, (ignored, event) -> {
            try {
                run.accept(type.cast(event));
            } catch (Throwable error) {
                done.completeExceptionally(error);
            }
        }, plugin);
    }

    private static Set<String> labels(ClientboundCommandsPacket packet) {
        var context = CommandBuildContext.simple(VanillaRegistries.createWorldLookup(), FeatureFlags.DEFAULT_FLAGS);
        var root = packet.getRoot(context, new ClientboundCommandsPacket.NodeBuilder<Object>() {
            public ArgumentBuilder<Object, ?> createLiteral(String name) {
                return LiteralArgumentBuilder.literal(name);
            }

            public ArgumentBuilder<Object, ?> createArgument(String name, ArgumentType<?> type, Identifier suggestions) {
                return RequiredArgumentBuilder.argument(name, type);
            }

            public ArgumentBuilder<Object, ?> configure(ArgumentBuilder<Object, ?> input, boolean executable, boolean restricted) {
                return input;
            }
        });
        return root.getChildren().stream().map(node -> node.getName()).collect(Collectors.toSet());
    }

    private static <T extends Packet<?>> T awaitPacket(LocalClient client, Class<T> expected) throws Exception {
        while (true) {
            var packet = client.receivePlayPacket();
            if (expected.isInstance(packet)) return expected.cast(packet);
        }
    }

    private void exercise(int port, PipedOutputStream console) {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, PLAYER, null, ClientInformation.createDefault(),
                CraftRegistry.getMinecraftRegistry());
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            var player = joined.get(5, TimeUnit.SECONDS);
            if (!profileOnly) exerciseLifecycle(client, console);
            exerciseProfile(client, player);
            done.complete(null);
        } catch (Throwable error) {
            done.completeExceptionally(error);
        }
    }

    private void exerciseLifecycle(LocalClient client, PipedOutputStream console) throws Exception {
        var initial = labels(awaitPacket(client, ClientboundCommandsPacket.class));
        check(initial.containsAll(List.of("startprobe", "startalias")), "Initial commands and alias");
        var world = Bukkit.getWorlds().getFirst();
        check(!world.isChunkGenerated(CHUNK_X, CHUNK_Z), "Population target must start ungenerated");
        world.getChunkAtAsync(CHUNK_X, CHUNK_Z, true).get(15, TimeUnit.SECONDS);
        populated.get(5, TimeUnit.SECONDS);
        world.getChunkAtAsync(CHUNK_X, CHUNK_Z, false).get(5, TimeUnit.SECONDS);
        check(population.get() == 1, "Population fires once for a newly generated chunk");

        var seen = new LastSeenMessages.Update(0, new BitSet(), LastSeenMessages.EMPTY.computeChecksum());
        client.send(client.server, new ServerboundChatPacket(CHAT, Instant.now(), 42, Optional.empty(), seen));
        chatted.get(5, TimeUnit.SECONDS);
        client.message("<" + PLAYER + "> " + CHAT);
        check(syncChat.get() == 0, "Synchronous chat listeners fired");

        console.write("reload\n".getBytes(StandardCharsets.UTF_8));
        console.flush();
        reloaded.get(10, TimeUnit.SECONDS);
        var refreshed = labels(awaitPacket(client, ClientboundCommandsPacket.class));
        check(refreshed.containsAll(List.of("reloadprobe", "reloadalias"))
            && !refreshed.contains("startprobe") && !refreshed.contains("startalias"), "Refreshed command packet");
    }

    @SuppressWarnings("removal")
    private void exerciseProfile(LocalClient client, CraftPlayer player) throws Exception {
        var edited = new CompletableFuture<Void>();
        player.getScheduler().run(plugin, task -> {
            try {
                var profile = player.getPlayerProfile();
                UUID admittedId = player.getUniqueId();
                profile.setId(new UUID(0, 1));
                profile.setProperty(UPDATED);
                player.setPlayerProfile(profile);
                profile.removeProperty("probe");
                check(admittedId.equals(player.getProfile().id())
                    && admittedId.equals(player.getPlayerProfile().getId())
                    && admittedId.equals(player.getHandle().getGameProfile().id()),
                    "Online profile replacement keeps the admitted UUID");
                check(player.getPlayerProfile().getProperties().contains(UPDATED), "Profile replacement takes a copy");
                check(player.getProfile().properties().get("probe").stream().anyMatch(p -> p.value().equals("play")),
                    "Updated native Java profile");
                edited.complete(null);
            } catch (Throwable error) {
                edited.completeExceptionally(error);
            }
        }, () -> edited.completeExceptionally(new IllegalStateException("Player retired")));
        edited.get(5, TimeUnit.SECONDS);
        ClientboundPlayerInfoUpdatePacket info;
        do {
            info = awaitPacket(client, ClientboundPlayerInfoUpdatePacket.class);
        } while (info.entries().stream().noneMatch(entry -> player.getUniqueId().equals(entry.profileId())
            && entry.profile() != null
            && entry.profile().properties().get("probe").stream()
                .anyMatch(property -> property.value().equals("play") && "play-signature".equals(property.signature()))));
        awaitPacket(client, ClientboundRespawnPacket.class);
        client.acceptOnly(awaitPacket(client, ClientboundPlayerPositionPacket.class));
    }

    @SuppressWarnings("deprecation")
    private void run(Path library) throws Throwable {
        var previous = System.in;
        try (var arena = Arena.ofShared(); var input = new PipedInputStream(); var console = new PipedOutputStream(input)) {
            System.setIn(input);
            var host = PluginProbe.launcher(arena, library);
            var meta = new PluginDescriptionFile("LifecycleProbe", "1", getClass().getName());
            doReturn(meta.getName()).when(plugin).getName();
            doReturn(meta).when(plugin).getPluginMeta();
            doReturn(meta).when(plugin).getDescription();
            doReturn(Logger.getLogger(meta.getName())).when(plugin).getLogger();
            doCallRealMethod().when(plugin).isEnabled();
            doCallRealMethod().when(plugin).setEnabled(anyBoolean());
            plugin.setEnabled(true);
            host.manager.loadPlugin(plugin);

            new PaperLifecycleEventManager<Plugin>(plugin, () -> true).registerEventHandler(
                LifecycleEvents.COMMANDS.newHandler(event -> {
                    boolean initial = event.cause() == Cause.INITIAL;
                    String label = initial ? "startprobe" : "reloadprobe";
                    event.registrar().register(Commands.literal(label).executes(context -> 1).build(),
                        "Lifecycle regression command", List.of(initial ? "startalias" : "reloadalias"));
                }));
            listen(AsyncPlayerPreLoginEvent.class, event -> {
                if (event.getName().equals(PLAYER)) event.getPlayerProfile().setProperty(ADMITTED);
            });
            listen(PlayerPreLoginEvent.class, event -> syncPreLogin.incrementAndGet());
            listen(PlayerChatEvent.class, event -> syncChat.incrementAndGet());
            listen(ChatEvent.class, event -> syncChat.incrementAndGet());
            listen(AsyncChatEvent.class, event -> {
                if (event.message().equals(net.kyori.adventure.text.Component.text(CHAT))) {
                    check(event.isAsynchronous() && event.viewers().contains(Bukkit.getConsoleSender()),
                        "Async chat viewers include the console");
                    chatted.complete(null);
                }
            });
            listen(ChunkPopulateEvent.class, event -> {
                var chunk = event.getChunk();
                if (chunk.getX() == CHUNK_X && chunk.getZ() == CHUNK_Z) {
                    check(Bukkit.isOwnedByCurrentRegion(chunk.getWorld(), CHUNK_X, CHUNK_Z), "Population event owner");
                    population.incrementAndGet();
                    populated.complete(null);
                }
            });
            listen(PlayerJoinEvent.class, event -> {
                var player = (CraftPlayer) event.getPlayer();
                check(syncPreLogin.get() == 0, "Deprecated synchronous pre-login listener fired");
                check(player.getPlayerProfile().getProperties().contains(ADMITTED), "Admitted profile reaches the joined player");
                joined.complete(player);
            });
            listen(ServerResourcesReloadedEvent.class, event -> {
                check(event.getCause() == ServerResourcesReloadedEvent.Cause.COMMAND, "Reload cause");
                check(Bukkit.isGlobalTickThread(), "Reload event owner");
                check(Bukkit.getCommandMap().getCommand("startprobe") == null
                    && Bukkit.getCommandMap().getCommand("lifecycleprobe:startalias") == null, "Stale commands removed");
                check(Bukkit.getHelpMap().getHelpTopic("/reloadprobe") != null
                    && Bukkit.getHelpMap().getHelpTopic("/startprobe") == null, "Help topics rebuilt before reload event");
                reloaded.complete(null);
            });
            listen(ServerLoadEvent.class, event -> {
                check(Bukkit.getHelpMap().getHelpTopic("/startprobe") != null, "Initial help command topic");
                int port = Bukkit.getPort();
                Thread.ofPlatform().daemon().start(() -> exercise(port, console));
            });
            done.orTimeout(45, TimeUnit.SECONDS).whenCompleteAsync((ignored, failure) -> Bukkit.shutdown());
            host.runSession();
            done.join();
        } finally {
            System.setIn(previous);
            HandlerList.unregisterAll(this);
        }
    }

    public static void main(String[] args) throws Throwable {
        boolean profileOnly = args.length == 2 && args[1].equals("--profile-only");
        if (!profileOnly) {
            check("true".equalsIgnoreCase(System.getenv("RUSTOLIA_DATAPACK_MANAGEMENT")),
                "Enable runtime datapack management");
        }
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        new Wave110LaneCProbe(profileOnly).run(Path.of(args[0]).toAbsolutePath());
        Bootstrap.realStdoutPrintln(profileOnly ? "PASS live player profile replacement"
            : "PASS chunk population, login and live profiles, async chat viewers, command and help reload");
    }
}
