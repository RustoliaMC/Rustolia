import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent;
import com.destroystokyo.paper.event.entity.EntityPathfindEvent;
import com.mojang.brigadier.context.StringRange;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.event.block.BlockBreakProgressUpdateEvent;
import io.papermc.paper.event.packet.ClientTickEndEvent;
import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.player.ChatEvent;
import io.papermc.paper.event.player.PlayerServerFullCheckEvent;
import io.papermc.paper.event.world.WorldGameRuleChangeEvent;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.io.StringReader;
import java.lang.foreign.Arena;
import java.lang.reflect.Array;
import java.lang.reflect.Modifier;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.List;
import java.util.Optional;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import java.util.function.Supplier;
import java.util.logging.Level;
import java.util.logging.LogRecord;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.event.ClickEvent;
import net.kyori.adventure.text.event.HoverEvent;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.TextColor;
import net.kyori.adventure.text.format.TextDecoration;
import net.kyori.adventure.text.object.ObjectContents;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.kyori.adventure.util.HSVLike;
import net.kyori.adventure.util.TriState;
import net.md_5.bungee.api.chat.TextComponent;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.protocol.game.ClientboundCommandSuggestionsPacket;
import net.minecraft.network.protocol.game.ClientboundLoginPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerLookAtPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundChatCommandPacket;
import net.minecraft.network.protocol.game.ServerboundCommandSuggestionPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.Mth;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.GameRules;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.attribute.Attribute;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.conversations.Conversation;
import org.bukkit.conversations.ExactMatchConversationCanceller;
import org.bukkit.craftbukkit.CraftChunk;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.damage.DamageType;
import org.bukkit.entity.Ageable;
import org.bukkit.entity.Bat;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.SpawnCategory;
import org.bukkit.entity.ZombieVillager;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockFromToEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.EntityShootBowEvent;
import org.bukkit.event.entity.ProjectileHitEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.inventory.PrepareInventoryResultEvent;
import org.bukkit.event.player.PlayerChatEvent;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginManager;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;

/**
 * Boots the plugin host with an existing native library and connects a local
 * protocol client. Uses the same RUSTOLIA_PLUGIN_SAVE and
 * RUSTOLIA_PLUGIN_REGISTRY settings as the other live host probes.
 */
@SuppressWarnings({"deprecation", "removal"})
public final class CanvasApiComplianceProbe {
    private static final String PLAYER = "CanvasCompliance";
    private static final String CHAT_INPUT = "canvas compliance chat";
    private static final String CHAT_OUTPUT = "canvas async chat verified";
    private static final String SPIGOT_BROADCAST = "Canvas Spigot broadcast";
    private static final String SPIGOT_VARARGS_BROADCAST = "Canvas Spigot varargs broadcast";
    private static final int CHAT_RGB = 0xFF55AA;
    private static final String CHAT_HOVER = "Canvas chat tooltip";
    private static final String CHAT_SUGGESTION = "/canvascompletions";
    private static final String COMPLETION_INPUT = "/canvascompletions sug";
    private static final NamespacedKey RECIPE = new NamespacedKey("canvas_probe", "stone_to_diamond");

    private CanvasApiComplianceProbe() {}

    public static void main(String[] args) throws Throwable {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        if (args.length == 2 && args[0].equals("--client")) {
            runClient(Integer.parseInt(args[1]));
            return;
        }
        if (args.length != 1) throw new IllegalArgumentException("Provide the path to librustolia_jvm.so");
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        verifyHealthCommands();

        // The host treats console EOF as a shutdown request.
        try (var console = new PipedOutputStream(); var input = new PipedInputStream(console)) {
            var previous = System.in;
            System.setIn(input);
            try {
                verifyLiveHost(Path.of(args[0]).toAbsolutePath(), console);
            } finally {
                System.setIn(previous);
            }
        }
        Bootstrap.realStdoutPrintln("CANVAS_API_COMPLIANCE_PROBE_OK");
    }

    private static void verifyHealthCommands() throws Exception {
        var snapshot = new AtomicReference<>("""
            {
              "scheduler_type": "EDF", "workers": 3, "target_tps": 20, "online_players": 1,
              "load_rate": 12.26, "gen_rate": 2.58,
              "global": {"tps_5s": 20, "mspt_5s": 0.5, "util_5s": 0.01,
                         "tps_15s": 19.75, "mspt_15s": 0.5, "util_15s": 0.01, "tps_1m": 20},
              "phases": {"ticks": 4, "region_ticks": 1, "avg_total_ms": 3, "max_total_ms": 6, "avg_region_tasks_ms": 0.35,
                         "avg_players_ms": 0.21, "avg_chunks_ms": 0.18, "avg_entities_ms": 0.17,
                         "avg_block_entities_ms": 0.16, "avg_autosave_ms": 0.15, "avg_jvm_bridge_ms": 0.14,
                         "stream_q_fg": 2, "stream_q_bg": 3, "gen_fg": 5, "gen_bg": 7},
              "worlds": [
                {"name": "world_nether", "dimension": "minecraft:the_nether", "regions": [
                  {"id": 2, "center_chunk_x": 10, "center_chunk_z": 1, "util_15s": 0.8, "mspt_15s": 41,
                   "tps_15s": 19, "mspt_p95": 47, "sprinting": true}]},
                {"name": "world", "dimension": "minecraft:overworld", "regions": [
                  {"id": 1, "center_chunk_x": -2, "center_chunk_z": 3, "util_15s": 0.8, "mspt_15s": 25,
                   "tps_15s": 18, "util_1m": 0.625, "mspt_1m": 22.5, "tps_1m": 19.25,
                   "chunks": 121, "players": 1, "entities": 42, "mspt_min": 5, "mspt_p50": 20,
                   "mspt_p95": 40, "mspt_max": 49}]}
              ],
              "player_regions": {"7": {"world": "world", "dimension": "minecraft:overworld", "region_id": 1}}
            }
            """);
        var report = new AtomicReference<CompletableFuture<Component>>(new CompletableFuture<>());
        var messages = new ArrayList<Component>();
        var player = mock(Player.class);
        var console = mock(org.bukkit.command.ConsoleCommandSender.class);
        for (var sender : List.<CommandSender>of(player, console)) {
            doReturn(true).when(sender).hasPermission("bukkit.command.tps");
            doAnswer(call -> {
                messages.add(call.getArgument(0));
                return null;
            }).when(sender).sendMessage(any(Component.class));
        }
        doReturn(7).when(player).getEntityId();
        var filter = PlainTextComponentSerializer.plainText();
        try (var profiler = new ProfilerCommand(snapshot::get, (sender, component) -> {
            if (sender == player) report.get().complete(component);
            else report.get().completeExceptionally(new AssertionError("Report recipient changed"));
        })) {
            var tps = new CanvasTpsCommand(snapshot::get, profiler);
            check(tps.execute(console, "tps", new String[] {"server", "2"}), "Execute console TPS");
            var summary = messages.removeFirst();
            var plain = filter.serialize(summary);
            check(plain.equals("""
                Server Health Report
                 - Online Players: 1
                 - Scheduler Type: EDF
                 - Worlds: 2
                   - world: 1 region, 18.00 average TPS, 80.0/300.0% util
                   - world_nether: 1 region, 19.00 average TPS, 80.0/300.0% util
                 - Total regions: 2
                 - Utilisation: 161.0% / 300.0%
                 - Load rate: 12.26, Gen rate: 2.58
                 - Min/Median/Max TPS: 18.00/18.50/19.00
                Highest 2 utilisation regions
                 Click to teleport
                 - Region around block [w:'world',-24,80,56]:
                   80.0% util at 25.00 MSPT at 18.00 TPS
                   Chunks: 121 Players: 1 Entities: 42
                 - Region around block [w:'world_nether',168,80,24]:
                   80.0% util at 41.00 MSPT at 19.00 TPS
                   Chunks: 0 Players: 0 Entities: 0"""), "Canvas plain health layout: " + plain);
            check(containsComponent(summary, Component.text("Server Health Report\n", TextColor.color(0x4FA4F0),
                TextDecoration.BOLD)), "Exact Canvas header color and bold");
            check(containsComponent(summary, Component.text("Online Players: ", TextColor.color(0x3091ED))),
                "Exact Canvas primary color");
            check(containsComponent(summary, Component.text("1\n", TextColor.color(0x91C6F3))), "Exact Canvas information color");
            check(containsComponent(summary, Component.text(" - ", TextColor.color(0x2161BC), TextDecoration.BOLD)),
                "Exact Canvas list color and bold");
            check(containsComponent(summary, Component.text("1 region", TextColor.color(0x68B1F0))), "Exact Canvas secondary color");
            check(containsComponent(summary, Component.text("18.00", TextColor.color(HSVLike.hsvLike(70f / 360, 0.85f, 0.8f)))),
                "Canvas TPS hue");
            check(containsComponent(summary, Component.text("25.00", TextColor.color(HSVLike.hsvLike(90f / 360, 0.85f, 0.8f)))),
                "Canvas MSPT hue");
            check(containsComponent(summary, Component.text("80.0", TextColor.color(HSVLike.hsvLike(15f / 360, 0.85f, 0.8f)))),
                "Canvas utilisation hue");
            check(containsComponent(summary, Component.text("41.00", NamedTextColor.LIGHT_PURPLE)), "Canvas sprinting color");

            var worldLine = childRunning(summary, "/tps world world 2");
            check(worldLine.hoverEvent().equals(HoverEvent.showText(Component.text(
                "Click to view highest utilizing regions for \"world\"", TextColor.color(0x68B1F0)))), "World hover text");
            var entries = summary.children().getLast();
            var regionLine = childRunning(entries, "/minecraft:execute as @s in minecraft:overworld run minecraft:tp -24.5 80 56.5");
            check(regionLine.hoverEvent().equals(HoverEvent.showText(Component.text(
                "Click to teleport to [w:'world',-24,80,56]", TextColor.color(0x68B1F0)))), "Teleport hover text");
            tps.execute(player, "tps", new String[] {"world", "world", "2"});
            check(filter.serialize(messages.removeFirst()).startsWith("Highest 1 utilisation regions in world\n"),
                "World expansion is filtered");
            tps.execute(player, "tps", new String[] {"region"});
            check(filter.serialize(messages.removeFirst()).equals("""
                Region around block [w:'world',-24,80,56]:
                15s: 80.0% util at 25.00 MSPT at 18.00 TPS
                1m: 62.5% util at 22.50 MSPT at 19.25 TPS
                Chunks: 121 Players: 1 Entities: 42"""), "Player region report");
            tps.execute(console, "tps", new String[] {"region"});
            check(messages.removeFirst().equals(Component.text("Cannot see current region information as console",
                NamedTextColor.RED)), "Console region error");
            check(tps.tabComplete(player, "tps", new String[] {"p"}).equals(List.of("profile"))
                && tps.tabComplete(player, "tps", new String[] {"server", ""}).equals(List.of("3", "5", "10"))
                && tps.tabComplete(player, "tps", new String[] {"profile", "st"}).equals(List.of("start", "stop")),
                "TPS completions");

            tps.execute(console, "tps", new String[] {"profile", "report"});
            var diagnostics = filter.serialize(messages.removeFirst());
            check(diagnostics.contains("Global Region & Runtime") && diagnostics.contains("JVM Bridge (avg ms): 0.14")
                && diagnostics.contains("Stream Queues (FG/BG): 2 / 3")
                && diagnostics.contains("MSPT min / p50 / p95 / max: 5.00 / 20.00 / 40.00 / 49.00"),
                "Profiler report includes Rust phases, queues and percentiles");

            // Exercise auto-stop and early stop with a runnable Java stack, independent of native health availability.
            profiler.execute(player, "profiler", new String[] {"start", "1"});
            check(filter.serialize(messages.removeFirst()).equals("Sampling JVM stacks for 1 seconds"), "Profiler start");
            snapshot.set(snapshot.get().replace("\"ticks\": 4", "\"ticks\": 8")
                .replace("\"region_ticks\": 1", "\"region_ticks\": 3").replace("\"avg_chunks_ms\": 0.18", "\"avg_chunks_ms\": 0.30")
                .replace("\"avg_total_ms\": 3", "\"avg_total_ms\": 4").replace("\"max_total_ms\": 6", "\"max_total_ms\": 9"));
            long busyUntil = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(150);
            while (System.nanoTime() < busyUntil) Thread.onSpinWait();
            var sampled = filter.serialize(report.get().get(5, TimeUnit.SECONDS));
            check(sampled.contains("Top 12 Hot JVM Methods") && sampled.contains("CanvasApiComplianceProbe.verifyHealthCommands")
                && sampled.contains("Chunks (avg ms): 0.36")
                && sampled.contains("Total (avg/window max ms): 5.00 / 9.00")
                && sampled.contains("Top Slowest Regions"), "Profiler sampling report: " + sampled);
            report.set(new CompletableFuture<>());
            profiler.execute(player, "profiler", new String[] {"start", "120"});
            messages.removeFirst();
            profiler.execute(player, "profiler", new String[] {"stop"});
            check(filter.serialize(report.get().get(3, TimeUnit.SECONDS)).contains("Rustolia Profiler Sampling Report"),
                "Profiler early stop");

            snapshot.set("""
                {"target_tps": 20, "workers": 1, "scheduler_type": "EDF", "worlds": [],
                 "global": {"tps_15s": 19.75, "mspt_15s": 0.5, "util_15s": 0.01}}
                """);
            tps.execute(console, "tps", new String[0]);
            var idle = filter.serialize(messages.removeFirst());
            check(idle.contains("Min/Median/Max TPS: 19.75/19.75/19.75\n")
                && idle.contains("Global Region: 1.0% util at 0.50 MSPT at 19.75 TPS"), "Idle global fallback");

            snapshot.set(null);
            tps.execute(console, "tps", new String[0]);
            check(messages.removeFirst().equals(Component.text("Rustolia health snapshot unavailable", NamedTextColor.RED)),
                "Missing native health snapshot");
        }
    }

    private static boolean containsComponent(Component tree, Component expected) {
        return tree.equals(expected) || tree.children().stream().anyMatch(child -> containsComponent(child, expected));
    }

    private static Component childRunning(Component parent, String command) {
        return parent.children().stream().filter(child -> ClickEvent.runCommand(command).equals(child.clickEvent()))
            .findFirst().orElseThrow(() -> new AssertionError("Missing click command " + command));
    }

    private static void verifyLiveHost(Path library, PipedOutputStream console) throws Exception {
        // The live host owns the bootstrap thread while the local client drives
        // API checks on the same global and entity schedulers plugins use.
        var ready = new CompletableFuture<PluginLauncher>();
        var completed = new CompletableFuture<Void>();
        var capacityChecks = new AtomicInteger();
        var plugin = mock(Plugin.class);
        doReturn(true).when(plugin).isEnabled();
        doReturn("CanvasComplianceProbe").when(plugin).getName();
        var meta = new PluginDescriptionFile(plugin.getName(), "1", CanvasApiComplianceProbe.class.getName());
        doReturn(meta).when(plugin).getPluginMeta();
        doReturn(meta).when(plugin).getDescription();
        var worker = Thread.ofPlatform().daemon().name("Canvas compliance host").start(() -> {
            try (var arena = Arena.ofShared()) {
                var host = PluginProbe.launcher(arena, library);
                try {
                    verifyClassConversion(Bukkit.getServer(), meta);
                    verifyEventFastPaths();
                    verifyEventMask(host, plugin);
                    listen(plugin, PlayerServerFullCheckEvent.class, event -> {
                        if (event.isAllowed() && PLAYER.equals(event.getPlayerProfile().getName())) capacityChecks.incrementAndGet();
                    });
                    listen(plugin, ServerLoadEvent.class, event -> {
                        var command = new Command("canvascompletions") {
                            @Override public boolean execute(CommandSender sender, String label, String[] args) {
                                return true;
                            }
                        };
                        if (Bukkit.getCommandMap().register("canvas_probe", command)) ready.complete(host);
                        else ready.completeExceptionally(new AssertionError("Register suggestion fixture command"));
                    });
                    host.runSession();
                } finally {
                    HandlerList.unregisterAll(plugin);
                }
                completed.complete(null);
            } catch (Throwable error) {
                ready.completeExceptionally(error);
                completed.completeExceptionally(error);
            }
        });

        try {
            var host = ready.get(60, TimeUnit.SECONDS);
            var server = (CraftServer) Bukkit.getServer();
            check(server.isTickingWorlds(), "Worlds should be ticking after server load");
            verifyRegistries();
            var commands = server.getCommandMap();
            var tps = commands.getCommand("tps");
            var profiler = commands.getCommand("profiler");
            check(tps instanceof CanvasTpsCommand && List.of("bukkit:tps", "paper:tps", "canvas:tps", "rustolia:tps")
                .stream().allMatch(alias -> commands.getCommand(alias) == tps), "Live TPS registration and aliases");
            check(profiler instanceof ProfilerCommand && commands.getCommand("rustolia:profiler") == profiler
                && commands.getCommand("canvas:profiler") == profiler, "Live profiler registration and aliases");
            check(server.getConsoleSender().hasPermission("bukkit.command.tps"), "Console health command permission");
            if (host.symbols.find("rustolia_live_health_json").isEmpty()) {
                check(host.liveHealthJson() == null, "Older native library health fallback");
            } else {
                check(CanvasTpsCommand.readHealth(host::liveHealthJson) != null, "Live native health snapshot");
            }
            console.write(("paper:tps region\nrustolia:tps server 2\ncanvas:profiler report\n")
                .getBytes(StandardCharsets.UTF_8));
            console.flush();
            // Paper's registry holders permit one registration per JVM.
            var client = new ProcessBuilder(Path.of(System.getProperty("java.home"), "bin", "java").toString(),
                "--enable-native-access=ALL-UNNAMED", "-cp", System.getProperty("java.class.path"),
                CanvasApiComplianceProbe.class.getName(), "--client", Integer.toString(server.getPort()))
                .redirectOutput(ProcessBuilder.Redirect.INHERIT)
                .redirectError(ProcessBuilder.Redirect.INHERIT)
                .start();
            try (var connection = new DataOutputStream(client.getOutputStream())) {
                var player = awaitPlayer(server);
                check(capacityChecks.get() == 1, "Server capacity event during live login");
                verifyMobEvents(host, player, plugin);
                owned(player, plugin, () -> verifyEntityData(host, player, plugin));
                verifyApi(server, player, (CraftWorld) player.getWorld(), plugin);
                verifyRichChatComponent(host, server, player, plugin);
                owned(player, plugin, () -> {
                    player.addAttachment(plugin, "bukkit.command.tps", true);
                    check(player.hasPermission("bukkit.command.tps"), "Player health command permission");
                });

                var suggestions = registerSuggestionCheck(player, plugin);
                try {
                    verifyBlockPlacement(player, plugin, connection);
                    check(client.waitFor(20, TimeUnit.SECONDS) && client.exitValue() == 0, "Client routing checks");
                } finally {
                    HandlerList.unregisterAll(suggestions);
                }
            } finally {
                if (!client.waitFor(10, TimeUnit.SECONDS)) {
                    client.destroyForcibly();
                    throw new AssertionError("Local protocol client did not stop");
                }
                check(client.exitValue() == 0, "Local protocol client exit");
            }
        } finally {
            HandlerList.unregisterAll(plugin);
            var server = Bukkit.getServer();
            if (server != null) server.shutdown();
            completed.get(30, TimeUnit.SECONDS);
            worker.join();
        }
    }

    private static void verifyMobEvents(LiveHost host, CraftPlayer player, Plugin plugin) throws Exception {
        owned(player, plugin, () -> {
            verifyConversionSpawn(host, player, plugin, EntityType.ZOMBIE_VILLAGER, EntityType.VILLAGER,
                CreatureSpawnEvent.SpawnReason.CURED);
            verifyConversionSpawn(host, player, plugin, EntityType.VILLAGER, EntityType.ZOMBIE_VILLAGER,
                CreatureSpawnEvent.SpawnReason.INFECTION);
        });
        var genericKill = MobDeathEvents.source("minecraft:generic_kill", null, null);
        check(genericKill.getDamageType() == DamageType.GENERIC_KILL && genericKill.getDirectEntity() == null
            && genericKill.getCausingEntity() == null, "Unattributed generic kill damage source");

        var liveBat = new AtomicReference<Bat>();
        var death = new CompletableFuture<Void>();
        var listener = listen(plugin, EntityDeathEvent.class, event -> {
            if (event.getEntity() != liveBat.get()) return;
            finish(death, () -> {
                var bat = (Bat) event.getEntity();
                var health = bat.getAttribute(Attribute.MAX_HEALTH);
                check(health != null && health.getValue() == 6.0 && event.getReviveHealth() == 6.0,
                    "Bat death uses the live maximum health");
                check(bat.isDead() && bat.getHealth() == 0.0 && event.getDamageSource().getDamageType() == DamageType.GENERIC_KILL,
                    "Bat death reports generic kill and zero health");
            });
        });
        try {
            owned(player, plugin, () -> {
                var bat = (Bat) player.getWorld().spawnEntity(player.getLocation(), EntityType.BAT);
                liveBat.set(bat);
                check(bat.isAwake(), "Bat awake default");
                bat.setAwake(false);
                check(!bat.isAwake(), "Bat awake setter");
                var health = bat.getAttribute(Attribute.MAX_HEALTH);
                check(health != null && health.getValue() == bat.getMaxHealth() && health.getValue() == 6.0,
                    "Live Bat maximum health attribute");
                var snapshot = new FriendlyByteBuf(Unpooled.buffer());
                try {
                    writeMobSnapshot(snapshot, bat.getUniqueId(), EntityType.BAT, bat.getLocation(), 6);
                    var eventBat = MobSnapshot.read(host, bat.getEntityId(), snapshot, 0, null, null, bat.getWorld());
                    verifyEntityDataContracts(eventBat);
                    eventBat.getPersistentDataContainer().set(ENTITY_TAG, PersistentDataType.STRING, "snapshot");
                    var live = bat.getPersistentDataContainer();
                    check("snapshot".equals(live.get(ENTITY_TAG, PersistentDataType.STRING)), "Mob snapshot uses live PDC");
                    live.remove(ENTITY_TAG);
                } finally {
                    snapshot.release();
                }
            });
            var result = host.runNativeConsoleCommand("kill @e[type=bat]");
            check(result != null && result.contains("Killed"), "Kill command completed: " + result);
            death.get(10, TimeUnit.SECONDS);
            check(host.failure.get() == null, "Mob death leaves the session healthy");
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static final NamespacedKey ENTITY_TAG = new NamespacedKey("canvas_probe", "entity_tag");

    private static void verifyEntityData(LiveHost host, CraftPlayer player, Plugin plugin) {
        verifyEntityDataContracts(player);
        // Synthetic callbacks need an explicit world because the scheduler task has no native event frame.
        var callbacks = mock(LiveHost.class);
        try {
            var blocks = LiveHost.class.getDeclaredField("blocks");
            var manager = LiveHost.class.getDeclaredField("manager");
            blocks.setAccessible(true);
            manager.setAccessible(true);
            blocks.set(callbacks, host.blocks);
            manager.set(callbacks, host.manager);
        } catch (ReflectiveOperationException error) {
            throw new AssertionError("Bind synthetic event host", error);
        }
        doReturn(List.of(player)).when(callbacks).onlinePlayers();
        doReturn(true).when(callbacks).ownsEntity(player);
        var at = player.getLocation();
        doReturn(true).when(callbacks).owns(at.getWorld(), at.getBlockX() >> 4, at.getBlockZ() >> 4);
        verifyOtherEntityData(callbacks, player);
        verifyGenericProjectileData(callbacks, player, plugin);
        var types = List.of(EntityType.ARROW, EntityType.SPECTRAL_ARROW, EntityType.TRIDENT);
        for (int index = 0; index < types.size(); index++) {
            var type = types.get(index);
            var uuid = UUID.randomUUID();
            var owner = UUID.randomUUID();
            var mobType = type == EntityType.TRIDENT ? EntityType.DROWNED : EntityType.SKELETON;
            int id = Integer.MAX_VALUE - 10 - index, ownerId = id - 10;
            var launch = new AtomicReference<Entity>();
            var damage = new AtomicInteger();
            var hit = new AtomicInteger();
            var bow = listen(plugin, EntityShootBowEvent.class, event -> {
                if (uuid.equals(event.getProjectile().getUniqueId())) {
                    event.getProjectile().getPersistentDataContainer().set(ENTITY_TAG, PersistentDataType.STRING, "bow");
                }
            });
            var launched = listen(plugin, ProjectileLaunchEvent.class, event -> {
                var shot = event.getEntity();
                if (!uuid.equals(shot.getUniqueId())) return;
                check(shot.getType() == type, "Arrow launch entity type");
                verifyEntityDataContracts(shot);
                var data = shot.getPersistentDataContainer();
                if (type != EntityType.TRIDENT) {
                    check("bow".equals(data.get(ENTITY_TAG, PersistentDataType.STRING)), "Bow tag reaches launch");
                }
                data.set(ENTITY_TAG, PersistentDataType.STRING, "launch");
                var archer = (Entity) shot.getShooter();
                check(archer.getType() == mobType && owner.equals(archer.getUniqueId()), "Arrow launch archer");
                verifyEntityDataContracts(archer);
                archer.getPersistentDataContainer().set(ENTITY_TAG, PersistentDataType.STRING, "archer");
                launch.set(shot);
            });
            var damaged = listen(plugin, EntityDamageByEntityEvent.class, event -> {
                var shot = event.getDamager();
                if (!uuid.equals(shot.getUniqueId())) return;
                check(shot != launch.get() && shot.getType() == type, "Damage uses a new arrow wrapper");
                check("launch".equals(shot.getPersistentDataContainer().get(ENTITY_TAG, PersistentDataType.STRING)),
                    "Launch tag reaches damage");
                var archer = event.getDamageSource().getCausingEntity();
                check(owner.equals(archer.getUniqueId())
                    && "archer".equals(archer.getPersistentDataContainer().get(ENTITY_TAG, PersistentDataType.STRING)),
                    "Archer tag reaches damage");
                shot.getPersistentDataContainer().set(ENTITY_TAG, PersistentDataType.STRING, "damage");
                damage.incrementAndGet();
            });
            var collided = listen(plugin, ProjectileHitEvent.class, event -> {
                var shot = event.getEntity();
                if (!uuid.equals(shot.getUniqueId())) return;
                var data = shot.getPersistentDataContainer();
                check(shot != launch.get() && "damage".equals(data.get(ENTITY_TAG, PersistentDataType.STRING)),
                    "Arrow tag reaches hit");
                check(data.has(ENTITY_TAG, PersistentDataType.STRING), "Arrow tag is present");
                data.remove(ENTITY_TAG);
                check(!launch.get().getPersistentDataContainer().has(ENTITY_TAG), "Hit removes the launch tag");
                hit.incrementAndGet();
            });
            var arrow = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
            var attack = new FriendlyByteBuf(Unpooled.buffer());
            try {
                arrow.writeInt(id).writeUUID(uuid);
                arrow.writeDouble(at.getX()).writeDouble(at.getY()).writeDouble(at.getZ());
                arrow.writeDouble(0).writeDouble(0).writeDouble(1).writeFloat(0).writeFloat(0);
                arrow.writeInt(ownerId).writeUUID(owner).writeInt(0).writeByte(2);
                int ammo = switch (type) {
                    case SPECTRAL_ARROW -> 2;
                    case TRIDENT -> 4;
                    default -> 0;
                };
                arrow.writeDouble(2).writeByte(0).writeByte(ammo).writeInt(-1);
                writeMobSnapshot(arrow, owner, mobType, at, 20);
                check(ArrowEvents.dispatch(host, player, 130, arrow.array(), arrow.writerIndex()).startsWith("velocity ")
                    && launch.get() != null, "Arrow launch PDC callback for " + type);
                attack.writeFloat(2).writeFloat(0).writeInt(-1).writeByte(6).writeFloat(0);
                attack.writeBytes(arrow, 0, arrow.writerIndex());
                attack.writeCharSequence(type == EntityType.TRIDENT ? "trident" : "arrow", StandardCharsets.US_ASCII);
                check(LifeEvents.dispatch(host, player, 16, attack.array(), attack.writerIndex()).startsWith("damage ")
                    && damage.get() == 1, "Arrow damage PDC callback for " + type);
                arrow.writeInt(player.getEntityId());
                check("allow".equals(ArrowEvents.dispatch(host, player, 131, arrow.array(), arrow.writerIndex()))
                    && hit.get() == 1, "Arrow impact PDC callback for " + type);
            } finally {
                arrow.release();
                attack.release();
                for (var listener : List.of(bow, launched, damaged, collided)) HandlerList.unregisterAll(listener);
            }
        }
    }

    private static void writeMobSnapshot(FriendlyByteBuf buffer, UUID uuid, EntityType type,
                                         org.bukkit.Location at, float health) {
        var key = CraftNamespacedKey.toMinecraft(type.getKey());
        buffer.writeUUID(uuid);
        buffer.writeInt(BuiltInRegistries.ENTITY_TYPE.getId(BuiltInRegistries.ENTITY_TYPE.getValue(key)));
        buffer.writeDouble(at.getX()).writeDouble(at.getY()).writeDouble(at.getZ()).writeZero(32).writeFloat(health);
    }

    private static void verifyGenericProjectileData(LiveHost host, CraftPlayer player, Plugin plugin) {
        var uuid = UUID.randomUUID();
        var at = player.getLocation();
        var launch = new AtomicReference<Entity>();
        var hit = new AtomicInteger();
        var launched = listen(plugin, ProjectileLaunchEvent.class, event -> {
            var shot = event.getEntity();
            if (!uuid.equals(shot.getUniqueId())) return;
            verifyEntityDataContracts(shot);
            shot.getPersistentDataContainer().set(ENTITY_TAG, PersistentDataType.STRING, "snowball");
            launch.set(shot);
        });
        var collided = listen(plugin, ProjectileHitEvent.class, event -> {
            var shot = event.getEntity();
            if (!uuid.equals(shot.getUniqueId())) return;
            check(shot != launch.get() && "snowball".equals(shot.getPersistentDataContainer().get(ENTITY_TAG, PersistentDataType.STRING)),
                "Snowball launch tag reaches hit");
            hit.incrementAndGet();
        });
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            input.writeInt(Integer.MAX_VALUE - 200).writeUUID(uuid);
            input.writeDouble(at.getX()).writeDouble(at.getY()).writeDouble(at.getZ()).writeZero(32);
            int header = input.writerIndex();
            var snowball = new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.SNOWBALL);
            net.minecraft.world.item.ItemStack.STREAM_CODEC.encode(input, snowball);
            check(LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 55).startsWith("consume ")
                && launch.get() != null, "Snowball launch PDC callback");
            input.writerIndex(header).writeInt(1).writeByte(0).writeByte(2).writeUUID(player.getUniqueId());
            net.minecraft.world.item.ItemStack.STREAM_CODEC.encode(input, snowball);
            input.writeInt(player.getEntityId());
            check("allow".equals(LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 63))
                && hit.get() == 1, "Snowball hit PDC callback");
        } finally {
            input.release();
            HandlerList.unregisterAll(launched);
            HandlerList.unregisterAll(collided);
        }
    }

    private static void verifyOtherEntityData(LiveHost host, CraftPlayer player) {
        var at = player.getLocation();
        var world = at.getWorld();
        int id = Integer.MAX_VALUE - 100;
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        var stack = new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.STONE);
        try {
            writeEntityPosition(input, id, at);
            input.writeByte(1);
            verifyEntityDataContracts(CrystalEvents.read(host, world, input.nioBuffer(), true, false));

            writeEntityPosition(input, id, at);
            int positionEnd = input.writerIndex();
            input.writeZero(32);
            verifyEntityDataContracts(LightningEvents.read(host, world, input.nioBuffer(), true));
            input.writeInt(80).writeFloat(4).writeByte(0);
            verifyEntityDataContracts(TntEvents.portal(host, world, input.nioBuffer()));
            input.writerIndex(positionEnd).writeZero(32).writeByte(0)
                .writeInt(net.minecraft.world.level.block.Block.getId(net.minecraft.world.level.block.Blocks.POINTED_DRIPSTONE.defaultBlockState()))
                .writeInt(1);
            verifyEntityDataContracts(FallingEvents.read(host, world, input.nioBuffer(), null));
            verifyEntityDataContracts(FallingEvents.read(host, world, input.nioBuffer(), BlockPos.containing(at.getX(), at.getY(), at.getZ())));

            writeEntityPosition(input, id, at);
            input.writeZero(24).writeShort(0).writeBoolean(false).writeBoolean(false);
            net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(input, stack);
            verifyEntityDataContracts(new GroundItemView(input, world, false).view);
            for (boolean glow : new boolean[]{false, true}) {
                verifyEntityDataContracts(FrameEvents.snapshot(id, UUID.randomUUID(), at,
                    net.minecraft.core.Direction.NORTH, glow, 0, stack, true));
            }

            input.clear().writeByte(0);
            appendEntityPosition(input, id, at);
            input.writeZero(32);
            verifyEntityDataContracts(FangEvents.source(host, player, input).eventEntityDamager().getBukkitEntity());

            writeEntityPosition(input, id, at);
            input.writeZero(32).writeInt(-1).writeUUID(new UUID(0, 0)).writeByte(0).writeInt(1);
            verifyEntityDataContracts(FireballEvents.sourceIn(host, world, input).getDirectEntity().getBukkitEntity());

            input.clear().writeUUID(player.getUniqueId()).writeByte(0);
            appendEntityPosition(input, id, at);
            input.writeZero(32).writeInt(10).writeInt(1);
            net.minecraft.world.item.ItemStack.STREAM_CODEC.encode(input,
                new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.FIREWORK_ROCKET));
            verifyEntityDataContracts(RocketEvents.source(host, player, -1, input).getDirectEntity().getBukkitEntity());

            input.clear();
            writeMobSnapshot(input, UUID.randomUUID(), EntityType.ARMOR_STAND, at, 20);
            input.writeZero(8); // Fire ticks, appearance flags and disabled slots
            for (int slot = 0; slot < 6; slot++) net.minecraft.core.Rotations.STREAM_CODEC.encode(input, new net.minecraft.core.Rotations(0, 0, 0));
            input.writeZero(6); // Empty equipment stacks
            verifyEntityDataContracts(StandEvents.target(host, world, id, input));

            input.clear().writeInt(id);
            writeMobSnapshot(input, UUID.randomUUID(), EntityType.BEE, at, 10);
            verifyEntityDataContracts(BeeEvents.actor(host, world, input, "sting"));

            input.clear().writeByte(0).writeInt(id);
            writeMobSnapshot(input, UUID.randomUUID(), EntityType.OAK_BOAT, at, 0);
            verifyEntityDataContracts(BoatEvents.contact(host, input));

            input.clear().writeInt(id).writeUUID(UUID.randomUUID());
            input.writeInt(at.getBlockX()).writeInt(at.getBlockY()).writeInt(at.getBlockZ());
            verifyEntityDataContracts(KnotEvents.read(host, input, true));
        } finally {
            input.release();
        }
    }

    private static void writeEntityPosition(FriendlyByteBuf input, int id, org.bukkit.Location at) {
        input.clear();
        appendEntityPosition(input, id, at);
    }

    private static void appendEntityPosition(FriendlyByteBuf input, int id, org.bukkit.Location at) {
        input.writeInt(id).writeUUID(UUID.randomUUID());
        input.writeDouble(at.getX()).writeDouble(at.getY()).writeDouble(at.getZ());
    }

    private static void verifyEntityDataContracts(Entity entity) {
        var data = entity.getPersistentDataContainer();
        check(data != null && entity.getScoreboardTags() != null && entity.getMetadata(ENTITY_TAG.toString()) != null,
            "Non-null entity containers for " + entity.getClass().getSimpleName());
        var view = ((io.papermc.paper.persistence.PersistentDataViewHolder) entity).getPersistentDataContainer();
        var key = new NamespacedKey("canvas_probe", "round_trip");
        check(view != null && !data.has(key) && data.get(key, PersistentDataType.INTEGER) == null, "Empty entity PDC key");
        data.set(key, PersistentDataType.INTEGER, 42);
        check(view.has(key, PersistentDataType.INTEGER)
            && Integer.valueOf(42).equals(data.get(key, PersistentDataType.INTEGER)), "Entity PDC round trip");
        data.remove(key);
        check(!view.has(key), "PDC removal is visible through the read-only view");
    }

    private static void verifyConversionSpawn(LiveHost host, CraftPlayer player, Plugin plugin, EntityType original,
            EntityType converted, CreatureSpawnEvent.SpawnReason reason) {
        var observed = new CompletableFuture<Void>();
        var listener = listen(plugin, CreatureSpawnEvent.class, event -> {
            if (event.getSpawnReason() != reason || event.getEntityType() != converted) return;
            finish(observed, () -> {
                var entity = (Ageable) event.getEntity();
                check(entity.isAdult() && entity.getAge() == 0 && entity.canBreed() && !entity.getAgeLock(),
                    "Conversion spawn age and breeding defaults");
                entity.setBaby();
                check(!entity.isAdult() && entity.getAge() < 0, "Conversion spawn baby age");
                if (entity instanceof ZombieVillager zombie) check(zombie.isBaby(), "Infected villager is a baby");
                entity.setAdult();
                check(entity.isAdult() && entity.getAge() == 0, "Conversion spawn adult age");
                if (entity instanceof ZombieVillager zombie) {
                    check(!zombie.isBaby(), "Infected villager is an adult");
                    zombie.setBaby(true);
                    check(zombie.isBaby() && !zombie.isAdult(), "Zombie baby overload shares age");
                }
                entity.setAge(12);
                entity.setBreed(false);
                entity.setAgeLock(true);
                check(entity.isAdult() && entity.getAge() == 12 && !entity.canBreed() && entity.getAgeLock(),
                    "Conversion spawn age and breeding setters");
            });
        });
        var payload = new FriendlyByteBuf(Unpooled.buffer(ConversionEvents.LENGTH));
        try {
            var at = player.getLocation();
            int id = 1;
            for (var type : List.of(original, converted)) {
                payload.writeInt(id++);
                payload.writeUUID(UUID.randomUUID());
                payload.writeInt(BuiltInRegistries.ENTITY_TYPE.getId(
                    BuiltInRegistries.ENTITY_TYPE.getValue(CraftNamespacedKey.toMinecraft(type.getKey()))));
                payload.writeDouble(at.getX()).writeDouble(at.getY()).writeDouble(at.getZ());
                payload.writeDouble(0).writeDouble(0).writeDouble(0);
                payload.writeFloat(at.getYaw()).writeFloat(at.getPitch()).writeFloat(20);
            }
            byte[] bytes = new byte[payload.readableBytes()];
            payload.readBytes(bytes);
            check(ConversionEvents.dispatch(host, bytes, bytes.length, true, at.getWorld()).equals("allow")
                && observed.isDone(), "Conversion spawn dispatch");
            observed.join();
        } finally {
            payload.release();
            HandlerList.unregisterAll(listener);
        }
    }

    private static void verifyClassConversion(Server server, PluginDescriptionFile legacy) throws Exception {
        var modern = new PluginDescriptionFile(new StringReader("""
            name: CanvasComplianceProbe
            version: '1'
            main: CanvasApiComplianceProbe
            api-version: '1.21'
            """));
        String path = CanvasApiComplianceProbe.class.getSimpleName() + ".class";
        byte[] bytecode;
        try (var resource = CanvasApiComplianceProbe.class.getResourceAsStream(path)) {
            check(resource != null, "Missing class resource " + path);
            bytecode = resource.readAllBytes();
        }

        var logger = Bukkit.getLogger();
        var previousFilter = logger.getFilter();
        var failure = new AtomicReference<LogRecord>();
        logger.setFilter(record -> {
            if (record.getLevel().intValue() >= Level.SEVERE.intValue() || record.getThrown() != null) {
                failure.compareAndSet(null, record);
            }
            return previousFilter == null || previousFilter.isLoggable(record);
        });
        try {
            for (var description : List.of(modern, legacy)) {
                var converted = server.getUnsafe().processClass(description, path, bytecode);
                String api = description.getAPIVersion() == null ? "legacy" : description.getAPIVersion();
                var record = failure.get();
                if (record != null) {
                    throw new AssertionError("processClass for " + api + " logged " + record.getMessage(), record.getThrown());
                }
                check(converted != null && converted.length > 0, "processClass returned no bytes for " + api);
            }
        } finally {
            logger.setFilter(previousFilter);
        }
    }

    private static void verifyApi(CraftServer server, CraftPlayer player, CraftWorld world, Plugin plugin) throws Exception {
        global(server, plugin, () -> {
            verifyServer(server, world);
            verifyWorldSettings(world);
            verifyGameRules(world, plugin);
        });
        owned(player, plugin, () -> {
            verifyWorldHandles(world, player);
            verifyRecipes(server, world, player);
            verifyPlayer(server, player, plugin);
            verifyEventDispatch(server, world, player, plugin);
            verifyGameModeChange(player, plugin);
            verifyPlayerInventory(player);
        });
        verifySchedulers(server, player, plugin);
    }

    private static void verifyEventMask(LiveHost host, Plugin plugin) {
        if (host.symbols.find("rustolia_live_set_event_mask").isEmpty()) return;
        long tickEnd = 1L << 0;
        long blockFromTo = 1L << 10;
        long initial = host.syncEventMask();
        check((initial & (tickEnd | blockFromTo)) == 0, "Listener mask starts with both event bits clear");
        var tickListener = new Listener() {};
        var blockListener = new Listener() {};
        try {
            host.manager.registerEvent(ClientTickEndEvent.class, tickListener, EventPriority.NORMAL,
                (listener, event) -> {}, plugin);
            check(host.syncEventMask() == (initial | tickEnd), "Client tick registration sets only its event bit");
            var registration = new org.bukkit.plugin.RegisteredListener(blockListener,
                (listener, event) -> {}, EventPriority.NORMAL, plugin, false);
            BlockFromToEvent.getHandlerList().register(registration);
            check(host.syncEventMask() == (initial | tickEnd | blockFromTo), "Direct block registration sets its event bit");
            ClientTickEndEvent.getHandlerList().unregister(tickListener);
            check(host.syncEventMask() == (initial | blockFromTo), "Client tick unregistration clears only its event bit");
            BlockFromToEvent.getHandlerList().unregister(registration);
            check(host.syncEventMask() == initial, "Block unregistration restores the original mask");
        } finally {
            HandlerList.unregisterAll(tickListener);
            HandlerList.unregisterAll(blockListener);
            host.syncEventMask();
        }
    }

    private static void verifyEventFastPaths() throws ReflectiveOperationException {
        int checked = 0;
        for (var method : PaperExtraEvents.class.getDeclaredMethods()) {
            var parameters = method.getParameterTypes();
            if (!Modifier.isStatic(method.getModifiers()) || !Event.class.isAssignableFrom(method.getReturnType())
                    || parameters.length == 0 || parameters[0] != PluginManager.class) continue;
            var arguments = new Object[parameters.length];
            for (int i = 1; i < parameters.length; i++) {
                if (parameters[i].isPrimitive()) arguments[i] = Array.get(Array.newInstance(parameters[i], 1), 0);
            }
            // Null world/context values also detect accidental use of event
            // arguments or the plugin manager before the listener check.
            check(method.invoke(null, arguments) == null, "Empty handler list for " + method.getReturnType().getSimpleName());
            checked++;
        }
        check(checked == 77, "Expected 77 Bukkit/Paper handler-list fast paths, got " + checked);
    }

    private static void verifySchedulers(Server server, CraftPlayer player, Plugin plugin) throws Exception {
        var at = player.getLocation();
        var region = new CompletableFuture<Void>();
        server.getRegionScheduler().execute(plugin, at, () ->
            finish(region, () -> check(server.isOwnedByCurrentRegion(at), "Folia location scheduler ownership")));
        region.get(10, TimeUnit.SECONDS);
        var async = new CompletableFuture<Void>();
        server.getAsyncScheduler().runNow(plugin, task -> finish(async, () ->
            check(task.getOwningPlugin() == plugin && !server.isPrimaryThread(), "Folia async scheduler ownership")));
        async.get(10, TimeUnit.SECONDS);
    }

    private static void verifyRichChatComponent(LiveHost host, Server server, CraftPlayer player, Plugin plugin) throws Exception {
        var rgb = TextColor.color(CHAT_RGB);
        var rich = Component.text(CHAT_OUTPUT, rgb, TextDecoration.BOLD)
            .hoverEvent(HoverEvent.showText(Component.text(CHAT_HOVER, NamedTextColor.GOLD)))
            .clickEvent(ClickEvent.suggestCommand(CHAT_SUGGESTION))
            .append(Component.text(" badge", NamedTextColor.GOLD, TextDecoration.ITALIC));
        var name = Component.text(player.getName(), rgb);
        var legacyName = "§x§F§F§5§5§A§A" + player.getName();
        var previousName = player.displayName();
        var bridgeMessages = new ArrayList<Component>();
        var bridge = server.createCommandSender(bridgeMessages::add);
        var asyncChat = new java.util.concurrent.atomic.AtomicInteger();
        var syncChat = new java.util.concurrent.atomic.AtomicInteger();
        var custom = listen(plugin, AsyncChatEvent.class, event -> {
            if (event.getPlayer() != player) return;
            check(event.viewers().containsAll(List.of(player, server.getConsoleSender())), "Initial chat viewers include the console");
            if (event.message().equals(Component.text(CHAT_INPUT))) {
                asyncChat.incrementAndGet();
                event.message(rich);
                return;
            }
            if (!event.message().equals(Component.text("custom rich chat"))) return;
            event.viewers().add(bridge);
            event.renderer((source, displayName, message, viewer) -> viewer == player ? rich : displayName.append(rich));
        });
        var legacy = listen(plugin, PlayerChatEvent.class, event -> syncChat.incrementAndGet());
        var modern = listen(plugin, ChatEvent.class, event -> syncChat.incrementAndGet());
        try {
            owned(player, plugin, () -> player.setDisplayName(legacyName));
            check(player.displayName().equals(name)
                && player.getDisplayName().regionMatches(true, 0, legacyName, 0, legacyName.length()),
                "Spigot hex display name round trip");

            // The TCP chat response requires the native NBT bridge. Exercise the same Java
            // dispatch path directly so this check also runs against older host libraries.
            var deliveries = host.commands.chat(player, CHAT_INPUT);
            check(asyncChat.get() == 1 && syncChat.get() == 0, "Chat dispatches only async listeners");
            var expected = Component.translatable("chat.type.text", name, rich);
            verifyChatDelivery(deliveries, player, expected, "<" + player.getName() + "> " + CHAT_OUTPUT + " badge");

            verifyChatDelivery(ChatEvents.dispatch(host, player, "custom rich chat"), player, rich, CHAT_OUTPUT + " badge");
            check(bridgeMessages.equals(List.of(name.append(rich))), "Viewer-specific chat reaches an added non-player audience");

            var segment = "a".repeat(50_000);
            var oversized = Component.text(segment, rgb)
                .append(Component.text(segment, NamedTextColor.GOLD))
                .append(Component.text(segment, rgb))
                .append(Component.text(segment, NamedTextColor.GOLD));
            check(new ChatEvents.Delivery(player.getEntityId(), oversized).encoded().equals(segment.repeat(4)),
                "Chat beyond the NBT buffer falls back to plain text");
        } finally {
            HandlerList.unregisterAll(modern);
            HandlerList.unregisterAll(legacy);
            HandlerList.unregisterAll(custom);
            owned(player, plugin, () -> player.displayName(previousName));
        }

        global(server, plugin, () -> {
            server.spigot().broadcast(spigotMessage(SPIGOT_BROADCAST));
            server.spigot().broadcast(spigotMessage(SPIGOT_VARARGS_BROADCAST), new TextComponent("!"));
        });
    }

    private static void verifyChatDelivery(List<ChatEvents.Delivery> deliveries, Player player, Component expected,
            String plainText) {
        check(deliveries.size() == 1 && deliveries.getFirst().recipient() == player.getEntityId(), "Chat delivery recipient");
        var delivery = deliveries.getFirst();
        check(delivery.component().equals(expected), "Rendered chat component retains its full style");
        var encoded = delivery.encoded();
        check(encoded.startsWith("\0nbt:"), "Rich chat wire marker");
        var data = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(Base64.getDecoder().decode(encoded.substring(5))),
            CraftRegistry.getMinecraftRegistry());
        try {
            var decoded = ComponentSerialization.TRUSTED_STREAM_CODEC.decode(data);
            check(!data.isReadable() && PaperAdventure.asAdventure(decoded).equals(expected), "Lossless chat NBT round trip");
            check(decoded.getString().equals(plainText), "Decoded chat plain-text rendering");
        } finally {
            data.release();
        }
    }

    private static TextComponent spigotMessage(String text) {
        var message = new TextComponent(text);
        message.setColor(net.md_5.bungee.api.ChatColor.of("#FF55AA"));
        message.setHoverEvent(new net.md_5.bungee.api.chat.HoverEvent(net.md_5.bungee.api.chat.HoverEvent.Action.SHOW_TEXT,
            new net.md_5.bungee.api.chat.hover.content.Text(CHAT_HOVER)));
        message.setClickEvent(new net.md_5.bungee.api.chat.ClickEvent(net.md_5.bungee.api.chat.ClickEvent.Action.SUGGEST_COMMAND,
            CHAT_SUGGESTION));
        return message;
    }

    private static Listener registerSuggestionCheck(Player player, Plugin plugin) {
        return listen(plugin, AsyncPlayerSendSuggestionsEvent.class, event -> {
            if (event.getPlayer() == player && event.getBuffer().equals(COMPLETION_INPUT)) {
                var range = event.getSuggestions().getRange();
                event.setSuggestions(new Suggestions(range, List.of(new Suggestion(range, "suggestion_verified"))));
            }
        });
    }

    private static void runClient(int port) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, PLAYER, null);
            client.next(ClientboundLoginPacket.class);
            while (true) {
                if (client.receivePlayPacket() instanceof ClientboundPlayerPositionPacket position) {
                    client.accept(position);
                    break;
                }
            }
            var input = new DataInputStream(System.in);
            if (input.read() < 0) return;
            var target = new BlockPos(input.readInt(), input.readInt(), input.readInt());
            var hit = new BlockHitResult(Vec3.atBottomCenterOf(target), Direction.UP, target.below(), false);
            client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 1));
            if (input.read() < 0) return;
            boolean receivedLook = false;
            boolean receivedBroadcast = false;
            boolean receivedVarargsBroadcast = false;
            boolean receivedSuggestions = false;
            boolean receivedTps = false;
            boolean receivedProfiler = false;
            client.send(client.server, new ServerboundCommandSuggestionPacket(123, COMPLETION_INPUT));
            client.send(client.server, new ServerboundChatCommandPacket("tps"));
            client.send(client.server, new ServerboundChatCommandPacket("canvas:profiler report"));
            while (!receivedSuggestions || !receivedBroadcast || !receivedVarargsBroadcast || !receivedTps || !receivedProfiler) {
                var packet = client.receivePlayPacket();
                if (packet instanceof ClientboundPlayerLookAtPacket look) {
                    receivedLook |= look.getFromAnchor() == net.minecraft.commands.arguments.EntityAnchorArgument.Anchor.FEET;
                }
                if (packet instanceof ClientboundSystemChatPacket chat) {
                    var message = chat.content();
                    if (message.getString().equals(SPIGOT_BROADCAST)) {
                        verifySpigotMessage(message, SPIGOT_BROADCAST);
                        receivedBroadcast = true;
                    } else if (message.getString().equals(SPIGOT_VARARGS_BROADCAST + "!")) {
                        verifySpigotMessage(message, SPIGOT_VARARGS_BROADCAST);
                        receivedVarargsBroadcast = true;
                    } else if (message.getString().startsWith("Server Health Report\n")
                            || message.getString().equals("Rustolia health snapshot unavailable")) {
                        receivedTps = true;
                    } else if (message.getString().startsWith("Rustolia Profiler\n")) {
                        receivedProfiler = true;
                    }
                }
                if (packet instanceof ClientboundCommandSuggestionsPacket reply && reply.id() == 123) {
                    check(reply.suggestions().stream().map(entry -> entry.text()).toList().equals(List.of("suggestion_verified")),
                        "Suggestions listener changed the packet sent to the client");
                    receivedSuggestions = true;
                }
            }
            check(receivedLook, "Player lookAt packet");
        }
    }

    private static void verifySpigotMessage(net.minecraft.network.chat.Component message, String text) {
        var style = message.visit((format, part) -> part.equals(text) ? Optional.of(format) : Optional.empty(),
            net.minecraft.network.chat.Style.EMPTY).orElseThrow();
        check(style.getColor() != null && style.getColor().getValue() == CHAT_RGB, "Spigot broadcast hex color");
        check(style.getHoverEvent() instanceof net.minecraft.network.chat.HoverEvent.ShowText hover
            && hover.value().getString().equals(CHAT_HOVER), "Spigot broadcast hover event");
        check(style.getClickEvent() instanceof net.minecraft.network.chat.ClickEvent.SuggestCommand click
            && click.command().equals(CHAT_SUGGESTION), "Spigot broadcast click event");
    }

    private static void verifyRegistries() throws ReflectiveOperationException {
        var access = RegistryAccess.registryAccess();
        var failures = new ArrayList<String>();
        int registries = 0;
        int keys = 0;
        for (var field : Registry.class.getFields()) {
            if (field.getType() != Registry.class || !Modifier.isStatic(field.getModifiers())
                    || !Modifier.isFinal(field.getModifiers())) continue;
            registries++;
            if (field.get(null) == null) failures.add("Registry." + field.getName());
        }
        for (var field : RegistryKey.class.getFields()) {
            if (field.getType() != RegistryKey.class || !Modifier.isStatic(field.getModifiers())
                    || !Modifier.isFinal(field.getModifiers())) continue;
            keys++;
            try {
                if (registry(access, (RegistryKey<?>) field.get(null)) == null) {
                    failures.add("RegistryKey." + field.getName());
                }
            } catch (RuntimeException error) {
                failures.add("RegistryKey." + field.getName() + " (" + error + ")");
            }
        }
        check(registries > 0 && keys > 0, "Registry inventory must contain both Bukkit fields and Paper keys");
        check(failures.isEmpty(), "Unresolved registries " + failures);
        Bootstrap.realStdoutPrintln("Canvas registries resolved: " + registries + " Bukkit fields and " + keys + " Paper keys");
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    private static Registry<?> registry(RegistryAccess access, RegistryKey<?> key) {
        return access.getRegistry((RegistryKey) key);
    }

    private static void verifyServer(CraftServer server, CraftWorld world) {
        var config = server.spigot();
        check(config.getConfig() == config.getSpigotConfig(), "Legacy Spigot config alias");
        check(config.getBukkitConfig() != null && config.getPaperConfig() != null, "Bukkit and Paper YAML");
        check(server.createBlockData(Material.STONE).getMaterial() == Material.STONE, "Block data factory");
        var map = server.createMap(world);
        check(map.getWorld() == world && server.getMap(map.getId()) == map, "Map lookup and world");
        check(server.createMerchant(Component.text("Compliance merchant")).getRecipes().isEmpty(), "Merchant factory");
        check(server.getServicesManager() != null, "Services manager");
        check(server.getItemFactory() != null, "Item factory");
        check(server.getUnsafe() != null, "Unsafe values");
        check(server.getHelpMap() != null, "Help map");
        check(server.getDatapackManager() != null, "Datapack manager");
        check(server.getStructureManager() != null, "Structure manager");
        check(server.getEntityFactory() != null, "Entity factory");
        check(server.getMobGoals() != null, "Mob goals");
        check(server.getPotionBrewer() != null, "Potion brewer");
        check(server.getServerIcon() != null, "Server icon");
        check(server.getMinecraftVersion().equals(SharedConstants.getCurrentVersion().name()), "Minecraft version");
        check(server.getUpdateFolderFile().toPath().getParent().equals(server.getPluginsFolder().toPath()), "Update folder");
        check(server.getLevelDirectory().equals(server.getWorldContainer().toPath()), "Level directory");
        var oldMode = server.getDefaultGameMode();
        try {
            server.setDefaultGameMode(GameMode.ADVENTURE);
            check(server.getDefaultGameMode() == GameMode.ADVENTURE, "Default game mode round trip");
        } finally {
            server.setDefaultGameMode(oldMode);
        }
        server.reloadPermissions();
        server.savePlayers();
        server.updateResources();
        verifyCommand(server);
    }

    private static void verifyCommand(Server server) {
        var messages = new ArrayList<Component>();
        var sender = server.createCommandSender(messages::add);
        var command = new Command("canvascompliance") {
            @Override public boolean execute(CommandSender actor, String label, String[] args) {
                check(actor == sender && args.length == 1, "Custom command sender and argument");
                actor.sendMessage(Component.text(args[0]));
                return true;
            }
        };
        var map = server.getCommandMap();
        check(map.register("canvas_probe", command), "Register custom command");
        try {
            check(server.dispatchCommand(sender, "/canvascompliance pass"), "Dispatch through CommandBridge");
            check(messages.equals(List.of(Component.text("pass"))), "Custom command sender output");
        } finally {
            command.unregister(map);
            map.getKnownCommands().values().removeIf(value -> value == command);
        }
    }

    private static void verifyRecipes(Server server, World world, Player player) {
        var output = ItemStack.of(Material.DIAMOND);
        var recipe = new ShapelessRecipe(RECIPE, output).addIngredient(Material.BEDROCK);
        try {
            check(server.addRecipe(recipe), "Add recipe");
            check(server.hasRecipe(RECIPE) && server.getRecipe(RECIPE) == recipe, "Look up added recipe");
            check(server.getRecipesFor(output).stream()
                .anyMatch(match -> match instanceof Keyed keyed && keyed.getKey().equals(RECIPE)),
                "Recipe lookup by result");
            var matrix = new ItemStack[9];
            matrix[0] = ItemStack.of(Material.BEDROCK);
            check(server.getCraftingRecipe(matrix, world) instanceof ShapelessRecipe, "Look up recipe from matrix");
            check(output.equals(server.craftItem(matrix, world)), "Craft item");
            check(output.equals(server.craftItemResult(matrix, world, player).getResult()), "Craft item for player");
            check(server.removeRecipe(RECIPE) && !server.hasRecipe(RECIPE), "Remove recipe");
            check(server.addRecipes(List.of(recipe)), "Add a batch of recipes");
            check(server.removeRecipes(List.of(RECIPE)), "Remove a batch of recipes");
            check(server.addRecipe(recipe), "Re-add recipe before reset");
        } finally {
            server.resetRecipes();
        }
        check(!server.hasRecipe(RECIPE), "Custom recipe cleared by vanilla reset");
    }

    private static void verifyWorldSettings(CraftWorld world) {
        int limit = world.getSpawnLimit(SpawnCategory.MONSTER);
        boolean hardcore = world.isHardcore();
        boolean monsters = world.getAllowMonsters();
        boolean animals = world.getAllowAnimals();
        var border = world.getWorldBorder();
        int warning = border.getWarningTimeTicks();
        try {
            world.setSpawnLimit(SpawnCategory.MONSTER, 13);
            check(world.getSpawnLimit(SpawnCategory.MONSTER) == 13, "World monster spawn limit");
            world.setHardcore(!hardcore);
            check(world.isHardcore() != hardcore, "World hardcore round trip");
            world.setSpawnFlags(!monsters, !animals);
            check(world.getAllowMonsters() != monsters && world.getAllowAnimals() != animals, "World spawn flags");
            border.setWarningTime(3);
            check(border.getWarningTimeTicks() == 60, "World border warning time");
            check(border.isInside(world.getSpawnLocation()), "Spawn must be inside its world border");
        } finally {
            world.setSpawnLimit(SpawnCategory.MONSTER, limit);
            world.setHardcore(hardcore);
            world.setSpawnFlags(monsters, animals);
            border.setWarningTimeTicks(warning);
        }
    }

    private static void verifyGameRules(CraftWorld world, Plugin plugin) {
        var observed = new ArrayList<WorldGameRuleChangeEvent>();
        var registration = listen(plugin, WorldGameRuleChangeEvent.class, event -> {
            if (event.getGameRule() != GameRules.RESPAWN_RADIUS) return;
            observed.add(event);
            if (event.getValue().equals("11")) event.setValue("12");
            if (event.getValue().equals("13")) event.setCancelled(true);
        });
        int previous = world.getGameRuleValue(GameRules.RESPAWN_RADIUS);
        try {
            if (previous == 11 || previous == 12 || previous == 13) world.setGameRule(GameRules.RESPAWN_RADIUS, 10);
            observed.clear();
            check(world.setGameRule(GameRules.RESPAWN_RADIUS, 11), "Set typed game rule");
            check(world.getGameRuleValue(GameRules.RESPAWN_RADIUS) == 12, "Game-rule listener rewrite");
            check(!world.setGameRuleValue(GameRules.RESPAWN_RADIUS.getKey().asString(), "13"), "Cancelled legacy game-rule write");
            check(world.getGameRuleValue(GameRules.RESPAWN_RADIUS) == 12, "Cancelled rule must retain previous value");
            check(observed.size() == 2 && observed.stream()
                .allMatch(event -> event.getWorld() == world && event.getCommandSender() == null), "API game-rule event context");
        } finally {
            HandlerList.unregisterAll(registration);
            world.setGameRule(GameRules.RESPAWN_RADIUS, previous);
        }
    }

    private static void verifyWorldHandles(CraftWorld world, CraftPlayer player) {
        var at = player.getLocation();
        var chunk = (CraftChunk) at.getChunk();
        var block = (CraftBlock) world.getBlockAt(at.getBlockX(), at.getBlockY() - 1, at.getBlockZ());
        var level = world.getHandle();
        var pos = new BlockPos(block.getX(), block.getY(), block.getZ());
        check(chunk.getWorld() == world && block.getWorld() == world && level.getWorld() == world, "Craft handle world identity");
        check(level.getCraftServer() == player.getServer() && level.getChunkSource().getLevel() == level, "NMS world identity");
        check(chunk.isLoaded() && world.refreshChunk(chunk.getX(), chunk.getZ()), "Loaded CraftChunk refresh");
        check(world.isChunkInUse(chunk.getX(), chunk.getZ()), "Connected player uses spawn chunk");
        check(level.getBlockStateIfLoaded(pos).equals(level.getBlockState(pos)), "Hardened block read");
        check(level.getChunkSource().getChunkNow(chunk.getX(), chunk.getZ()) != null, "Hardened chunk read");
        check(level.getMinY() == world.getMinHeight() && level.getMaxY() + 1 == world.getMaxHeight(), "Level build height");
        var regionizer = world.getRegionizer();
        var region = regionizer.getRegionAtSynchronised(chunk.getX(), chunk.getZ());
        check(regionizer.getWorld() == world && region != null && region.getTickData().getWorld() == world,
            "Canvas region and tick data");
        check(Bukkit.isOwnedByCurrentRegion(at) && !Bukkit.isGlobalTickThread(), "Folia entity region ownership");
    }

    private static void verifyPlayer(Server server, CraftPlayer player, Plugin plugin) {
        check(player.getHandle().getBukkitEntity() == player && player.getHealth() > 0, "CraftPlayer living handle");
        player.setHealthScale(37);
        check(player.isHealthScaled() && player.getHealthScale() == 37, "Player health scale");
        player.setHealthScaled(false);
        var chunk = player.getLocation().getChunk();
        check(player.getSentChunks().contains(chunk) && player.getSentChunkKeys().contains(chunk.getChunkKey())
            && player.isChunkSent(chunk), "Player sent chunks and keys");
        var at = player.getLocation();
        player.lookAt(at.getX() + 5, at.getY(), at.getZ(), LookAnchor.FEET);
        check(Math.abs(Mth.wrapDegrees(player.getYaw()) + 90.0F) < 0.01F, "Player lookAt yaw");
        player.setSneaking(true);
        check(player.isSneaking(), "Player sneaking");
        player.setSneaking(false);
        player.setSprinting(true);
        check(player.isSprinting(), "Player sprinting");
        player.setSprinting(false);
        player.resetIdleDuration();
        check(player.getIdleDuration().compareTo(Duration.ofSeconds(1)) < 0, "Player idle duration reset");
        player.setFlyingFallDamage(TriState.TRUE);
        check(player.hasFlyingFallDamage() == TriState.TRUE, "Flying fall damage");
        player.setFlyingFallDamage(TriState.NOT_SET);
        player.setHasSeenWinScreen(false);
        player.showWinScreen();
        check(player.hasSeenWinScreen(), "Player win screen");
        verifyMenus(player);
        var key = Key.key("canvas_probe", "allied");
        var cow = (Cow) player.getWorld().spawnEntity(at, EntityType.COW);
        try {
            player.addAdditionalAlliedRule(key, entity -> entity == cow);
            check(player.getAdditionalAlliedRules().containsKey(key) && player.isAlliedTo(cow), "Additional allied rule");
            player.removeAdditionalAlliedRule(key);
            check(!player.isAlliedTo(cow), "Remove allied rule");
            var drops = cow.getEquipment();
            drops.setHelmetDropChance(0.6F);
            check(drops.getDropChance(EquipmentSlot.HEAD) == 0.6F, "Living entity equipment drop chance");
            var listener = listen(plugin, EntityPathfindEvent.class, event -> event.setCancelled(true));
            try {
                var event = PaperExtraEvents.entityPathfind(server.getPluginManager(), cow, at, player);
                check(event != null && event.isCancelled(), "Pathfinding event cancellation");
            } finally {
                HandlerList.unregisterAll(listener);
            }
        } finally {
            player.removeAdditionalAlliedRule(key);
            cow.remove();
        }
        check(player.createSnapshot().getEntityType() == player.getType(), "Player snapshot entity type");
        check(player.asHoverEvent().value().id().equals(player.getUniqueId()), "Hover event UUID");
        var head = ObjectContents.playerHead();
        player.applySkinToPlayerHeadContents(head);
        check(player.getUniqueId().equals(head.build().id()), "Player head skin identity");
        var offlineId = UUID.fromString("d4b23681-3570-44d6-bd1e-7e3c408ddc57");
        var offline = server.getOfflinePlayer(offlineId);
        check(offline.getUniqueId().equals(offlineId) && !offline.isOnline(), "OfflinePlayer directory identity");
        var offlineHead = ObjectContents.playerHead();
        offline.applySkinToPlayerHeadContents(offlineHead);
        check(offlineId.equals(offlineHead.build().id()), "OfflinePlayer head skin identity");

        var equipment = player.getEquipment();
        var helmet = ItemStack.of(Material.IRON_HELMET);
        equipment.setHelmet(helmet);
        check(helmet.equals(equipment.getItem(EquipmentSlot.HEAD)), "Equipment slot round trip");
        equipment.setHelmet(null);
    }

    private static void verifyGameModeChange(CraftPlayer player, Plugin plugin) {
        var previous = player.getGameMode();
        var requested = previous == GameMode.CREATIVE ? GameMode.SURVIVAL : GameMode.CREATIVE;
        var calls = new AtomicInteger();
        var listener = listen(plugin, PlayerGameModeChangeEvent.class, event -> {
            if (event.getPlayer() == player && event.getNewGameMode() == requested
                    && event.getCause() == PlayerGameModeChangeEvent.Cause.PLUGIN && calls.incrementAndGet() == 1) {
                event.setCancelled(true);
            }
        });
        try {
            player.setGameMode(requested);
            check(calls.get() == 1 && player.getGameMode() == previous, "Game mode event cancels inside the setter");
            player.setGameMode(requested);
            check(calls.get() == 2 && player.getGameMode() == requested, "Game mode setter publishes before returning");
        } finally {
            HandlerList.unregisterAll(listener);
            player.setGameMode(previous);
        }
    }

    @SuppressWarnings("deprecation")
    private static void verifyPlayerInventory(CraftPlayer player) {
        var inventory = player.getInventory();
        var equipment = player.getEquipment();
        var air = ItemStack.of(Material.AIR);
        var diamond = ItemStack.of(Material.DIAMOND, 2);
        var sticks = ItemStack.of(Material.STICK, 3);
        inventory.clear();
        for (var slot : List.of(EquipmentSlot.HAND, EquipmentSlot.OFF_HAND, EquipmentSlot.BODY, EquipmentSlot.SADDLE)) {
            check(air.equals(inventory.getItem(slot)) && air.equals(equipment.getItem(slot)), "Empty " + slot + " returns AIR");
        }
        check(air.equals(inventory.getItemInMainHand()) && air.equals(equipment.getItemInMainHand())
            && air.equals(inventory.getItemInOffHand()) && air.equals(equipment.getItemInOffHand())
            && inventory.getItem(inventory.getHeldItemSlot()) == null, "Empty named hands and indexed slot");

        var limit = inventory.getMaxStackSize();
        inventory.setMaxStackSize(16);
        expectThrows(IllegalArgumentException.class, () -> inventory.setMaxStackSize(-2));
        check(inventory.getMaxStackSize() == 16, "Negative maximum stack size preserves previous limit");
        inventory.setMaxStackSize(limit);
        expectThrows(ArrayIndexOutOfBoundsException.class, () -> inventory.setItem(-1, sticks));
        expectThrows(ArrayIndexOutOfBoundsException.class, () -> inventory.setItem(inventory.getSize(), sticks));

        check(inventory.addItem(sticks).isEmpty() && sticks.equals(inventory.getItem(0)), "addItem on an empty inventory");
        inventory.clear(0);
        inventory.setItem(1, ItemStack.of(Material.DIAMOND, 61));
        inventory.setItem(2, ItemStack.of(Material.STICK, 62));
        inventory.setItemInOffHand(diamond);
        check(inventory.addItem(ItemStack.of(Material.DIAMOND, 5), ItemStack.of(Material.STICK, 2)).isEmpty()
            && diamond.equals(inventory.getItem(0)) && ItemStack.of(Material.DIAMOND, 64).equals(inventory.getItem(1))
            && ItemStack.of(Material.STICK, 64).equals(inventory.getItem(2)) && diamond.equals(inventory.getItemInOffHand()),
            "addItem merges partial stacks and uses free storage");

        var iterator = inventory.iterator(1);
        expectThrows(IllegalStateException.class, () -> iterator.set(sticks));
        iterator.next();
        iterator.set(sticks);
        check(sticks.equals(inventory.getItem(1)), "Iterator set after next");
        iterator.previous();
        iterator.set(diamond);
        check(diamond.equals(inventory.getItem(1)), "Iterator set after previous");

        inventory.clear();
        for (int write = 0; write < 36; write++) inventory.setItem(1, null);
        for (int amount = 1; amount <= 36; amount++) inventory.setItem(1, ItemStack.of(Material.STICK, amount));
        check(ItemStack.of(Material.STICK, 36).equals(inventory.getItem(1)), "Repeated writes to one inventory slot");
        for (int slot = 0; slot < 36; slot++) inventory.setItem(slot, sticks);
        check(Arrays.stream(inventory.getStorageContents()).allMatch(sticks::equals), "Repeated indexed writes fill storage");
        inventory.setItem(41, diamond);
        inventory.setItem(42, sticks);
        check(diamond.equals(inventory.getItem(41)) && sticks.equals(inventory.getItem(42))
            && Arrays.equals(inventory.getExtraContents(), new ItemStack[] {null, diamond, sticks}),
            "Indexed writes to body and saddle");
        var extra = new ItemStack[] {sticks, sticks, diamond};
        inventory.setExtraContents(extra);
        check(Arrays.equals(inventory.getExtraContents(), extra) && sticks.equals(inventory.getItem(EquipmentSlot.BODY))
            && diamond.equals(equipment.getItem(EquipmentSlot.SADDLE)), "Replace all extra slots");

        var contents = new ItemStack[inventory.getSize()];
        contents[1] = sticks;
        contents[35] = diamond;
        contents[40] = sticks;
        inventory.setContents(contents);
        check(Arrays.equals(inventory.getContents(), contents), "Full inventory replacement");
        inventory.setContents(new ItemStack[] {null, diamond, sticks});
        Arrays.fill(contents, null);
        contents[1] = diamond;
        contents[2] = sticks;
        check(Arrays.equals(inventory.getContents(), contents), "Short inventory replacement clears trailing slots");
        inventory.setExtraContents(extra);
        inventory.setContents(new ItemStack[0]);
        check(Arrays.stream(inventory.getContents()).allMatch(item -> item == null), "Empty replacement clears all slots");

        var armor = new ItemStack[] {ItemStack.of(Material.IRON_BOOTS), ItemStack.of(Material.IRON_LEGGINGS),
            ItemStack.of(Material.IRON_CHESTPLATE), ItemStack.of(Material.IRON_HELMET)};
        var armorSlots = List.of(EquipmentSlot.FEET, EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD);
        for (boolean silent : new boolean[] {false, true}) {
            equipment.setBoots(armor[0], silent);
            equipment.setLeggings(armor[1], silent);
            equipment.setChestplate(armor[2], silent);
            equipment.setHelmet(armor[3], silent);
            check(Arrays.equals(inventory.getArmorContents(), armor), "Named armor setters with silent=" + silent);
            inventory.clear();
            for (int index = 0; index < armor.length; index++) equipment.setItem(armorSlots.get(index), armor[index], silent);
            check(Arrays.equals(inventory.getArmorContents(), armor), "Slot armor setter with silent=" + silent);
            inventory.clear();
        }

        check(equipment.getItemInHandDropChance() == 1.0F && equipment.getItemInMainHandDropChance() == 1.0F
            && equipment.getItemInOffHandDropChance() == 1.0F && equipment.getBootsDropChance() == 1.0F
            && equipment.getLeggingsDropChance() == 1.0F && equipment.getChestplateDropChance() == 1.0F
            && equipment.getHelmetDropChance() == 1.0F, "Named player equipment drop chances");
        expectThrows(UnsupportedOperationException.class, () -> equipment.setItemInMainHandDropChance(0.25F));
        for (var slot : EquipmentSlot.values()) {
            check(equipment.getDropChance(slot) == 1.0F, "Default player drop chance for " + slot);
            expectThrows(UnsupportedOperationException.class, () -> equipment.setDropChance(slot, 0.25F));
            check(equipment.getDropChance(slot) == 1.0F, "Rejected drop chance write for " + slot);
        }

        inventory.setExtraContents(extra);
        inventory.setArmorContents(armor);
        inventory.setItem(0, sticks);
        inventory.clear();
        check(Arrays.stream(inventory.getContents()).allMatch(item -> item == null), "clear removes storage, armor and extras");
    }

    private static void verifyBlockPlacement(CraftPlayer player, Plugin plugin, DataOutputStream client) throws Exception {
        var at = player.getLocation();
        int x = at.getBlockX() + ((at.getBlockX() & 15) == 15 ? -1 : 1);
        var target = at.getWorld().getBlockAt(x, at.getBlockY(), at.getBlockZ());
        var support = target.getRelative(org.bukkit.block.BlockFace.DOWN);
        var placed = new CompletableFuture<Void>();
        var listener = listen(plugin, BlockPlaceEvent.class, event -> {
            if (event.getPlayer() != player || !target.equals(event.getBlockPlaced())) return;
            finish(placed, () -> {
                var replaced = event.getBlockReplacedState();
                check(replaced.getType() == Material.AIR && replaced.isPlaced()
                    && replaced.getWorld() == target.getWorld() && replaced.getBlock().equals(target),
                    "BlockPlaceEvent replaced state retains the placed block and world");
            });
        });
        try {
            owned(player, plugin, () -> {
                support.setType(Material.STONE, true);
                check(support.getType() == Material.STONE, "Explicit physics block write");
                target.setType(Material.STONE);
                check(target.getType() == Material.STONE, "Default physics block write");
                target.setType(Material.ENDER_CHEST, false);
                check(target.getType() == Material.ENDER_CHEST, "Ender chest write without physics");
                target.setType(Material.AIR, false);
                player.getInventory().setItemInMainHand(ItemStack.of(Material.STONE));
            });
            client.write(1);
            client.writeInt(target.getX());
            client.writeInt(target.getY());
            client.writeInt(target.getZ());
            client.flush();
            placed.get(15, TimeUnit.SECONDS);
            owned(player, plugin, () -> check(target.getType() == Material.STONE, "Client placement committed"));
            client.write(1);
            client.flush();
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static void expectThrows(Class<? extends RuntimeException> type, Runnable action) {
        try {
            action.run();
        } catch (RuntimeException error) {
            if (type.isInstance(error)) return;
            throw error;
        }
        throw new AssertionError("Expected " + type.getSimpleName());
    }

    private static void verifyMenus(CraftPlayer player) {
        var at = player.getLocation();
        List<Supplier<InventoryView>> menus = List.of(
            () -> player.openWorkbench(at, true), () -> player.openAnvil(at, true),
            () -> player.openEnchanting(at, true), () -> player.openGrindstone(at, true),
            () -> player.openLoom(at, true), () -> player.openCartographyTable(at, true),
            () -> player.openSmithingTable(at, true), () -> player.openStonecutter(at, true));
        for (var open : menus) {
            var view = open.get();
            check(view != null && view.getPlayer() == player, "Open utility menu");
            player.closeInventory();
        }
        var cursor = ItemStack.of(Material.EMERALD);
        player.setItemOnCursor(cursor);
        check(cursor.equals(player.getItemOnCursor()), "Cursor stack round trip");
        player.setItemOnCursor(null);
    }

    private static void verifyEventDispatch(Server server, World world, Player player, Plugin plugin) {
        var manager = server.getPluginManager();
        var block = world.getBlockAt(player.getLocation());
        check(PaperExtraEvents.blockBreakProgressUpdate(manager, block, 0.5F, player) == null,
            "Event helper skips an empty handler list");
        var blocks = new AtomicInteger();
        var blockListener = listen(plugin, BlockBreakProgressUpdateEvent.class, event -> {
            if (event.getBlock().equals(block)) blocks.incrementAndGet();
        });
        var completions = new AtomicInteger();
        var commandListener = listen(plugin, AsyncPlayerSendSuggestionsEvent.class, event -> {
            if (event.getPlayer() == player) {
                completions.incrementAndGet();
                event.setCancelled(true);
            }
        });
        var resultListener = listen(plugin, PrepareInventoryResultEvent.class,
            event -> event.setResult(ItemStack.of(Material.EMERALD)));
        try {
            check(PaperExtraEvents.blockBreakProgressUpdate(manager, block, 0.5F, player) != null
                && blocks.get() == 1, "Block-break progress event reached a plugin listener");
            var range = StringRange.between(1, 4);
            var suggestions = new Suggestions(range, List.of(new Suggestion(range, "probe")));
            var event = PaperExtraEvents.playerSuggestions(manager, player, suggestions, "/pro");
            check(event != null && event.isCancelled() && completions.get() == 1, "Suggestion event cancellation");
            var prepared = PaperExtraEvents.prepareInventoryResult(manager, player.getOpenInventory(), ItemStack.of(Material.DIAMOND));
            check(prepared != null && ItemStack.of(Material.EMERALD).equals(prepared.getResult()), "Prepare result rewrite");
            var conversation = new Conversation(plugin, player, null);
            var abandoned = new AtomicInteger();
            var canceller = new ExactMatchConversationCanceller("stop");
            conversation.addConversationAbandonedListener(ended -> {
                if (ended.getCanceller() == canceller) abandoned.incrementAndGet();
            });
            PaperExtraEvents.abandonConversation(conversation, canceller);
            PaperExtraEvents.abandonConversation(conversation, canceller);
            check(abandoned.get() == 1, "Conversation abandonment reaches its listener once");
        } finally {
            HandlerList.unregisterAll(blockListener);
            HandlerList.unregisterAll(commandListener);
            HandlerList.unregisterAll(resultListener);
        }
    }

    private static <T extends Event> Listener listen(Plugin plugin, Class<T> type, Consumer<T> observer) {
        var listener = new Listener() {};
        Bukkit.getPluginManager().registerEvent(type, listener, EventPriority.NORMAL,
            (source, event) -> { if (type.isInstance(event)) observer.accept(type.cast(event)); }, plugin);
        return listener;
    }

    private static CraftPlayer awaitPlayer(Server server) throws InterruptedException {
        long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10);
        while (System.nanoTime() < deadline) {
            if (server.getPlayerExact(PLAYER) instanceof CraftPlayer player && player.isOnline()) return player;
            Thread.sleep(10);
        }
        throw new AssertionError("Local client did not join as a CraftPlayer");
    }

    private static void global(Server server, Plugin plugin, Runnable work) throws Exception {
        var result = new CompletableFuture<Void>();
        server.getGlobalRegionScheduler().execute(plugin, () -> finish(result, work));
        result.get(25, TimeUnit.SECONDS);
    }

    private static void owned(CraftPlayer player, Plugin plugin, Runnable work) throws Exception {
        var result = new CompletableFuture<Void>();
        check(player.getScheduler().execute(plugin, () -> finish(result, work),
            () -> result.completeExceptionally(new IllegalStateException("Player retired")), 1), "Schedule entity owner work");
        result.get(25, TimeUnit.SECONDS);
    }

    private static void finish(CompletableFuture<Void> result, Runnable work) {
        try {
            work.run();
            result.complete(null);
        } catch (Throwable failure) {
            result.completeExceptionally(failure);
        }
    }

    private static void check(boolean condition, String description) {
        if (!condition) throw new AssertionError(description);
    }
}
