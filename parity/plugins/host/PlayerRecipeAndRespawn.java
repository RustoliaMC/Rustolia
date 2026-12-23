import com.destroystokyo.paper.event.player.PlayerSetSpawnEvent;
import com.google.common.base.Preconditions;
import java.util.Collection;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.level.storage.LevelData;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.entity.Player;
import java.util.stream.Collectors;
import net.minecraft.util.Mth;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.player.PlayerSpawnChangeEvent;

import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.nullable;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doCallRealMethod;

final class PlayerRecipeAndRespawn {
    private PlayerRecipeAndRespawn() {}

    @SuppressWarnings({"removal", "deprecation"})
    static void attach(LiveHost host, CraftPlayer player) {
        int id = player.getEntityId();
        doAnswer(call -> changeRecipes(host, player, call.getArgument(0), true))
            .when(player).discoverRecipes(nullable(Collection.class));
        doAnswer(call -> changeRecipes(host, player, call.getArgument(0), false))
            .when(player).undiscoverRecipes(nullable(Collection.class));
        doCallRealMethod().when(player).discoverRecipe(nullable(NamespacedKey.class));
        doCallRealMethod().when(player).undiscoverRecipe(nullable(NamespacedKey.class));
        doAnswer(call -> {
            NamespacedKey key = call.getArgument(0);
            Preconditions.checkArgument(key != null, "recipe cannot be null");
            return host.api.playerRecipe(id, RustApiBridge.RecipeAction.HAS, key.asString(), null);
        }).when(player).hasDiscoveredRecipe(nullable(NamespacedKey.class));
        doAnswer(call -> host.api.playerRecipeKeys(id).stream()
            .map(NamespacedKey::fromString).collect(Collectors.toUnmodifiableSet())).when(player).getDiscoveredRecipes();

        doAnswer(call -> getRespawn(host, id)).when(player).getRespawnLocation(anyBoolean());
        doCallRealMethod().when(player).getRespawnLocation();
        doCallRealMethod().when(player).getBedSpawnLocation();
        doAnswer(call -> getRespawn(host, id)).when(player).getPotentialRespawnLocation();
        doAnswer(call -> {
            setRespawn(host, player, call.getArgument(0), call.getArgument(1));
            return null;
        }).when(player).setRespawnLocation(nullable(Location.class), anyBoolean());
        doCallRealMethod().when(player).setRespawnLocation(nullable(Location.class));
        doCallRealMethod().when(player).setBedSpawnLocation(nullable(Location.class));
        doCallRealMethod().when(player).setBedSpawnLocation(nullable(Location.class), anyBoolean());
    }

    private static int changeRecipes(LiveHost host, CraftPlayer player, Collection<NamespacedKey> keys, boolean discover) {
        int id = player.getEntityId();
        // Craft converts the entire collection before awarding or removing any recipe.
        var validated = List.copyOf(keys);
        host.api.checkPlayerOwner(id);
        var action = discover ? RustApiBridge.RecipeAction.DISCOVER : RustApiBridge.RecipeAction.UNDISCOVER;
        int count = 0;
        for (var key : validated) {
            if (host.api.playerRecipe(id, action, key.asString(),
                discover ? notify -> RecipeEvents.discover(host, player, key, notify == 1) : null)) {
                count++;
            }
        }
        return count;
    }

    private static Location getRespawn(LiveHost host, int id) {
        var point = host.api.playerRespawn(id);
        // Canvas's synchronous getter reads the saved point for both validation modes.
        var level = point == null ? null : host.worlds.level(point.dimension());
        return level == null ? null : new Location(level.world,
            point.x(), point.y(), point.z(), point.yaw(), point.pitch());
    }

    static CompletableFuture<Optional<Location>> lookup(LiveHost host, Player player, boolean validate) {
        if (!host.ownsEntity(player)) {
            var result = new CompletableFuture<Optional<Location>>();
            Runnable retired = () -> result.complete(Optional.empty());
            if (!player.getScheduler().execute(host.consoleOwner, () -> {
                try {
                    lookupOwned(host, player, validate).whenComplete((location, error) -> {
                        if (error != null) result.completeExceptionally(error);
                        else result.complete(location);
                    });
                } catch (Throwable error) {
                    result.completeExceptionally(error);
                }
            }, retired, 1L)) retired.run();
            return result;
        }
        return lookupOwned(host, player, validate);
    }

    private static CompletableFuture<Optional<Location>> lookupOwned(LiveHost host, Player player, boolean validate) {
        var point = host.api.playerRespawn(player.getEntityId());
        var level = point == null ? null : host.worlds.level(point.dimension());
        if (level == null) return CompletableFuture.completedFuture(Optional.empty());
        var world = (CraftWorld) level.world;
        var data = LevelData.RespawnData.of(world.getHandle().dimension(),
            new BlockPos(point.x(), point.y(), point.z()), point.yaw(), point.pitch());
        return lookup(host, world, new ServerPlayer.RespawnConfig(data, point.forced()), validate);
    }

    static CompletableFuture<Optional<Location>> lookup(LiveHost host, CraftWorld world,
                                                        ServerPlayer.RespawnConfig config, boolean validate) {
        var data = config.respawnData();
        var pos = data.pos();
        if (!validate) return CompletableFuture.completedFuture(Optional.of(
            new Location(world, pos.getX(), pos.getY(), pos.getZ(), data.yaw(), data.pitch())));
        int x = pos.getX() >> 4, z = pos.getZ() >> 4;
        var result = new CompletableFuture<Optional<Location>>();
        Runnable resolve = () -> {
            try {
                if (!host.owns(world, x, z) || !world.isChunkLoaded(x, z)) {
                    result.complete(Optional.empty());
                    return;
                }
                result.complete(ServerPlayer.findRespawnAndUseSpawnBlock(world.getHandle(), config, false)
                    .map(found -> new Location(world, found.position().x, found.position().y,
                        found.position().z, found.yaw(), found.pitch())));
            } catch (Throwable error) {
                result.completeExceptionally(error);
            }
        };
        try {
            if (!world.isChunkLoaded(x, z)) {
                host.worlds.chunkAsync(host.worlds.index(world), x, z, true, false, loaded -> {
                    if (loaded) resolve.run();
                    else result.complete(Optional.empty());
                });
            } else if (host.owns(world, x, z)) resolve.run();
            else host.scheduler.execute(host.consoleOwner, world, x, z, resolve);
        } catch (Throwable error) {
            result.completeExceptionally(error);
        }
        return result;
    }

    private static RustApiBridge.RespawnPoint point(LiveHost host, Location location, boolean forced) {
        location.checkFinite();
        return new RustApiBridge.RespawnPoint(host.worlds.index(location.getWorld()),
            location.getBlockX(), location.getBlockY(), location.getBlockZ(),
            Mth.wrapDegrees(location.getYaw()), Mth.clamp(location.getPitch(), -90F, 90F), forced);
    }

    @SuppressWarnings("removal")
    private static void setRespawn(LiveHost host, CraftPlayer player, Location location, boolean forced) {
        int id = player.getEntityId();
        host.api.checkPlayerOwner(id);
        var proposed = location == null ? null : point(host, location, forced);
        var block = proposed == null ? null : new Location(location.getWorld(), proposed.x(), proposed.y(),
            proposed.z(), proposed.yaw(), proposed.pitch());
        var legacy = new PlayerSpawnChangeEvent(player, block, proposed != null && forced,
            PlayerSpawnChangeEvent.Cause.PLUGIN);
        host.manager.callEvent(legacy);
        var event = new PlayerSetSpawnEvent(player, PlayerSetSpawnEvent.Cause.PLUGIN,
            legacy.getNewSpawn(), legacy.isForced(), false, null);
        event.setCancelled(legacy.isCancelled());
        host.manager.callEvent(event);
        if (event.isCancelled()) return;
        var edited = event.getLocation();
        host.api.setPlayerRespawn(id, edited == null ? proposed : point(host, edited, event.isForced()));
        if (edited != null && event.willNotifyPlayer() && event.getNotification() != null) {
            player.sendMessage(event.getNotification());
        }
    }
}
