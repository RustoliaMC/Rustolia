import com.destroystokyo.paper.event.player.PlayerSetSpawnEvent;
import io.canvasmc.canvas.event.EntityTeleportAsyncEvent;
import io.canvasmc.canvas.event.PlayerPostRespawnAsyncEvent;
import io.canvasmc.canvas.event.PlayerRespawnAsyncEvent;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SegmentAllocator;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import net.kyori.adventure.text.Component;
import net.minecraft.core.BlockPos;
import net.minecraft.util.Mth;
import net.minecraft.world.level.Level;
import org.bukkit.FluidCollisionMode;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Vehicle;
import java.util.function.Predicate;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.event.player.PlayerRespawnEvent.RespawnReason;
import org.bukkit.event.player.PlayerSpawnChangeEvent;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Mutable Bukkit locations are detached from the immutable Rust snapshot. */
final class PlayerLocations {
    private final MethodHandle query;

    private final MountedWorlds worlds;

    PlayerLocations(SymbolLookup symbols, MountedWorlds worlds) {
        this.worlds = worlds;
        var layout = MemoryLayout.structLayout(JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE,
            JAVA_FLOAT, JAVA_FLOAT, JAVA_DOUBLE, JAVA_LONG);
        query = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_player_position"),
            FunctionDescriptor.of(layout, JAVA_INT));
    }

    private record Position(double x, double y, double z, float yaw, float pitch, double eye, boolean grounded, World world) {
        Location location() {
            return new Location(world, x, y, z, yaw, pitch);
        }

        Location copyTo(Location output) {
            output.setWorld(world);
            output.setX(x);
            output.setY(y);
            output.setZ(z);
            output.setYaw(yaw);
            output.setPitch(pitch);
            return output;
        }
    }

    private Position position(int id) throws Throwable {
        try (var arena = Arena.ofConfined()) {
            var state = (MemorySegment) query.invokeExact((SegmentAllocator) arena, id);
            double x = state.get(JAVA_DOUBLE, 0);
            if (!Double.isFinite(x)) throw new IllegalStateException("No position for player " + id);
            long flags = state.get(JAVA_LONG, 40);
            return new Position(x, state.get(JAVA_DOUBLE, 8), state.get(JAVA_DOUBLE, 16),
                state.get(JAVA_FLOAT, 24), state.get(JAVA_FLOAT, 28), state.get(JAVA_DOUBLE, 32),
                (flags & 1) != 0, worlds.world((int) (flags >>> 1)));
        }
    }

    void attach(Player player) {
        int id = player.getEntityId();
        doAnswer(call -> position(id).location()).when(player).getLocation();
        doAnswer(call -> {
            Location output = call.getArgument(0);
            return output == null ? null : position(id).copyTo(output);
        }).when(player).getLocation(nullable(Location.class));
        doAnswer(call -> position(id).x()).when(player).getX();
        doAnswer(call -> position(id).y()).when(player).getY();
        doAnswer(call -> position(id).z()).when(player).getZ();
        doAnswer(call -> position(id).yaw()).when(player).getYaw();
        doAnswer(call -> position(id).pitch()).when(player).getPitch();
        doAnswer(call -> position(id).grounded()).when(player).isOnGround();
        doAnswer(call -> position(id).eye()).when(player).getEyeHeight();
        doAnswer(call ->
            (boolean) call.getArgument(0) ? 1.62 : position(id).eye()).when(player).getEyeHeight(anyBoolean());
        doAnswer(call -> {
            var at = position(id);
            return at.location().add(0, at.eye(), 0);
        }).when(player).getEyeLocation();
        doAnswer(call ->
            targetBlock(player, call.getArgument(0), FluidCollisionMode.NEVER)).when(player).getTargetBlockExact(anyInt());
        doAnswer(call ->
            targetBlock(player, call.getArgument(0), call.getArgument(1))).when(player).getTargetBlockExact(anyInt(), nullable(FluidCollisionMode.class));
        doAnswer(call ->
            targetEntity(player, call.getArgument(0), false)).when(player).getTargetEntity(anyInt());
        doAnswer(call ->
            targetEntity(player, call.getArgument(0), call.getArgument(1))).when(player).getTargetEntity(anyInt(), anyBoolean());
    }

    private static Block targetBlock(Player player, int distance, FluidCollisionMode fluids) {
        var eye = player.getEyeLocation();
        var hit = eye.getWorld().rayTraceBlocks(eye, eye.getDirection(), distance, fluids, false);
        return hit == null ? null : hit.getHitBlock();
    }

    private static Entity targetEntity(Player player, int distance, boolean ignoreBlocks) {
        com.google.common.base.Preconditions.checkArgument(distance >= 1 && distance <= 120,
            "maxDistance must be between 1-120");
        var eye = player.getEyeLocation();
        var direction = eye.getDirection();
        var world = eye.getWorld();
        var origin = eye.toVector();
        Predicate<Entity> pickable = entity -> entity != player
            && !entity.getBoundingBox().contains(origin)
            && (!(entity instanceof Player other) || other.getGameMode() != GameMode.SPECTATOR)
            && (entity instanceof LivingEntity || entity instanceof Vehicle
                || entity instanceof org.bukkit.entity.Hanging || entity instanceof org.bukkit.entity.EnderCrystal);
        var hit = ignoreBlocks ? world.rayTraceEntities(eye, direction, distance, pickable)
            : world.rayTrace(eye, direction, distance, FluidCollisionMode.NEVER, false, 0, pickable);
        return hit == null ? null : hit.getHitEntity();
    }

    static Location location(ByteBuffer bytes, World world) {
        return new Location(world, bytes.getDouble(), bytes.getDouble(), bytes.getDouble(),
            bytes.getFloat(), bytes.getFloat());
    }

    static final int SET_SPAWN_LENGTH = 3 * Integer.BYTES + 2 * Float.BYTES + 4;

    @SuppressWarnings("removal")
    static String setSpawn(LiveHost host, Player player, byte[] input, int length) {
        if (length != SET_SPAWN_LENGTH || input.length < length) return "cancel";
        var bytes = ByteBuffer.wrap(input, 0, length);
        int x = bytes.getInt(), y = bytes.getInt(), z = bytes.getInt();
        float yaw = bytes.getFloat(), pitch = bytes.getFloat();
        int cause = bytes.get(), force = bytes.get(), notice = bytes.get();
        int dimension = Byte.toUnsignedInt(bytes.get());
        if (dimension > 2 || cause < 0 || cause > 3 || (force | notice) < 0 || (force | notice) > 1
            || !Float.isFinite(yaw) || !Float.isFinite(pitch)) return "cancel";
        boolean reset = cause == 1, command = cause == 2, anchor = cause == 3, notify = notice == 1;
        var level = host.worlds.level(dimension);
        // A command always runs on its target player's owner. The new
        // position may lie in another region or an entirely unloaded chunk.
        if (level == null || (!command && !host.owns(level.world, x >> 4, z >> 4))
            || host.ownsEntity(player) == reset || (reset && (force != 0 || notify))
            || (command && (force != 1 || notify)) || (anchor && force != 0)) return "cancel";
        var location = reset ? null : new Location(level.world, x, y, z, yaw, pitch);
        var legacy = new PlayerSpawnChangeEvent(player, location, force == 1,
            command ? PlayerSpawnChangeEvent.Cause.COMMAND
                : anchor ? PlayerSpawnChangeEvent.Cause.RESPAWN_ANCHOR
                : reset ? PlayerSpawnChangeEvent.Cause.RESET : PlayerSpawnChangeEvent.Cause.BED);
        host.manager.callEvent(legacy);
        var message = Component.translatable("block.minecraft.set_spawn");
        var event = new PlayerSetSpawnEvent(player,
            command ? PlayerSetSpawnEvent.Cause.COMMAND
                : anchor ? PlayerSetSpawnEvent.Cause.RESPAWN_ANCHOR
                : reset ? PlayerSetSpawnEvent.Cause.PLAYER_RESPAWN : PlayerSetSpawnEvent.Cause.BED,
            legacy.getNewSpawn(), legacy.isForced(), notify, notify ? message : null);
        event.setCancelled(legacy.isCancelled());
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        var to = event.getLocation();
        if (to == null) return "null";
        var target = to.getWorld();
        if (target == null || !finite(to)) return "cancel";
        int targetDimension;
        try {
            targetDimension = host.worlds.index(target);
        } catch (IllegalArgumentException unmounted) {
            return "cancel";
        }
        if (command) {
            if (!Level.isInSpawnableBounds(new BlockPos(to.getBlockX(), to.getBlockY(), to.getBlockZ()))) return "cancel";
        } else if (Math.abs(Math.floor(to.getX())) >= 29999984 || Math.abs(Math.floor(to.getZ())) >= 29999984
            || to.getY() < target.getMinHeight() || to.getY() >= target.getMaxHeight()) return "cancel";
        var notification = event.willNotifyPlayer() ? event.getNotification() : null;
        boolean standard = message.equals(notification);
        if (notification != null && !standard) player.sendMessage(notification);
        return "spawn " + targetDimension + " " + to.getBlockX() + " " + to.getBlockY() + " " + to.getBlockZ() + " "
            + Mth.wrapDegrees(to.getYaw()) + " " + Mth.clamp(to.getPitch(), -90F, 90F) + " "
            + event.isForced() + " " + standard;
    }

    static String respawn(LiveHost host, Player player, boolean post, byte[] input) {
        var bytes = ByteBuffer.wrap(input);
        int flags = Byte.toUnsignedInt(bytes.get(32));
        int source = flags & 3, dimension = (flags >> 2) & 3;
        if ((flags & 0x70) != 0 || dimension == 3) {
            throw new IllegalArgumentException("Invalid respawn flags");
        }
        var reason = (flags & 0x80) == 0 ? RespawnReason.DEATH : RespawnReason.END_PORTAL;
        // The initial callback runs on the destination chunk while the
        // detached player still reports the previous world.
        var world = host.worlds.world(dimension);
        var spawn = location(bytes, world);
        boolean bed = source == 1, missing = source == 2, anchor = source == 3;
        if (host.ownsEntity(player) != post
            || (!post && !host.owns(world, spawn.getBlockX() >> 4, spawn.getBlockZ() >> 4))) {
            throw new IllegalStateException("Incorrect respawn owner");
        }
        if (post) {
            // Canvas sends the original proposal even when the previous event
            // redirected the player. The actual position is on the player.
            host.manager.callEvent(new PlayerPostRespawnAsyncEvent(player, spawn,
                bed, anchor, missing, reason));
            return "allow";
        }
        var event = new PlayerRespawnAsyncEvent(player, spawn, bed, anchor, missing, reason);
        host.manager.callEvent(event);
        var edited = event.getRespawnLocation();
        if (edited.equals(spawn) || !finite(edited)) return "allow";
        return destination(host, world, edited, "allow");
    }

    private static boolean finite(Location location) {
        return Double.isFinite(location.getX()) && Double.isFinite(location.getY())
            && Double.isFinite(location.getZ()) && Float.isFinite(location.getYaw())
            && Float.isFinite(location.getPitch());
    }

    static String destination(Location to) {
        return "to " + to.getX() + " " + to.getY() + " " + to.getZ()
            + " " + to.getYaw() + " " + to.getPitch();
    }

    private static String destination(LiveHost host, World proposed, Location to, String fallback) {
        var actual = to.getWorld();
        if (actual == null) return fallback;
        if (actual == proposed) return destination(to);
        try {
            return "world " + host.worlds.index(actual) + " " + destination(to);
        } catch (IllegalArgumentException unmounted) {
            return fallback;
        }
    }

    static String correction(LiveHost host, Player player, byte[] input) {
        var bytes = ByteBuffer.wrap(input);
        var world = player.getWorld();
        var from = location(bytes, world);
        var to = location(bytes, world);
        if (from.equals(to)) return "allow";
        var event = new PlayerTeleportEvent(player, from.clone(), to.clone(), TeleportCause.UNKNOWN);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel " + destination(event.getFrom());
        var edited = event.getTo();
        // The network listener applies absolute coordinates in the current world.
        return to.equals(edited) || edited == null ? "allow" : destination(edited);
    }

    private static TeleportCause cause(int action) {
        return switch (action) {
            case 14 -> TeleportCause.COMMAND;
            case 15 -> TeleportCause.PLUGIN;
            case 59 -> TeleportCause.ENDER_PEARL;
            case 96 -> TeleportCause.END_GATEWAY;
            default -> throw new IllegalArgumentException("Unknown teleport action " + action);
        };
    }

    static String post(LiveHost host, Player player, byte[] input) {
        var bytes = ByteBuffer.wrap(input);
        var from = location(bytes, host.worlds.world(input[64] & 255));
        var to = location(bytes, player.getWorld());
        from.checkFinite();
        to.checkFinite();
        host.manager.callEvent(new io.canvasmc.canvas.event.EntityPostTeleportAsyncEvent(
            player, from, to, input[66] == 0 ? cause(input[65] & 255) : TeleportCause.values()[input[65] & 255]));
        return "allow";
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] input, int length) {
        var manager = host.manager;
        var world = player.getWorld();
        var bytes = ByteBuffer.wrap(input);
        var from = location(bytes, world);
        int size = action == 201 ? length - 1 : length;
        var proposed = size == 65 ? host.worlds.world(input[64] & 255) : world;
        var to = location(bytes, proposed);
        var previous = to.clone();
        if (action == 13) {
            var event = new PlayerMoveEvent(player, from, to);
            manager.callEvent(event);
            if (event.isCancelled()) {
                // Canvas retains the supplied object even if setFrom replaces the event field.
                var rollback = destination(host, world, from, null);
                return rollback == null ? "cancel" : "cancel " + rollback;
            }
            to = event.getTo();
        } else {
            // Canvas commands, movement redirects and pearls use Entity.teleportAsync.
            // Their eventual ServerPlayer.internalTeleport has no second event.
            var reason = action == 201 ? TeleportCause.values()[input[size] & 255] : cause(action);
            var event = new EntityTeleportAsyncEvent(player, from, to, reason);
            manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            to = event.getTo();
        }
        if (to == null) return "cancel";
        if (previous.equals(to)) return "allow";
        if (to.getWorld() == null) return destination(to);
        return destination(host, proposed, to, "cancel");
    }
}
