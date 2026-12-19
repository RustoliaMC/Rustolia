import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.LiteralCommandNode;
import io.papermc.paper.command.brigadier.CommandRegistrationFlag;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.PaperCommands;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventOwner;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventRunner;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEvents;
import java.util.Collection;
import java.util.IdentityHashMap;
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

/** Paper owns registrar semantics. Rustolia supplies the dispatcher and Bukkit transport. */
final class PaperBrigadierCommands extends PaperCommands {
    private record Registration(PluginMeta plugin, String description, boolean alias) {}

    private final CommandDispatcher<CommandSourceStack> dispatcher = new CommandDispatcher<>();
    private final SimpleCommandMap map;
    private final Map<CommandNode<CommandSourceStack>, LifecycleEventOwner> owners = new IdentityHashMap<>();
    private final Map<CommandNode<CommandSourceStack>, Registration> registrations = new IdentityHashMap<>();
    private LifecycleEventOwner owner;

    PaperBrigadierCommands(SimpleCommandMap map) {
        this.map = map;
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

    void fire(Class<? extends LifecycleEventOwner> ownerType) {
        LifecycleEventRunner.INSTANCE.callReloadableRegistrarEvent(LifecycleEvents.COMMANDS, this,
            ownerType, ReloadableRegistrarEvent.Cause.INITIAL);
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

    void publish() {
        synchronized (map) {
            for (var node : dispatcher.getRoot().getChildren()) {
                if (!(node instanceof LiteralCommandNode<CommandSourceStack> literal)) continue;
                var registration = registrations.get(node);
                var context = owners.get(node);
                var meta = registration != null ? registration.plugin() : context == null ? null : context.getPluginMeta();
                var plugin = meta == null ? null : Bukkit.getPluginManager().getPlugin(meta.getName());
                if (plugin == null || !plugin.isEnabled()) continue;
                String label = literal.getLiteral();
                var command = new Entry(literal, plugin, registration == null ? "" : registration.description());
                var previous = map.getCommand(label);
                boolean unqualifiedAlias = registration != null && registration.alias() && label.indexOf(':') < 0;
                if (unqualifiedAlias && previous != null && !(previous instanceof Entry)) continue;
                command.register(map);
                map.getKnownCommands().put(label, command);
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
        return new Source(sender, entity, location);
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
        private final LiteralCommandNode<CommandSourceStack> node;
        private final Plugin plugin;

        Entry(LiteralCommandNode<CommandSourceStack> node, Plugin plugin, String description) {
            super(node.getLiteral(), description == null ? "" : description, "/" + node.getLiteral(), List.of());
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
            return plugin.isEnabled() && executeInput(sender, input(getLabel(), args));
        }

        @Override public List<String> tabComplete(CommandSender sender, String label, String[] args) {
            return completeInput(sender, input(getLabel(), args));
        }
    }

    boolean owns(Command command) {
        return command instanceof Entry;
    }

    boolean executeInput(CommandSender sender, String body) {
        try {
            dispatcher.execute(body, source(sender));
        } catch (CommandSyntaxException error) {
            sender.sendMessage(Component.text(error.getMessage(), NamedTextColor.RED));
        } catch (RuntimeException error) {
            throw new CommandException("Brigadier command failed", error);
        }
        return true;
    }

    List<String> completeInput(CommandSender sender, String body) {
        try {
            return dispatcher.getCompletionSuggestions(dispatcher.parse(body, source(sender))).join()
                .getList().stream().map(Suggestion::getText).toList();
        } catch (RuntimeException error) {
            throw new CommandException("Brigadier completion failed", error);
        }
    }

    private record Source(CommandSender sender, Entity executor, Location location) implements CommandSourceStack {
        @Override public Location getLocation() { return location.clone(); }
        @Override public CommandSender getSender() { return sender; }
        @Override public Entity getExecutor() { return executor; }

        @Override public Player getPlayerOrThrow() throws CommandSyntaxException {
            if (executor instanceof Player player) return player;
            throw net.minecraft.commands.CommandSourceStack.ERROR_NOT_PLAYER.create();
        }

        @Override public Entity getEntityOrThrow() throws CommandSyntaxException {
            if (executor != null) return executor;
            throw net.minecraft.commands.CommandSourceStack.ERROR_NOT_ENTITY.create();
        }

        @Override public CommandSourceStack withLocation(Location value) {
            return new Source(sender, executor, value.clone());
        }

        @Override public CommandSourceStack withExecutor(Entity value) {
            return new Source(sender, value, location);
        }

        @Override public void sendReply(ComponentLike message) { sender.sendMessage(message.asComponent()); }

        @Override public void sendSuccess(ComponentLike message, boolean notifyAdmins) {
            var world = location.getWorld();
            boolean feedback = world == null || !Boolean.FALSE.equals(world.getGameRuleValue(GameRules.SEND_COMMAND_FEEDBACK));
            if (!(sender instanceof Player) || feedback) sendReply(message);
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
            sendReply(message);
        }
    }
}
