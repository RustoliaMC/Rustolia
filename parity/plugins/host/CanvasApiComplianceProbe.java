import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendSuggestionsEvent;
import com.destroystokyo.paper.event.entity.EntityPathfindEvent;
import com.mojang.brigadier.context.StringRange;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.event.block.BlockBreakProgressUpdateEvent;
import io.papermc.paper.event.player.AsyncChatEvent;
import io.papermc.paper.event.player.ChatEvent;
import io.papermc.paper.event.player.PlayerServerFullCheckEvent;
import io.papermc.paper.event.world.WorldGameRuleChangeEvent;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.io.PipedInputStream;
import java.io.PipedOutputStream;
import java.io.StringReader;
import java.lang.foreign.Arena;
import java.lang.reflect.Array;
import java.lang.reflect.Modifier;
import java.net.Socket;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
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
import net.kyori.adventure.util.TriState;
import net.md_5.bungee.api.chat.TextComponent;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.protocol.game.ClientboundCommandSuggestionsPacket;
import net.minecraft.network.protocol.game.ClientboundLoginPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerLookAtPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundCommandSuggestionPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.Mth;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.GameRules;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.Server;
import org.bukkit.World;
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
import org.bukkit.entity.Cow;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.SpawnCategory;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.inventory.PrepareInventoryResultEvent;
import org.bukkit.event.player.PlayerChatEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginManager;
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
    private static final String CHAT_OUTPUT = "canvas sync chat verified";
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

        // The host treats console EOF as a shutdown request.
        try (var console = new PipedOutputStream(); var input = new PipedInputStream(console)) {
            var previous = System.in;
            System.setIn(input);
            try {
                verifyLiveHost(Path.of(args[0]).toAbsolutePath());
            } finally {
                System.setIn(previous);
            }
        }
        Bootstrap.realStdoutPrintln("CANVAS_API_COMPLIANCE_PROBE_OK");
    }

    private static void verifyLiveHost(Path library) throws Exception {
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
            // Paper's registry holders permit one registration per JVM.
            var client = new ProcessBuilder(Path.of(System.getProperty("java.home"), "bin", "java").toString(),
                "--enable-native-access=ALL-UNNAMED", "-cp", System.getProperty("java.class.path"),
                CanvasApiComplianceProbe.class.getName(), "--client", Integer.toString(server.getPort()))
                .redirectOutput(ProcessBuilder.Redirect.INHERIT)
                .redirectError(ProcessBuilder.Redirect.INHERIT)
                .start();
            try (var connection = client.getOutputStream()) {
                var player = awaitPlayer(server);
                check(capacityChecks.get() == 1, "Server capacity event during live login");
                verifyApi(server, player, (CraftWorld) player.getWorld(), plugin);
                verifyRichChatComponent(host, server, player, plugin);

                var suggestions = registerSuggestionCheck(player, plugin);
                try {
                    connection.write(1);
                    connection.flush();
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
        });
        verifySchedulers(server, player, plugin);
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
        var custom = listen(plugin, AsyncChatEvent.class, event -> {
            if (event.getPlayer() != player || !event.message().equals(Component.text("custom rich chat"))) return;
            check(event.viewers().stream().allMatch(Player.class::isInstance), "Initial chat viewers are players");
            event.viewers().add(bridge);
            event.renderer((source, displayName, message, viewer) -> viewer == player ? rich : displayName.append(rich));
        });
        var legacy = listen(plugin, PlayerChatEvent.class, event -> {
            if (event.getPlayer() == player && event.getMessage().equals(CHAT_INPUT) && Bukkit.isGlobalTickThread()) {
                event.setMessage("§x§F§F§5§5§A§Alegacy chat verified");
            }
        });
        var modern = listen(plugin, ChatEvent.class, event -> {
            if (event.getPlayer() == player && event.message().equals(Component.text("legacy chat verified", rgb))
                    && Bukkit.isGlobalTickThread()) {
                event.message(rich);
            }
        });
        try {
            owned(player, plugin, () -> player.setDisplayName(legacyName));
            check(player.displayName().equals(name)
                && player.getDisplayName().regionMatches(true, 0, legacyName, 0, legacyName.length()),
                "Spigot hex display name round trip");

            // The TCP chat response requires the native NBT bridge. Exercise the same Java
            // dispatch path directly so this check also runs against older host libraries.
            var deliveries = host.commands.chat(player, CHAT_INPUT);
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
            if (System.in.read() < 0) return;
            boolean receivedLook = false;
            boolean receivedBroadcast = false;
            boolean receivedVarargsBroadcast = false;
            boolean receivedSuggestions = false;
            client.send(client.server, new ServerboundCommandSuggestionPacket(123, COMPLETION_INPUT));
            while (!receivedSuggestions || !receivedBroadcast || !receivedVarargsBroadcast) {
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
