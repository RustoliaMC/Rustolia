import com.destroystokyo.paper.event.brigadier.AsyncPlayerSendCommandsEvent;
import com.destroystokyo.paper.event.player.PlayerConnectionCloseEvent;
import com.mojang.brigadier.tree.RootCommandNode;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import java.nio.ByteBuffer;
import java.util.LinkedHashSet;
import java.util.Set;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.entity.Player;
import org.bukkit.entity.Entity;
import org.bukkit.command.CommandSender;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.HandlerList;
import org.bukkit.event.command.UnknownCommandEvent;
import org.bukkit.event.player.PlayerCommandSendEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import org.bukkit.plugin.PluginManager;
import org.spigotmc.event.player.PlayerSpawnLocationEvent;

final class PaperExtraEvents {
    private PaperExtraEvents() {}

    static boolean listening(HandlerList handlers) {
        return handlers.getRegisteredListeners().length != 0;
    }

    static boolean listening(int action, int subtype) {
        return switch (action) {
            case 258, 259, 260, 261, 262, 263 -> PlayerEntityExtraEvents.listening(action, subtype);
            case 264 -> InventoryExtraEvents.listeningSupplemental(subtype);
            case 265 -> WorldLifecycleEvents.listeningSupplemental(subtype);
            default -> false;
        };
    }

    /**
     * Supplemental command exchanges begin with unsigned subtype and dimension
     * bytes. The remaining fields are big-endian. Entity IDs refer to the
     * supplied dimension. Inventory stacks use OPTIONAL_STREAM_CODEC.
     * Actions 258–263 carry gameplay, 264 carries inventory, and 265
     * carries server or connection lifecycle notifications.
     */
    static String dispatch(LiveHost host, RustWorld level, int id, int action, int subtype, ByteBuffer input) {
        return switch (action) {
            case 258, 259, 260, 261, 262, 263 ->
                PlayerEntityExtraEvents.dispatchSupplemental(host, level, id, action, subtype, input);
            case 264 -> InventoryExtraEvents.dispatchSupplemental(host, level, id, subtype, input);
            case 265 -> WorldLifecycleEvents.dispatchSupplemental(host, level, id, subtype, input);
            default -> null;
        };
    }

    static String decision(Event event) {
        return event instanceof Cancellable cancellable && cancellable.isCancelled() ? "cancel" : "allow";
    }

    @SuppressWarnings("removal")
    static void beforeJoin(PluginManager manager, Player player) {
        if (!listening(PlayerSpawnLocationEvent.getHandlerList())) return;
        Location initial = player.getLocation();
        var event = new PlayerSpawnLocationEvent(player, initial.clone());
        manager.callEvent(event);
        var destination = event.getSpawnLocation().clone();
        if (destination.getWorld() == null) destination.setWorld(initial.getWorld());
        if (!initial.equals(destination)) player.teleportAsync(destination, TeleportCause.PLUGIN);
    }

    static boolean listeningForCommands() {
        return listening(PlayerCommandSendEvent.getHandlerList())
            || listening(AsyncPlayerSendCommandsEvent.getHandlerList());
    }

    static Set<String> commandLabels(PluginManager manager, Player player) {
        var map = Bukkit.getCommandMap();
        if (map == null) return Set.of();
        Set<String> labels;
        synchronized (map) {
            labels = new LinkedHashSet<>(map.getKnownCommands().keySet());
        }
        if (listening(AsyncPlayerSendCommandsEvent.getHandlerList())) {
            var root = new RootCommandNode<CommandSourceStack>();
            for (String label : labels) {
                root.addChild(com.mojang.brigadier.builder.LiteralArgumentBuilder.<CommandSourceStack>literal(label).build());
            }
            manager.callEvent(new AsyncPlayerSendCommandsEvent<>(player, root, false));
            labels.removeIf(label -> root.getChild(label) == null);
        }
        if (listening(PlayerCommandSendEvent.getHandlerList())) {
            var advertised = new LinkedHashSet<>(labels);
            manager.callEvent(new PlayerCommandSendEvent(player, advertised));
            labels.retainAll(advertised);
        }
        return labels;
    }

    static void connectionClosed(PluginManager manager, Player player) {
        if (!listening(PlayerConnectionCloseEvent.getHandlerList())) return;
        var address = player.getSocketAddress();
        if (address != null) {
            manager.callEvent(new PlayerConnectionCloseEvent(player.getUniqueId(), player.getName(), address, false));
        }
    }

    static void unknownConsoleCommand(PluginManager manager, CommandSender sender, String command) {
        net.kyori.adventure.text.Component message = net.kyori.adventure.text.Component.text("Unknown command. Type help for available commands.");
        if (listening(UnknownCommandEvent.getHandlerList())) {
            var location = Bukkit.getWorlds().stream().findFirst().map(org.bukkit.World::getSpawnLocation)
                .orElseGet(() -> new Location(null, 0, 0, 0));
            var event = new UnknownCommandEvent(new Source(sender, null, location), command, message);
            manager.callEvent(event);
            message = event.message();
        }
        if (message != null) sender.sendMessage(message);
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
        @Override public CommandSourceStack withLocation(Location at) { return new Source(sender, executor, at.clone()); }
        @Override public CommandSourceStack withExecutor(Entity entity) { return new Source(sender, entity, location); }
        @Override public void sendReply(net.kyori.adventure.text.ComponentLike value) { sender.sendMessage(value.asComponent()); }
        @Override public void sendSuccess(net.kyori.adventure.text.ComponentLike value, boolean notifyAdmins) { sendReply(value); }
        @Override public void sendFailure(net.kyori.adventure.text.ComponentLike value) { sendReply(value); }
    }
}
