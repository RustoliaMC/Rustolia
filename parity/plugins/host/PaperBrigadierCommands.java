import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.LiteralCommandNode;
import io.papermc.paper.command.brigadier.CommandRegistrationFlag;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.PaperCommands;
import io.papermc.paper.plugin.bootstrap.BootstrapContext;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventOwner;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventRunner;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEvents;
import java.util.Collection;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.Bukkit;
import org.bukkit.GameRules;
import org.bukkit.Location;
import org.bukkit.command.Command;
import org.bukkit.command.CommandException;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginIdentifiableCommand;
import org.bukkit.command.ProxiedCommandSender;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.plugin.Plugin;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import io.papermc.paper.adventure.PaperAdventure;
import net.minecraft.commands.CommandSource;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.permissions.Permissions;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.phys.AABB;
import java.lang.reflect.InvocationTargetException;
import net.minecraft.server.players.PlayerList;
import net.minecraft.world.level.entity.EntityTypeTest;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;

import static org.mockito.AdditionalAnswers.delegatesTo;
import static org.mockito.Mockito.*;

/** Paper owns registrar semantics. Rustolia supplies the dispatcher and Bukkit transport. */
final class PaperBrigadierCommands extends PaperCommands {
    private record Registration(PluginMeta plugin, String description, boolean alias) {}

    private volatile CommandDispatcher<CommandSourceStack> dispatcher = new CommandDispatcher<>();
    private final SimpleCommandMap map;
    private final MinecraftServer server;
    private final Map<CommandNode<CommandSourceStack>, LifecycleEventOwner> owners = new IdentityHashMap<>();
    private final Map<CommandNode<CommandSourceStack>, Registration> registrations = new IdentityHashMap<>();
    private final Map<String, Entry> published = new LinkedHashMap<>();
    private final Map<String, Command> replaced = new LinkedHashMap<>();
    private LifecycleEventOwner owner;

    PaperBrigadierCommands(SimpleCommandMap map) {
        this.map = map;
        var craft = (CraftServer) Bukkit.getServer();
        server = mock(MinecraftServer.class, withSettings().stubOnly().defaultAnswer(delegatesTo(craft.getServer())));
        server.server = craft;
        var list = mock(PlayerList.class, withSettings().stubOnly());
        doReturn(list).when(server).getPlayerList();
        doAnswer(call -> onlinePlayers()).when(list).getPlayers();
        doAnswer(call -> {
            String name = call.getArgument(0);
            return onlinePlayers().stream().filter(player -> player.getGameProfile().name().equalsIgnoreCase(name))
                .findFirst().orElse(null);
        }).when(list).getPlayerByName(anyString());
        doAnswer(call -> {
            java.util.UUID id = call.getArgument(0);
            return onlinePlayers().stream().filter(player -> player.getUUID().equals(id)).findFirst().orElse(null);
        }).when(list).getPlayer(any(java.util.UUID.class));
        doAnswer(call -> onlinePlayers().stream().map(player -> player.getGameProfile().name()).toArray(String[]::new))
            .when(server).getPlayerNames();
        doAnswer(call -> Bukkit.getWorlds().stream().map(CraftWorld.class::cast).map(PaperBrigadierCommands::commandLevel)
            .toList()).when(server).getAllLevels();
    }

    private static List<ServerPlayer> onlinePlayers() {
        return Bukkit.getOnlinePlayers().stream().filter(CraftPlayer.class::isInstance)
            .map(player -> (ServerPlayer) handle(player)).toList();
    }

    private static ServerLevel commandLevel(CraftWorld world) {
        var delegate = delegatesTo(world.getHandle());
        return mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> {
            if (call.getMethod().getName().equals("getEntity") && call.getArgument(0) instanceof java.util.UUID uuid) {
                return handle(world.getEntity(uuid));
            }
            if (call.getMethod().getName().equals("getPlayers") && call.getArguments().length == 2) {
                java.util.function.Predicate<? super ServerPlayer> filter = call.getArgument(0);
                int limit = call.getArgument(1);
                return world.getPlayers().stream().filter(CraftPlayer.class::isInstance)
                    .map(player -> (ServerPlayer) handle(player)).filter(filter).limit(limit).toList();
            }
            if (call.getMethod().getName().equals("getEntities") && call.getArguments().length == 4) {
                collectEntities(world, call.getArgument(0), call.getArgument(1), call.getArgument(2), call.getArgument(3));
                return null;
            }
            return delegate.answer(call);
        }));
    }

    private static <T extends net.minecraft.world.entity.Entity> void collectEntities(CraftWorld world,
            EntityTypeTest<net.minecraft.world.entity.Entity, T> type, java.util.function.Predicate<? super T> filter,
            List<? super T> result, int limit) {
        for (var entity : world.getEntities()) {
            if (result.size() >= limit) break;
            var candidate = handle(entity);
            if (candidate == null) continue;
            T matching = type.tryCast(candidate);
            if (matching != null && filter.test(matching)) result.add(matching);
        }
    }

    @Override public CommandDispatcher<CommandSourceStack> getDispatcher() {
        return dispatcher;
    }

    @Override public CommandDispatcher<CommandSourceStack> getDispatcherInternal() {
        return dispatcher;
    }

    @Override public void setCurrentContext(LifecycleEventOwner next) {
        // Include literals added directly through Commands#getDispatcher().
        if (owner != null) {
            for (var node : dispatcher.getRoot().getChildren()) {
                if (!registrations.containsKey(node)) owners.putIfAbsent(node, owner);
            }
        }
        super.setCurrentContext(next);
        owner = next;
    }

    void registerBootstrapCommands() {
        registerCommands(BootstrapContext.class, ReloadableRegistrarEvent.Cause.INITIAL);
    }

    void rebuild(ReloadableRegistrarEvent.Cause cause) {
        if (cause == ReloadableRegistrarEvent.Cause.RELOAD) {
            dispatcher = new CommandDispatcher<>();
            owners.clear();
            registrations.clear();
        }
        registerCommands(Plugin.class, cause);
        publish();
    }

    private void registerCommands(Class<? extends LifecycleEventOwner> ownerType, ReloadableRegistrarEvent.Cause cause) {
        setValid();
        LifecycleEventRunner.INSTANCE.callReloadableRegistrarEvent(LifecycleEvents.COMMANDS, this, ownerType, cause);
    }

    @Override public Set<String> registerWithFlagsInternal(PluginMeta plugin, String namespace, String helpNamespace,
            LiteralCommandNode<CommandSourceStack> node, String description, Collection<String> aliases,
            Set<CommandRegistrationFlag> flags) {
        var labels = super.registerWithFlagsInternal(plugin, namespace, helpNamespace, node, description, aliases, flags);
        String literal = node.getLiteral();
        for (String label : labels) {
            boolean alias = !label.equals(literal) && !label.equals(namespace + ":" + literal);
            registrations.put(dispatcher.getRoot().getChild(label), new Registration(plugin, description, alias));
        }
        return labels;
    }

    private void publish() {
        synchronized (map) {
            var known = map.getKnownCommands();
            for (var publishedEntry : published.entrySet()) {
                String label = publishedEntry.getKey();
                var entry = publishedEntry.getValue();
                if (known.remove(label, entry)) {
                    var previous = replaced.get(label);
                    if (previous != null) known.put(label, previous);
                }
                entry.unregister(map);
            }
            published.clear();
            replaced.clear();
            for (var node : dispatcher.getRoot().getChildren()) {
                if (!(node instanceof LiteralCommandNode<CommandSourceStack> literal)) continue;
                var registration = registrations.get(node);
                var context = owners.get(node);
                var meta = registration != null ? registration.plugin() : context == null ? null : context.getPluginMeta();
                var plugin = meta == null ? null : Bukkit.getPluginManager().getPlugin(meta.getName());
                if (plugin == null || !plugin.isEnabled()) continue;
                String label = literal.getLiteral();
                var command = new Entry(literal, plugin, registration == null ? "" : registration.description());
                String key = label.toLowerCase(java.util.Locale.ROOT);
                var previous = known.get(key);
                boolean unqualifiedAlias = registration != null && registration.alias() && label.indexOf(':') < 0;
                if (unqualifiedAlias && previous != null && !(previous instanceof Entry)) continue;
                command.register(map);
                if (previous != null) replaced.put(key, previous);
                published.put(key, command);
                known.put(key, command);
            }
        }
    }

    private CommandSourceStack source(CommandSender sender) {
        var callee = sender instanceof ProxiedCommandSender proxy ? proxy.getCallee() : sender;
        var entity = callee instanceof Entity executor ? executor : null;
        Location location;
        if (entity != null) location = entity.getLocation();
        else if (callee instanceof org.bukkit.command.BlockCommandSender block) location = block.getBlock().getLocation();
        else location = overworldSpawn();
        return new Source(sender, handle(entity), location, server);
    }

    private static Location overworldSpawn() {
        var worlds = Bukkit.getWorlds();
        if (worlds.isEmpty()) return new Location(null, 0, 0, 0);
        for (var world : worlds) {
            if (world.getEnvironment() == org.bukkit.World.Environment.NORMAL) return world.getSpawnLocation();
        }
        return worlds.getFirst().getSpawnLocation();
    }

    private static String input(String label, String[] args) {
        return args.length == 0 ? label : label + " " + String.join(" ", args);
    }

    private final class Entry extends Command implements PluginIdentifiableCommand {
        private final CommandDispatcher<CommandSourceStack> dispatcher;
        private final LiteralCommandNode<CommandSourceStack> node;
        private final Plugin plugin;

        Entry(LiteralCommandNode<CommandSourceStack> node, Plugin plugin, String description) {
            super(node.getLiteral(), description == null ? "" : description, "/" + node.getLiteral(), List.of());
            this.dispatcher = PaperBrigadierCommands.this.dispatcher;
            this.node = node;
            this.plugin = plugin;
        }

        @Override public Plugin getPlugin() {
            return plugin;
        }

        @Override public boolean testPermissionSilent(CommandSender sender) {
            return plugin.isEnabled() && node.canUse(source(sender));
        }

        @Override public boolean execute(CommandSender sender, String label, String[] args) {
            return plugin.isEnabled() && executeInput(this, sender, input(node.getLiteral(), args));
        }

        @Override public List<String> tabComplete(CommandSender sender, String label, String[] args) {
            return completeInput(this, sender, input(node.getLiteral(), args));
        }
    }

    boolean owns(Command command) {
        return command instanceof Entry;
    }

    boolean executeInput(Command command, CommandSender sender, String body) {
        var entry = (Entry) command;
        try {
            entry.dispatcher.execute(body, source(sender));
        } catch (CommandSyntaxException error) {
            sender.sendMessage(Component.text(error.getMessage(), NamedTextColor.RED));
        } catch (RuntimeException error) {
            throw new CommandException("Brigadier command failed", error);
        }
        return true;
    }

    List<String> completeInput(Command command, CommandSender sender, String body) {
        var dispatcher = ((Entry) command).dispatcher;
        try {
            return dispatcher.getCompletionSuggestions(dispatcher.parse(body, source(sender))).join()
                .getList().stream().map(Suggestion::getText).toList();
        } catch (RuntimeException error) {
            throw new CommandException("Brigadier completion failed", error);
        }
    }

    static net.minecraft.world.entity.Entity handle(Entity entity) {
        if (entity == null) return null;
        if (entity instanceof CraftPlayer player) {
            return mock(ServerPlayer.class, withSettings().stubOnly().defaultAnswer(
                selectorEntity(entity, player, delegatesTo(player.getHandle()))));
        }
        if (entity instanceof CraftEntity craft) return craft.getHandle();
        var entityInterface = entity.getType().getEntityClass();
        var settings = withSettings().stubOnly();
        if (entityInterface != null && entityInterface != Entity.class) settings.extraInterfaces(entityInterface);
        // Paper unwraps selector results through the CraftEntity return type.
        var view = mock(CraftEntity.class, settings.defaultAnswer(call -> {
            try {
                var method = entity.getClass().getMethod(call.getMethod().getName(), call.getMethod().getParameterTypes());
                return method.invoke(entity, call.getArguments());
            } catch (NoSuchMethodException unavailable) {
                return RETURNS_DEFAULTS.answer(call);
            } catch (InvocationTargetException wrapped) {
                throw wrapped.getCause();
            }
        }));
        var handle = mock(net.minecraft.world.entity.Entity.class, withSettings().stubOnly().defaultAnswer(
            selectorEntity(entity, view, RETURNS_DEFAULTS)));
        doReturn(handle).when(view).getHandle();
        return handle;
    }

    private static org.mockito.stubbing.Answer<Object> selectorEntity(Entity entity, CraftEntity view,
            org.mockito.stubbing.Answer<Object> fallback) {
        return call -> switch (call.getMethod().getName()) {
            case "getBukkitEntity" -> view;
            case "getUUID" -> entity.getUniqueId();
            case "getId" -> entity.getEntityId();
            case "getType" -> BuiltInRegistries.ENTITY_TYPE.getValue(Identifier.parse(entity.getType().getKey().asString()));
            case "getPlainTextName", "getScoreboardName" -> entity.getName();
            case "getName", "getDisplayName" -> net.minecraft.network.chat.Component.literal(entity.getName());
            case "isAlive" -> !entity.isDead();
            case "getTags" -> entity.getScoreboardTags();
            case "position" -> position(entity.getLocation());
            case "getBoundingBox" -> {
                var box = entity.getBoundingBox();
                yield new AABB(box.getMinX(), box.getMinY(), box.getMinZ(), box.getMaxX(), box.getMaxY(), box.getMaxZ());
            }
            case "distanceToSqr" -> call.getArguments().length == 1 && call.getArgument(0) instanceof Vec3 point
                ? position(entity.getLocation()).distanceToSqr(point) : fallback.answer(call);
            case "getXRot" -> entity.getLocation().getPitch();
            case "getYRot" -> entity.getLocation().getYaw();
            case "getEyeHeight" -> call.getArguments().length == 0 && entity instanceof org.bukkit.entity.LivingEntity living
                ? (float) living.getEyeHeight() : fallback.answer(call);
            default -> fallback.answer(call);
        };
    }

    private static Vec3 position(Location location) {
        return new Vec3(location.x(), location.y(), location.z());
    }

    static final class Source extends net.minecraft.commands.CommandSourceStack {
        private final CommandSender sender;
        private final Location location;

        Source(CommandSender sender, net.minecraft.world.entity.Entity executor, Location location, MinecraftServer server) {
            super(new Sender(sender), position(location),
                new Vec2(location.getPitch(), location.getYaw()),
                location.getWorld() instanceof CraftWorld world ? commandLevel(world) : null,
                permission -> sender.isOp() || permission == Permissions.COMMANDS_ENTITY_SELECTORS
                    && sender.hasPermission("minecraft.command.selector"), server, executor);
            this.sender = sender;
            this.location = location.clone();
        }

        @Override public Location getLocation() { return location.clone(); }

        @Override public Source withLocation(Location value) {
            return new Source(sender, getEntity(), value, getServer());
        }

        @Override public Source withExecutor(Entity value) {
            return new Source(sender, handle(value), location, getServer());
        }

        @Override public void sendReply(ComponentLike message) {
            (getExecutor() instanceof Player player ? player : sender).sendMessage(message.asComponent());
        }

        @Override public void sendSuccess(ComponentLike message, boolean notifyAdmins) {
            var world = location.getWorld();
            boolean feedback = world == null || !Boolean.FALSE.equals(world.getGameRuleValue(GameRules.SEND_COMMAND_FEEDBACK));
            if (!(sender instanceof Player) || feedback) sender.sendMessage(message.asComponent());
            if (!notifyAdmins || world == null) return;
            var adminMessage = Component.translatable("chat.type.admin", Component.text(sender.getName()), message.asComponent())
                .color(NamedTextColor.GRAY).decorate(net.kyori.adventure.text.format.TextDecoration.ITALIC);
            if (feedback) {
                for (var player : Bukkit.getOnlinePlayers()) {
                    if (player != sender && player.isOp()) player.sendMessage(adminMessage);
                }
            }
            var console = Bukkit.getConsoleSender();
            if (sender != console && Boolean.TRUE.equals(world.getGameRuleValue(GameRules.LOG_ADMIN_COMMANDS))) {
                console.sendMessage(adminMessage);
            }
        }

        @Override public void sendFailure(ComponentLike message) {
            sender.sendMessage(message.asComponent());
        }
    }

    private record Sender(CommandSender sender) implements CommandSource {
        @Override public CommandSender getBukkitSender(net.minecraft.commands.CommandSourceStack stack) { return sender; }
        @Override public void sendSystemMessage(net.minecraft.network.chat.Component message) {
            sender.sendMessage(PaperAdventure.asAdventure(message));
        }
        @Override public boolean acceptsSuccess() { return true; }
        @Override public boolean acceptsFailure() { return true; }
        @Override public boolean shouldInformAdmins() { return false; }
    }
}

// Exercises Paper's real resolver arguments with the source used by the host dispatcher.
final class PaperBrigadierSourceTest {
    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        var sender = mock(CommandSender.class);
        doReturn(true).when(sender).isOp();
        var player = mock(CraftPlayer.class);
        var playerHandle = mock(ServerPlayer.class);
        doReturn(playerHandle).when(player).getHandle();
        var location = new Location(null, 12.5, 64, -5.5, 90, 0);
        CommandSourceStack source = new PaperBrigadierCommands.Source(sender,
            PaperBrigadierCommands.handle(player), location, null);
        var provider = new io.papermc.paper.command.brigadier.argument.VanillaArgumentProviderImpl();
        var dispatcher = new CommandDispatcher<CommandSourceStack>();
        dispatcher.register(io.papermc.paper.command.brigadier.Commands.literal("position")
            .then(io.papermc.paper.command.brigadier.Commands.argument("pos", provider.blockPosition())
                .executes(context -> {
                    var point = context.getArgument("pos", io.papermc.paper.command.brigadier.argument.resolvers.BlockPositionResolver.class)
                        .resolve(context.getSource());
                    if (point.blockX() != 14 || point.blockY() != 63 || point.blockZ() != -6) {
                        throw new AssertionError("Incorrect relative position " + point);
                    }
                    return 1;
                })));
        if (dispatcher.execute("position ~2 ~-1 ~", source) != 1) throw new AssertionError("Position command did not run");
        var selected = provider.player().parse(new com.mojang.brigadier.StringReader("@s"), source).resolve(source);
        if (!selected.equals(List.of(player)) || source.getSender() != sender) {
            throw new AssertionError("Selector lost the executor or the sender");
        }
        var cow = mock(org.bukkit.entity.Cow.class);
        doReturn(org.bukkit.entity.EntityType.COW).when(cow).getType();
        doReturn(java.util.UUID.randomUUID()).when(cow).getUniqueId();
        var changed = source.withExecutor(cow);
        var entity = provider.entity().parse(new com.mojang.brigadier.StringReader("@s"), changed).resolve(changed).getFirst();
        if (!(entity instanceof org.bukkit.entity.Cow) || !entity.getUniqueId().equals(cow.getUniqueId())) {
            throw new AssertionError("Entity selector lost the live Bukkit entity");
        }
        System.out.println("Paper Brigadier source regression passed");
    }
}
