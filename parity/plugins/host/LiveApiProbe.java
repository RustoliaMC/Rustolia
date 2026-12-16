import java.net.Socket;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import net.kyori.adventure.text.Component;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.game.ClientboundAddEntityPacket;
import net.minecraft.network.protocol.game.ClientboundBlockChangedAckPacket;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundChangeDifficultyPacket;
import net.minecraft.network.protocol.game.ClientboundGameEventPacket;
import net.minecraft.network.protocol.game.ClientboundRemoveEntitiesPacket;
import net.minecraft.network.protocol.game.ClientboundSetHealthPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Difficulty;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.Server;
import org.bukkit.block.Furnace;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.inventory.ItemStack;

final class LiveApiProbe {
    private static final BlockPos FURNACE = new BlockPos(41, 64, 40);
    private static final BlockPos EDIT = new BlockPos(42, 63, 40);
    private static final int SLOT = 40;
    private static final String MESSAGE = "Rust bridge says héllo";
    private static final String BROADCAST = "Rust bridge user broadcast";
    private static final String COMPONENT_BROADCAST = "Rust bridge component broadcast";
    private static final String PERMITTED_BROADCAST = "Rust bridge permitted broadcast";
    private static final String LEGACY_BROADCAST = "Rust bridge legacy broadcast";
    private static final String CONSOLE_BROADCAST = "Rust bridge console broadcast";
    private static final String DENIED_BROADCAST = "Rust bridge denied broadcast";
    private static volatile boolean previewVerified;

    private static void expectFailure(Class<? extends RuntimeException> expected, Runnable write) {
        try {
            write.run();
        } catch (RuntimeException failure) {
            if (expected.isInstance(failure)) return;
            throw new AssertionError("Expected " + expected.getSimpleName(), failure);
        }
        throw new AssertionError("Expected " + expected.getSimpleName());
    }

    static void verifyPreview(LiveHost host, Player player, BlockPos pos, int proposed) {
        if (!pos.equals(FURNACE)) return;
        var api = host.api;
        int dimension = host.worlds.index(player.getWorld());
        int stone = api.blockStateId("stone");
        if (stone < 0 || api.blockStateAt(dimension, pos.getX(), pos.getY(), pos.getZ()) != proposed
            || api.blockSet(dimension, EDIT.getX(), EDIT.getY(), EDIT.getZ(), stone) != -1
            || api.removeEntity(dimension, Integer.MAX_VALUE) != -1) {
            throw new AssertionError("Live block placement preview must be read-only");
        }
        expectFailure(UnsupportedOperationException.class, () -> player.getWorld()
            .getBlockAt(EDIT.getX(), EDIT.getY(), EDIT.getZ()).setType(Material.STONE, false));
        expectFailure(UnsupportedOperationException.class, () -> player.getWorld()
            .spawnEntity(player.getLocation(), EntityType.SHEEP));
        expectFailure(IllegalStateException.class, () -> player.getWorld()
            .spawnEntity(player.getLocation().add(50_000, 0, 0), EntityType.SHEEP));
        var world = player.getWorld();
        var stack = new ItemStack(Material.EMERALD, 2);
        expectFailure(UnsupportedOperationException.class, () -> world.dropItem(player.getLocation(), stack));
        expectFailure(UnsupportedOperationException.class, () -> world.dropItemNaturally(player.getLocation(), stack));
        expectFailure(IllegalStateException.class, () -> world.dropItem(player.getLocation().add(50_000, 0, 0), stack));
        expectFailure(UnsupportedOperationException.class, () -> world.strikeLightningEffect(player.getLocation()));
        previewVerified = true;
    }

    @SuppressWarnings("deprecation")
    private static void verifyBroadcasts(Player player) {
        var permission = "bridge.paper";
        var admin = Server.BROADCAST_CHANNEL_ADMINISTRATIVE;
        var online = Bukkit.getOnlinePlayers();
        var console = Bukkit.getConsoleSender();
        int users = (int) online.stream().filter(p -> p.hasPermission(Server.BROADCAST_CHANNEL_USERS)).count();
        int permitted = (int) online.stream().filter(p -> p.hasPermission(permission)).count();
        if (!player.hasPermission(permission) || player.hasPermission(admin)
            || !console.hasPermission(Server.BROADCAST_CHANNEL_USERS) || !console.hasPermission(admin)) {
            throw new AssertionError("Unexpected broadcast fixture permissions");
        }
        var counts = java.util.List.of(
            Bukkit.broadcastMessage(BROADCAST),
            Bukkit.broadcast(Component.text(COMPONENT_BROADCAST)),
            Bukkit.broadcast(Component.text(PERMITTED_BROADCAST), permission),
            Bukkit.broadcast("§a" + LEGACY_BROADCAST, permission),
            Bukkit.broadcast(Component.text(CONSOLE_BROADCAST), admin),
            Bukkit.broadcast(Component.text(DENIED_BROADCAST), "bridge.missing"));
        var expected = java.util.List.of(users + 1, users + 1, permitted + 1, permitted + 1, 1, 0);
        if (!counts.equals(expected)) {
            throw new AssertionError("Broadcast counts " + counts + " expected " + expected);
        }
    }

    private static int[] verifyLightning(LiveHost host, Location at) {
        var world = at.getWorld();
        expectFailure(IllegalArgumentException.class, () -> world.strikeLightning(null));
        expectFailure(IllegalArgumentException.class, () -> world.strikeLightningEffect(new Location(null, 0, 64, 0)));
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> world.strikeLightning(at));
            expectFailure(IllegalStateException.class, () -> world.strikeLightningEffect(at));
        }).join();

        var plugin = host.manager.getPlugin("BridgePaper");
        var listener = new Listener() {};
        var events = new java.util.HashMap<Integer, Boolean>();
        host.manager.registerEvent(LightningStrikeEvent.class, listener, EventPriority.NORMAL, (ignored, event) -> {
            var strike = (LightningStrikeEvent) event;
            if (strike.getCause() == LightningStrikeEvent.Cause.CUSTOM && strike.getWorld() == world) {
                var bolt = strike.getLightning();
                events.put(bolt.getEntityId(), bolt.isEffect());
            }
        }, plugin);
        try {
            var realAt = at.clone().add(0, 14, 0);
            var effect = world.strikeLightningEffect(at);
            var real = world.strikeLightning(realAt);
            checkLightning(effect, at, true);
            checkLightning(real, realAt, false);
            if (effect.getEntityId() == real.getEntityId()
                || !Boolean.TRUE.equals(events.get(effect.getEntityId()))
                || !Boolean.FALSE.equals(events.get(real.getEntityId()))) {
                throw new AssertionError("Missing custom lightning events");
            }
            return new int[]{effect.getEntityId(), real.getEntityId()};
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static void checkLightning(LightningStrike bolt, Location at, boolean effect) {
        if (bolt.getEntityId() <= 0 || bolt.isEffect() != effect || bolt.getWorld() != at.getWorld()
            || bolt.getType() != EntityType.LIGHTNING_BOLT
            || !bolt.getLocation().toVector().equals(at.toVector())) {
            throw new AssertionError("Unexpected lightning view");
        }
    }

    static void verify(LiveHost host, Player player) {
        if (!previewVerified) throw new AssertionError("Missing live block placement preview");
        var api = host.api;
        var worlds = host.worlds;
        var location = player.getLocation();
        int dimension = worlds.index(location.getWorld());
        int x = location.getBlockX(), y = location.getBlockY(), z = location.getBlockZ();
        int state = api.blockStateId("minecraft:oak_log[axis=y]");
        int block = api.blockStateAt(dimension, x, y, z);
        int registry = api.registryId("minecraft:block", "minecraft:stone");
        double health = api.playerHealth(player.getEntityId());
        if (state != Block.getId(Blocks.OAK_LOG.defaultBlockState())
            || block != worlds.level(dimension).stateIdAt(x, y, z)
            || registry != BuiltInRegistries.BLOCK.getId(Blocks.STONE)
            || !Double.isFinite(health) || health != player.getHealth()) {
            throw new AssertionError("Live Rust plugin API mismatch " + state + "/" + block + "/" + registry + "/" + health);
        }
        int flags = api.configFlags();
        if (flags != Integer.getInteger("rustolia.probe.configFlags", RustApiBridge.CACHE_ENTITY_TYPES)) {
            throw new AssertionError("Unexpected live Canvas config flags " + flags);
        }
        int before = host.entityTypes.lookups();
        var first = host.entityTypes.toBukkit(EntityTypes.COW);
        var second = host.entityTypes.toBukkit(EntityTypes.COW);
        int expectedLookups = (flags & RustApiBridge.CACHE_ENTITY_TYPES) != 0 ? 1 : 2;
        if (first != EntityType.COW || first != second || host.entityTypes.lookups() - before != expectedLookups) {
            throw new AssertionError("Entity type lookup did not honor the live cache setting");
        }

        var world = location.getWorld();
        if (!world.getNearbyEntities(location, 4, 4, 4).contains(player)
            || !world.getNearbyPlayers(location.clone().add(4, 0, 0), 4, 0, 0).contains(player)
            || world.getNearbyPlayers(location.clone().add(0, 5, 0), 4, 4, 4).contains(player)) {
            throw new AssertionError("Unexpected nearby player results");
        }
        expectFailure(IllegalArgumentException.class, () -> world.getNearbyEntities(null, 4, 4, 4));
        expectFailure(IllegalArgumentException.class, () -> world.getNearbyPlayers(location, 4, Double.NaN, 4));
        expectFailure(IllegalArgumentException.class, () -> world.getNearbyEntities(location, -1, 4, 4));
        expectFailure(UnsupportedOperationException.class,
            () -> world.getNearbyPlayers(location, 4, 4, 4, p -> true));
        for (var otherWorld : worlds.list()) {
            if (otherWorld == world) continue;
            var otherLocation = new org.bukkit.Location(otherWorld, location.getX(), location.getY(), location.getZ());
            if (otherWorld.getNearbyPlayers(otherLocation, 4, 4, 4).contains(player)) {
                throw new AssertionError("Nearby player query crossed dimensions");
            }
            expectFailure(IllegalArgumentException.class, () -> world.getNearbyEntities(otherLocation, 4, 4, 4));
            expectFailure(IllegalStateException.class, () -> otherWorld.getHighestBlockYAt(otherLocation));
            expectFailure(IllegalStateException.class, () -> otherWorld.getBlockAt(otherLocation).setType(Material.STONE, false));
            expectFailure(IllegalStateException.class, () -> otherWorld.dropItem(otherLocation, new ItemStack(Material.DIAMOND)));
            expectFailure(IllegalStateException.class, () -> otherWorld.strikeLightningEffect(otherLocation));
            expectFailure(IllegalStateException.class, () -> otherWorld.setDifficulty(Difficulty.HARD));
        }
        var spawnLocation = location.clone().add(1, 2, 0);
        int[] bolts = verifyLightning(host, spawnLocation);
        verifyBroadcasts(player);
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> world.spawnEntity(spawnLocation, EntityType.SHEEP))).join();
        var sheep = world.spawnEntity(spawnLocation, EntityType.SHEEP);
        if (sheep.getEntityId() <= 0 || sheep.getType() != EntityType.SHEEP
            || sheep.getWorld() != world || !spawnLocation.equals(sheep.getLocation())) {
            throw new AssertionError("Unexpected live sheep handle");
        }
        if (sheep.isDead() || !sheep.isValid()) throw new AssertionError("New sheep is not live");
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class, sheep::remove)).join();
        if (sheep.isDead() || !sheep.isValid()) throw new AssertionError("Off-owner removal changed the sheep");

        var emeralds = new ItemStack(Material.EMERALD, 2);
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(null, emeralds));
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(spawnLocation, null));
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(spawnLocation, new ItemStack(Material.AIR)));
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(new Location(null, x, y, z), emeralds));
        var namedEmerald = emeralds.clone();
        namedEmerald.editMeta(meta -> meta.customName(net.kyori.adventure.text.Component.text("Named emerald")));
        expectFailure(UnsupportedOperationException.class, () -> world.dropItem(spawnLocation, namedEmerald));
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> world.dropItem(spawnLocation, emeralds));
            expectFailure(IllegalStateException.class, () -> world.dropItemNaturally(spawnLocation, emeralds));
        }).join();
        var dropped = world.dropItem(spawnLocation, emeralds);
        if (dropped.getEntityId() <= 0 || dropped.getType() != EntityType.ITEM || dropped.getWorld() != world
            || !spawnLocation.equals(dropped.getLocation()) || !emeralds.equals(dropped.getItemStack())) {
            throw new AssertionError("Unexpected live item handle");
        }
        dropped.getItemStack().setAmount(1);
        if (dropped.getItemStack().getAmount() != 2) throw new AssertionError("Item snapshot leaked a mutable stack");
        expectFailure(UnsupportedOperationException.class, () -> dropped.setItemStack(emeralds));
        var natural = world.dropItemNaturally(spawnLocation, new ItemStack(Material.DIAMOND));
        var scattered = natural.getLocation().subtract(spawnLocation);
        if (natural.getEntityId() <= 0 || natural.getEntityId() == dropped.getEntityId()
            || Math.abs(scattered.getX()) > 0.25 || Math.abs(scattered.getY() + 0.125) > 0.25
            || Math.abs(scattered.getZ()) > 0.25 || scattered.lengthSquared() == 0) {
            throw new AssertionError("Unexpected natural item drop " + scattered);
        }

        var furnace = world.getBlockAt(FURNACE.getX(), FURNACE.getY(), FURNACE.getZ());
        var configured = (Furnace) furnace.getState();
        var captured = (Furnace) furnace.getState(true);
        var live = (Furnace) furnace.getState(false);
        if (configured.isSnapshot() != ((flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0)
            || !captured.isSnapshot() || live.isSnapshot() || captured.getCookTime() != live.getCookTime()) {
            throw new AssertionError("Furnace state did not honor snapshot defaults and overrides");
        }

        int editX = EDIT.getX(), editY = EDIT.getY(), editZ = EDIT.getZ();
        var editLocation = new Location(world, editX, editY, editZ);
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> world.getHighestBlockYAt(editX, editZ));
            expectFailure(IllegalStateException.class, () -> world.getHighestBlockAt(editLocation));
        }).join();
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockYAt((Location) null));
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockAt(new Location(null, editX, editY, editZ)));
        if (world.getHighestBlockYAt(editX, editZ) != editY || world.getHighestBlockYAt(editLocation) != editY
            || world.getHighestBlockAt(editX, editZ).getY() != editY
            || world.getHighestBlockAt(editLocation).getType() != Material.GRASS_BLOCK) {
            throw new AssertionError("Unexpected highest block in the flat world");
        }
        int offOwner = CompletableFuture.supplyAsync(() -> api.blockSet(dimension, editX, editY, editZ, state)).join();
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> world.getBlockAt(editX, editY, editZ).setType(Material.OAK_LOG, false))).join();
        var edit = world.getBlockAt(editX, editY, editZ);
        expectFailure(UnsupportedOperationException.class, () -> edit.setType(Material.OAK_LOG, true));
        expectFailure(UnsupportedOperationException.class, () -> edit.setType(Material.OAK_LOG));
        expectFailure(UnsupportedOperationException.class, () -> furnace.setType(Material.OAK_LOG, false));
        edit.setType(Material.OAK_LOG, false);
        if (offOwner != -2
            || api.blockSet(dimension, FURNACE.getX(), FURNACE.getY(), FURNACE.getZ(), state) != -1
            || api.blockSet(dimension, editX, editY, editZ, state) != 0
            || world.getHighestBlockAt(editX, editZ).getType() != Material.OAK_LOG) {
            throw new AssertionError("Unexpected live block write status");
        }
        var birch = Blocks.BIRCH_LOG.defaultBlockState().asBlockData();
        expectFailure(UnsupportedOperationException.class, () -> edit.setBlockData(birch, true));
        expectFailure(UnsupportedOperationException.class, () -> edit.setBlockData(birch));
        edit.setBlockData(birch, false);
        if (!edit.getBlockData().equals(birch)) throw new AssertionError("Live BlockData write did not persist");

        int id = player.getEntityId();
        if (api.playerHasPermission(id, "bridge.paper") != 1
            || api.playerHasPermission(id, "bridge.missing") != 0
            || api.playerHasPermission(id, "é".repeat(129)) >= 0
            || api.playerHasPermission(Integer.MAX_VALUE, "bridge.paper") >= 0
            || api.playerSendMessage(Integer.MAX_VALUE, MESSAGE) != 0
            || api.playerSendMessage(id, "é".repeat(4097)) >= 0
            || api.playerSendMessage(id, MESSAGE + " " + sheep.getEntityId() + " " + dropped.getEntityId()
                + " " + natural.getEntityId() + " " + bolts[0] + " " + bolts[1]) != 1
            || api.playerSetGameMode(Integer.MAX_VALUE, 0) != 0
            || api.playerSetGameMode(id, 4) >= 0
            || api.playerSetItem(Integer.MAX_VALUE, SLOT, "minecraft:diamond", 3) != 0
            || api.playerSetItem(id, SLOT, "minecraft:diamond", 65) != -1) {
            throw new AssertionError("Unexpected live player API status");
        }
        expectFailure(IllegalArgumentException.class, () -> player.setGameMode(null));
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> player.setGameMode(GameMode.ADVENTURE))).join();
        player.setGameMode(GameMode.ADVENTURE);
        var inventory = player.getInventory();
        var diamonds = new ItemStack(Material.DIAMOND, 3);
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> inventory.setItemInOffHand(diamonds))).join();
        var named = new ItemStack(Material.DIAMOND);
        named.editMeta(meta -> meta.customName(net.kyori.adventure.text.Component.text("Named diamond")));
        expectFailure(UnsupportedOperationException.class, () -> inventory.setItem(0, named));
        inventory.setItemInOffHand(diamonds);
        inventory.clear(SLOT);
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> player.setHealth(14.0));
            expectFailure(IllegalStateException.class, () -> player.setFoodLevel(12));
            expectFailure(IllegalStateException.class, () -> player.setSaturation(3.5f));
            expectFailure(IllegalStateException.class, () -> player.setExhaustion(1.25f));
        }).join();
        expectFailure(IllegalArgumentException.class, () -> player.setHealth(player.getMaxHealth() + 1));
        expectFailure(IllegalArgumentException.class, () -> player.setHealth(Double.NaN));
        expectFailure(IllegalArgumentException.class, () -> player.setSaturation(Float.NaN));
        expectFailure(IllegalArgumentException.class, () -> player.setExhaustion(Float.POSITIVE_INFINITY));
        expectFailure(UnsupportedOperationException.class, () -> player.setHealth(0.0));
        player.setHealth(14.0);
        player.setFoodLevel(12);
        player.setSaturation(3.5f);
        player.setExhaustion(1.25f);

        // Let the tracker pair the sheep and the owner's mailbox apply the queued edits.
        var plugin = host.manager.getPlugin("BridgePaper");
        expectFailure(IllegalArgumentException.class, () -> world.setDifficulty(null));
        expectFailure(IllegalStateException.class, () -> world.setDifficulty(Difficulty.HARD));
        host.scheduler.execute(plugin, () -> {
            world.setDifficulty(Difficulty.HARD);
            if (world.getDifficulty() != Difficulty.HARD) {
                throw new AssertionError("Difficulty getter did not reflect the global update");
            }
        });
        player.getScheduler().runDelayed(plugin, task -> {
            if (player.getHealth() != 14.0 || player.getFoodLevel() != 12
                || player.getSaturation() != 3.5f || player.getExhaustion() != 1.25f) {
                throw new AssertionError("Player getters did not reflect the vitals edits");
            }
            sheep.remove();
            if (!sheep.isDead() || sheep.isValid()) throw new AssertionError("Removed sheep is still live");
            sheep.remove();
            net.minecraft.server.Bootstrap.realStdoutPrintln("RUSTOLIA LIVE API VERIFIED");
        }, null, 20);
    }

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        boolean setup = args.length == 2 && args[1].equals("setup");
        int port = Integer.parseInt(args[0]);
        var spawn = new Vec3(40.5, 64, 40.5);
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, setup ? "BridgeSetup" : "BridgeProbe", null);
            client.accept(client.join(spawn));
            if (setup) {
                client.give(36, Items.FURNACE, 1);
                var hit = new BlockHitResult(Vec3.atBottomCenterOf(FURNACE), Direction.UP, FURNACE.below(), false);
                client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 1));
                while (true) {
                    if (client.receivePlayPacket() instanceof ClientboundBlockChangedAckPacket ack && ack.sequence() == 1) return;
                }
            }
            boolean changedMode = false, oak = false, birch = false, set = false, cleared = false;
            boolean vitals = false, hard = false;
            int sheepId = -1, droppedId = -1, naturalId = -1;
            int effectId = -1, strikeId = -1;
            var itemSpawns = new HashSet<Integer>();
            var lightningSpawns = new HashSet<Integer>();
            var broadcasts = new HashSet<String>();
            var expectedBroadcasts = Set.of(BROADCAST, COMPONENT_BROADCAST, PERMITTED_BROADCAST, LEGACY_BROADCAST);
            var sheepSpawns = new HashSet<Integer>();
            var sheepRemovals = new HashSet<Integer>();
            while (!changedMode || !oak || !birch || !cleared || !vitals || !hard || !sheepRemovals.contains(sheepId)
                || !itemSpawns.contains(droppedId) || !itemSpawns.contains(naturalId)
                || !lightningSpawns.contains(effectId) || !lightningSpawns.contains(strikeId)
                || !broadcasts.containsAll(expectedBroadcasts)) {
                var packet = client.receivePlayPacket();
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.SHEEP && add.getId() > 0) {
                    sheepSpawns.add(add.getId());
                }
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.ITEM && add.getId() > 0) {
                    itemSpawns.add(add.getId());
                }
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.LIGHTNING_BOLT
                    && add.getId() > 0) {
                    lightningSpawns.add(add.getId());
                }
                if (packet instanceof ClientboundChangeDifficultyPacket change
                    && change.difficulty() == net.minecraft.world.Difficulty.HARD && !change.locked()) {
                    hard = true;
                }
                if (packet instanceof ClientboundRemoveEntitiesPacket gone) {
                    for (int removed : gone.entityIds()) {
                        if (sheepSpawns.contains(removed)) sheepRemovals.add(removed);
                    }
                }
                if (packet instanceof ClientboundSetHealthPacket health
                    && health.getHealth() == 14.0f && health.getFood() == 12 && health.getSaturation() == 3.5f) {
                    vitals = true;
                }
                if (packet instanceof ClientboundSystemChatPacket chat && !chat.overlay()) {
                    var message = chat.content().getString();
                    if (message.equals(CONSOLE_BROADCAST) || message.equals(DENIED_BROADCAST)) {
                        throw new AssertionError("Received a broadcast without its permission");
                    }
                    if (expectedBroadcasts.contains(message)) broadcasts.add(message);
                    if (message.startsWith(MESSAGE + " ")) {
                        var ids = message.substring(MESSAGE.length() + 1).split(" ");
                        sheepId = Integer.parseInt(ids[0]);
                        droppedId = Integer.parseInt(ids[1]);
                        naturalId = Integer.parseInt(ids[2]);
                        effectId = Integer.parseInt(ids[3]);
                        strikeId = Integer.parseInt(ids[4]);
                    }
                }
                if (packet instanceof ClientboundGameEventPacket event
                    && event.getEvent() == ClientboundGameEventPacket.CHANGE_GAME_MODE) {
                    if (event.getParam() != 2) throw new AssertionError("Unexpected game mode " + event.getParam());
                    changedMode = true;
                }
                if (packet instanceof ClientboundBlockUpdatePacket update && update.getPos().equals(EDIT)) {
                    if (!oak && update.getBlockState().equals(Blocks.OAK_LOG.defaultBlockState())) oak = true;
                    else if (oak && !birch && update.getBlockState().equals(Blocks.BIRCH_LOG.defaultBlockState())) birch = true;
                    else throw new AssertionError("Unexpected live block update " + update.getBlockState());
                }
                if (packet instanceof ClientboundSetPlayerInventoryPacket slot && slot.slot() == SLOT) {
                    var stack = slot.contents();
                    if (!set && stack.is(Items.DIAMOND) && stack.getCount() == 3 && stack.getComponentsPatch().isEmpty()) set = true;
                    else if (set && !cleared && stack.isEmpty()) cleared = true;
                    else throw new AssertionError("Unexpected live slot update " + stack);
                }
            }
        }
    }
}
