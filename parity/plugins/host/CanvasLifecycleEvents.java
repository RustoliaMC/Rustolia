import io.canvasmc.canvas.event.EntityPortalAsyncEvent;
import io.canvasmc.canvas.event.EntityPostTeleportAsyncEvent;
import io.canvasmc.canvas.event.EntityTeleportAsyncEvent;
import io.canvasmc.canvas.event.PlayerPostRespawnAsyncEvent;
import io.canvasmc.canvas.event.PlayerRespawnAsyncEvent;
import io.canvasmc.canvas.event.PlayerSaveEvent;
import io.canvasmc.canvas.event.PlayerViewEndCreditsEvent;
import org.bukkit.Location;
import org.bukkit.PortalType;
import org.bukkit.World;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerRespawnEvent.RespawnReason;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;

/** Single dispatch point for the Canvas asynchronous lifecycle events. Callers
 * run on the owner of the affected entity and no native lock is held here, so
 * a handler can never mutate world state off its owner. */
final class CanvasLifecycleEvents {
    private CanvasLifecycleEvents() {}

    /** Result of a cancellable teleport: a null destination means cancelled. */
    static Location teleport(LiveHost host, Entity entity, Location from, Location to, TeleportCause cause) {
        var event = new EntityTeleportAsyncEvent(entity, from, to, cause);
        host.manager.callEvent(event);
        return event.isCancelled() ? null : event.getTo();
    }

    static void postTeleport(LiveHost host, Entity entity, Location from, Location to, TeleportCause cause) {
        host.manager.callEvent(new EntityPostTeleportAsyncEvent(entity, from, to, cause));
    }

    /** Returns the redirected world, or null when a handler cancelled. */
    static World portal(LiveHost host, Entity entity, World from, World to, PortalType type) {
        var event = new EntityPortalAsyncEvent(entity, from, to, type);
        host.manager.callEvent(event);
        return event.isCancelled() ? null : event.getTo();
    }

    static Location respawn(LiveHost host, Player player, Location spawn, boolean bed, boolean anchor,
                            boolean missing, RespawnReason reason) {
        var event = new PlayerRespawnAsyncEvent(player, spawn, bed, anchor, missing, reason);
        host.manager.callEvent(event);
        return event.getRespawnLocation();
    }

    static void postRespawn(LiveHost host, Player player, Location spawn, boolean bed, boolean anchor,
                            boolean missing, RespawnReason reason) {
        host.manager.callEvent(new PlayerPostRespawnAsyncEvent(player, spawn, bed, anchor, missing, reason));
    }

    static void save(LiveHost host, Player player, boolean quit) {
        host.manager.callEvent(new PlayerSaveEvent(player, quit));
    }

    static boolean endCredits(LiveHost host, Player player, boolean vanillaShows) {
        var event = new PlayerViewEndCreditsEvent(player, vanillaShows);
        host.manager.callEvent(event);
        return event.willShowCredits();
    }
}
