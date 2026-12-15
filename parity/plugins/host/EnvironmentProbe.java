import com.destroystokyo.paper.event.player.PlayerSetSpawnEvent;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.block.bed.BedEnterProblem;
import io.papermc.paper.block.bed.BedRuleResult;
import io.papermc.paper.event.player.PlayerBedFailEnterEvent;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.properties.BedPart;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.data.Levelled;
import org.bukkit.block.data.type.Snow;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Pig;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockFormEvent;
import org.bukkit.event.block.CauldronLevelChangeEvent;
import org.bukkit.event.block.EntityBlockFormEvent;
import org.bukkit.event.block.LeavesDecayEvent;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import org.bukkit.event.entity.EntityTransformEvent;
import org.bukkit.event.player.PlayerBedEnterEvent;
import org.bukkit.event.player.PlayerBedLeaveEvent;
import org.bukkit.event.player.PlayerSpawnChangeEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Exercise the host decoder and Paper listener dispatch without a native
 * connection or waiting for random ticks. */
final class EnvironmentProbe {
    private static void bind(LiveHost host, String name, Object value) throws Exception {
        var field = LiveHost.class.getDeclaredField(name);
        field.setAccessible(true);
        field.set(host, value);
    }

    static void run(PluginManager manager, Player player) throws Exception {
        var host = mock(PluginLauncher.class);
        var blocks = mock(RustWorld.class, CALLS_REAL_METHODS);
        var world = mock(World.class);
        when(world.getMinHeight()).thenReturn(-64);
        when(world.getMaxHeight()).thenReturn(320);
        when(world.getEnvironment()).thenReturn(World.Environment.NORMAL);
        PluginProbe.field(blocks, "world", world);
        bind(host, "blocks", blocks);
        bind(host, "manager", manager);
        var inEvent = ThreadLocal.withInitial(() -> false);
        bind(host, "inEvent", inEvent);
        when(host.environment(anyInt(), any(byte[].class), anyInt())).thenCallRealMethod();
        when(host.isPrimaryThread()).thenCallRealMethod();
        when(host.owns(0, 0)).thenReturn(true);
        doCallRealMethod().when(host).owns(any(World.class), anyInt(), anyInt());
        var levels = mock(MountedWorlds.class);
        bind(host, "worlds", levels);
        when(levels.mounted()).thenReturn(7);
        when(levels.world(0)).thenReturn(world);
        var nether = mock(World.class);
        when(nether.getName()).thenReturn("fixture_nether");
        when(nether.getKey()).thenReturn(org.bukkit.NamespacedKey.minecraft("the_nether"));
        when(nether.getEnvironment()).thenReturn(World.Environment.NETHER);
        when(nether.getCoordinateScale()).thenReturn(8.0);
        when(nether.getMaxHeight()).thenReturn(256);
        when(levels.world(1)).thenReturn(nether);
        var end = mock(World.class);
        when(end.getName()).thenReturn("fixture_the_end");
        when(end.getKey()).thenReturn(org.bukkit.NamespacedKey.minecraft("the_end"));
        when(end.getEnvironment()).thenReturn(World.Environment.THE_END);
        when(end.getMaxHeight()).thenReturn(256);
        when(levels.world(2)).thenReturn(end);
        PluginProbe.field(host, "regions", mock(CanvasRegions.class));
        PluginProbe.field(host, "actors", new java.util.concurrent.ConcurrentHashMap<>());
        when(host.ownsEntity(any())).thenCallRealMethod();
        var block = mock(org.bukkit.block.Block.class);
        when(world.getBlockAt(0, 0, 0)).thenReturn(block);
        cauldrons(host, block, world, player);
        FireProbe.run(host);
        decay(host, block);
        formation(host, block);
        portal(host, world);
        weaving(host, block);
        slimeSplit(host);
        slimeSpawn(host);
        conversions(host);
        GrowthProbe.run(host, player);
        PortalCreationProbe.run(host);
        FallingProbe.run(host);
        beds(host, world);
        spawnChanges(host, world);
        HopperProbe.run(host);
        SignProbe.run(host);
        LecternProbe.run(host);
        InteractProbe.run(host);
        AnimalProbe.run(host);
        LaunchProbe.run(host);
        SplashProbe.run(host);
        CombatProbe.run(host);
        EffectProbe.run(host);
        RecipeProbe.run(host);
        if (inEvent.get()) throw new AssertionError("Leaked environment callback");
    }

    private static void conversions(LiveHost host) {
        var transforms = new AtomicInteger();
        var spawns = new AtomicInteger();
        host.manager.registerEvent(EntityTransformEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityTransformEvent)raw;
                var source = event.getEntity();
                var next = event.getTransformedEntity();
                boolean frozen = transforms.get() < 2;
                if (event.getTransformReason() != (frozen ? EntityTransformEvent.TransformReason.FROZEN
                        : EntityTransformEvent.TransformReason.DROWNED)
                    || source.getType() != (frozen ? org.bukkit.entity.EntityType.SKELETON : org.bukkit.entity.EntityType.HUSK)
                    || next.getType() != (frozen ? org.bukkit.entity.EntityType.STRAY : org.bukkit.entity.EntityType.ZOMBIE)
                    || source.getEntityId() != 801 || next.getEntityId() != 802
                    || event.getTransformedEntities().size() != 1 || !host.isPrimaryThread()
                    || !host.ownsEntity(source) || !host.ownsEntity(next)
                    || !source.isValid() || !source.isInWorld() || next.isValid() || next.isInWorld()) return;
                event.setCancelled(transforms.incrementAndGet() % 2 == 1);
            }, host.manager.getPlugin("Foundation"));
        host.manager.registerEvent(CreatureSpawnEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                boolean frozen = spawns.get() < 2;
                if (!(raw instanceof CreatureSpawnEvent event) || event.getSpawnReason() !=
                        (frozen ? CreatureSpawnEvent.SpawnReason.FROZEN : CreatureSpawnEvent.SpawnReason.DROWNED)) return;
                var next = event.getEntity();
                if (next.getType() != (frozen ? org.bukkit.entity.EntityType.STRAY : org.bukkit.entity.EntityType.ZOMBIE)
                    || !host.ownsEntity(next) || next.isValid() || next.isInWorld()
                    || next.getEntitySpawnReason() != event.getSpawnReason()
                    || next.getHealth() != 20 || next.getEntityId() != 802) return;
                event.setCancelled(spawns.incrementAndGet() % 2 == 1);
            }, host.manager.getPlugin("Foundation"));
        for (boolean frozen : new boolean[] {true, false}) {
            var data = ByteBuffer.allocate(ConversionEvents.LENGTH);
            for (int id : new int[] {801, 802}) {
                var kind = id == 801 ? (frozen ? EntityTypes.SKELETON : EntityTypes.HUSK)
                    : (frozen ? EntityTypes.STRAY : EntityTypes.ZOMBIE);
                data.putInt(id).putLong(5).putLong(id).putInt(BuiltInRegistries.ENTITY_TYPE.getId(kind))
                    .putDouble(1).putDouble(64).putDouble(1)
                    .putDouble(0).putDouble(0).putDouble(0)
                    .putFloat(0).putFloat(0).putFloat(id == 801 ? 4 : 20);
            }
            for (int action : new int[] {72, 73}) {
                if (!"cancel".equals(host.environment(action, data.array(), data.capacity()))
                    || !"allow".equals(host.environment(action, data.array(), data.capacity()))) {
                    throw new AssertionError("Conversion stage " + action);
                }
            }
            data.putInt(Integer.BYTES + MobSnapshot.LENGTH, 801);
            if (!"cancel".equals(host.environment(72, data.array(), data.capacity()))
                || MobSnapshot.current.get() != null || ConversionEvents.candidate.get() != null) {
                throw new AssertionError("Conversion identities");
            }
        }
        if (transforms.get() != 4 || spawns.get() != 4) throw new AssertionError("Conversion event counts");
        System.out.println("CONVERSION PROBE frozen and drowned, both vetoes and candidate lifetime");
    }

    private static void slimeSpawn(LiveHost host) {
        var seen = new ArrayList<CreatureSpawnEvent.SpawnReason>();
        host.manager.registerEvent(CreatureSpawnEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (!(raw instanceof CreatureSpawnEvent event)) return;
                if (!(event.getEntity() instanceof org.bukkit.entity.Slime slime) || slime.getEntityId() != 792
                    || !host.isPrimaryThread() || !host.ownsEntity(slime) || slime.isDead() || slime.isInWorld()
                    || slime.isValid() || slime.getSize() != 2 || slime.getHealth() != 4
                    || slime.getEntitySpawnReason() != event.getSpawnReason()
                    || slime.fromMobSpawner() != (event.getSpawnReason() == CreatureSpawnEvent.SpawnReason.SPAWNER)) return;
                seen.add(event.getSpawnReason());
                event.setCancelled(seen.size() % 2 == 1);
            }, host.manager.getPlugin("Foundation"));
        var data = ByteBuffer.allocate(SlimeEvents.LENGTH).putInt(2).putInt(0).putInt(792)
            .putLong(5).putLong(8).putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.SLIME));
        int x = data.position();
        data.putDouble(1).putDouble(64).putDouble(1).putFloat(data.capacity() - Float.BYTES, 4);
        var reasons = java.util.List.of("COMMAND", "SPAWNER_EGG", "SPAWNER", "POTION_EFFECT", "SLIME_SPLIT");
        for (int i = 0; i < reasons.size(); i++) {
            data.putInt(4, i);
            var expected = i % 2 == 0 ? "cancel" : "allow";
            if (!expected.equals(host.environment(71, data.array(), data.capacity()))) {
                throw new AssertionError("Slime spawn " + reasons.get(i));
            }
        }
        data.putDouble(x, 16);
        if (!"cancel".equals(host.environment(71, data.array(), data.capacity())) || MobSnapshot.current.get() != null
            || !seen.stream().map(Enum::name).toList().equals(reasons)) throw new AssertionError("Slime spawn lifetime");
        System.out.println("SLIME SPAWN PROBE five reasons, veto and pre-insertion scope");
    }

    private static void slimeSplit(LiveHost host) {
        var seen = new ArrayList<org.bukkit.entity.Slime>();
        host.manager.registerEvent(org.bukkit.event.entity.SlimeSplitEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (org.bukkit.event.entity.SlimeSplitEvent) raw;
                if (!(event.getEntity() instanceof org.bukkit.entity.Slime slime) || slime.getEntityId() != 791
                    || !host.isPrimaryThread() || !host.ownsEntity(slime) || !slime.isDead()
                    || !slime.isInWorld() || slime.getSize() != 4 || event.getCount() != 3) return;
                seen.add(slime);
                if (seen.size() == 1) event.setCancelled(true);
                else event.setCount(seen.size() == 2 ? 7 : -1);
            }, host.manager.getPlugin("Foundation"));
        var data = ByteBuffer.allocate(SlimeEvents.LENGTH).putInt(4).putInt(3).putInt(791)
            .putLong(5).putLong(7).putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.SLIME));
        int x = data.position();
        data.putDouble(1).putDouble(64).putDouble(1);
        for (String expected : new String[]{"cancel", "7", "cancel"}) {
            if (!expected.equals(host.environment(68, data.array(), data.capacity()))) {
                throw new AssertionError("Slime split " + expected);
            }
        }
        data.putDouble(x, 16);
        if (!"cancel".equals(host.environment(68, data.array(), data.capacity())) || seen.size() != 3
            || MobSnapshot.current.get() != null || seen.stream().anyMatch(slime -> slime.isInWorld())) {
            throw new AssertionError("Slime split ownership or lifetime");
        }
        System.out.println("SLIME SPLIT PROBE count changes, veto and owner scope");
    }

    private static void portal(LiveHost host, World world) {
        var player = mock(Player.class);
        doReturn(true).when(host).ownsEntity(player);
        when(player.getWorld()).thenReturn(world);
        var block = mock(org.bukkit.block.Block.class);
        when(world.getBlockAt(4, 65, 5)).thenReturn(block);
        when(block.getType()).thenReturn(Material.NETHER_PORTAL);
        var seen = new StringBuilder();
        var plugin = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(io.papermc.paper.event.entity.EntityInsideBlockEvent.class, new Listener() {},
            EventPriority.NORMAL, (listener, raw) -> {
                var event = (io.papermc.paper.event.entity.EntityInsideBlockEvent) raw;
                if (event.getEntity() != player || event.getBlock() != block) return;
                seen.append('I');
                event.setCancelled(seen.length() == 1);
            }, plugin);
        host.manager.registerEvent(org.bukkit.event.entity.EntityPortalEnterEvent.class, new Listener() {},
            EventPriority.NORMAL, (listener, raw) -> {
                var event = (org.bukkit.event.entity.EntityPortalEnterEvent) raw;
                if (event.getEntity() != player || event.getPortalType() != org.bukkit.PortalType.NETHER
                    || !event.getLocation().equals(new org.bukkit.Location(world, 4, 65, 5))) return;
                seen.append('E');
                event.setCancelled(seen.length() == 3);
            }, plugin);
        var pos = ByteBuffer.allocate(12).putInt(4).putInt(65).putInt(5);
        var result = new StringBuilder();
        for (int i = 0; i < 3; i++) {
            String next = PortalEvents.contact(host, player, pos.array(), 12, false);
            if (next.equals("allow")) next = PortalEvents.contact(host, player, pos.array(), 12, true);
            result.append(next);
        }
        pos.putInt(0, 16);
        if (!PortalEvents.contact(host, player, pos.array(), 12, true).equals("cancel")
            || !"IIEIE".contentEquals(seen) || !"cancelcancelallow".contentEquals(result)) {
            throw new AssertionError("Portal entry controls");
        }
        System.out.println("PORTAL CONTACT PROBE ordered inside and entry veto");
        when(player.getWorld()).thenAnswer(call -> PortalEvents.current(player, world));
        when(world.getKey()).thenReturn(org.bukkit.NamespacedKey.minecraft("overworld"));
        var transfers = new StringBuilder();
        host.manager.registerEvent(io.canvasmc.canvas.event.EntityPortalAsyncEvent.class, new Listener() {},
            EventPriority.NORMAL, (listener, raw) -> {
                var event = (io.canvasmc.canvas.event.EntityPortalAsyncEvent) raw;
                if (event.getEntity() != player || event.getPortalType() != org.bukkit.PortalType.NETHER
                    || event.getFrom() != player.getWorld() || event.getFrom() != world
                    || event.getTo() != org.bukkit.Bukkit.getWorld("fixture_nether")
                    || event.getTo().getEnvironment() != World.Environment.NETHER
                    || event.getTo().getCoordinateScale() != 8.0) return;
                transfers.append('T');
                switch (transfers.length()) {
                    case 1 -> event.setCancelled(true);
                    case 2 -> event.setTo(event.getFrom());
                    case 3 -> event.setTo(mock(World.class));
                    case 4 -> event.setTo(org.bukkit.Bukkit.getWorld(org.bukkit.NamespacedKey.minecraft("the_end")));
                    default -> {}
                }
            }, plugin);
        host.manager.registerEvent(io.canvasmc.canvas.event.EntityPostPortalAsyncEvent.class, new Listener() {},
            EventPriority.NORMAL, (listener, raw) -> {
                var event = (io.canvasmc.canvas.event.EntityPostPortalAsyncEvent) raw;
                if (event.getEntity() == player && event.getPortalType() == org.bukkit.PortalType.NETHER
                    && event.getFrom() == world && event.getTo() == player.getWorld()
                    && event.getTo().getEnvironment() == World.Environment.NETHER) transfers.append('P');
            }, plugin);
        var payload = new byte[]{0, 1, 7};
        for (var answer : java.util.List.of("cancel", "world minecraft:overworld", "cancel", "world minecraft:the_end",
            "world minecraft:the_nether")) {
            if (!answer.equals(PortalEvents.transfer(host, player, payload, 3, false))) throw new AssertionError(answer);
        }
        if (!"allow".equals(PortalEvents.transfer(host, player, payload, 3, true))
            || !"cancel".equals(PortalEvents.transfer(host, player, new byte[]{0, 1, 1}, 3, false))
            || !"TTTTTP".contentEquals(transfers) || player.getWorld() != world
            || org.bukkit.Bukkit.getWorld("fixture_nether") != null) throw new AssertionError("Portal transfer scope");
        System.out.println("PORTAL TRANSFER PROBE cancellation redirects and post placement");
    }

    private static void weaving(LiveHost host, org.bukkit.block.Block block) {
        var seen = new ArrayList<Pig>();
        host.manager.registerEvent(EntityChangeBlockEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityChangeBlockEvent) raw;
                if (!(event.getEntity() instanceof Pig pig) || !host.isPrimaryThread() || !host.ownsEntity(pig)
                    || pig.getEntityId() != 789 || pig.isValid() || !pig.isInWorld() || !pig.isDead()
                    || event.getBlock() != block || event.isCancelled() || event.getTo() != Material.COBWEB
                    || event.getBlockData() == event.getBlockData()) return;
                seen.add(pig);
                if (seen.size() == 1) event.setCancelled(true);
            }, host.manager.getPlugin("Foundation"));
        var data = ByteBuffer.allocate(EnvironmentEvents.MOB_CHANGE_LENGTH)
            .putInt(0).putInt(0).putInt(0).putInt(Block.getId(Blocks.COBWEB.defaultBlockState())).put((byte)0)
            .putInt(789).putLong(5).putLong(6).putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.PIG));
        int x = data.position();
        data.putDouble(1).putDouble(0).putDouble(1);
        if (!"cancel".equals(host.environment(64, data.array(), data.capacity()))
            || !"allow".equals(host.environment(64, data.array(), data.capacity()))) throw new AssertionError("Weaving veto");
        data.putDouble(x, 16);
        if (!"cancel".equals(host.environment(64, data.array(), data.capacity()))
            || seen.size() != 2 || seen.stream().anyMatch(pig -> host.ownsEntity(pig) || pig.isInWorld())) {
            throw new AssertionError("Weaving ownership or lifetime");
        }
        System.out.println("WEAVING PROBE independent cobweb veto and mob ownership");
        powder(host);
    }

    private static void powder(LiveHost host) {
        var block = mock(org.bukkit.block.Block.class);
        when(host.blocks.world.getBlockAt(0, 64, 0)).thenReturn(block);
        when(block.getType()).thenReturn(Material.POWDER_SNOW);
        var seen = new ArrayList<Boolean>();
        host.manager.registerEvent(EntityChangeBlockEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityChangeBlockEvent) raw;
                if (!(event.getEntity() instanceof Pig pig) || !host.isPrimaryThread() || !host.ownsEntity(pig)
                    || !pig.isValid() || pig.getHealth() != 5 || pig.getEntityId() != 788
                    || event.getTo() != Material.AIR || event.getBlock() != block) return;
                seen.add(event.isCancelled());
                if (seen.size() > 1) event.setCancelled(!event.isCancelled());
            }, host.manager.getPlugin("Foundation"));
        var data = ByteBuffer.allocate(EnvironmentEvents.MOB_CHANGE_LENGTH)
            .putInt(0).putInt(64).putInt(0).putInt(Block.getId(Blocks.AIR.defaultBlockState()));
        int cancelled = data.position();
        data.put((byte)1).putInt(788).putLong(7).putLong(8)
            .putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.PIG))
            .putDouble(0.5).putDouble(64).putDouble(0.5).putFloat(data.capacity() - 4, 5);
        for (int flag : new int[]{1, 1, 0, 2}) {
            data.put(cancelled, (byte)flag);
            String reply = host.environment(64, data.array(), data.capacity());
            if (!(seen.size() == 2 ? "allow" : "cancel").equals(reply)) throw new AssertionError("Powder reply " + reply);
        }
        if (!seen.equals(java.util.List.of(true, true, false))) throw new AssertionError("Powder cancellation " + seen);
        System.out.println("POWDER PROBE default cancellation, override and veto");
    }

    @SuppressWarnings("removal")
    private static void spawnChanges(LiveHost host, World world) {
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(world);
        doReturn(true).when(host).ownsEntity(player);
        var owner = host.manager.getPlugin("Foundation");
        var seen = new ArrayList<PlayerSetSpawnEvent>();
        host.manager.registerEvent(PlayerSpawnChangeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerSpawnChangeEvent) raw;
                if (event.getPlayer() != player) return;
                if (event.getCause() == PlayerSpawnChangeEvent.Cause.BED) {
                    event.getNewSpawn().setX(-0.5);
                    event.setForced(true);
                } else if (event.getCause() == PlayerSpawnChangeEvent.Cause.COMMAND && event.isForced()) {
                    event.getNewSpawn().setZ(-0.5);
                    event.setForced(false);
                } else if (event.getCause() == PlayerSpawnChangeEvent.Cause.RESPAWN_ANCHOR && !event.isForced()) {
                    event.getNewSpawn().setZ(3);
                }
                event.setCancelled(true);
            }, owner);
        host.manager.registerEvent(PlayerSetSpawnEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerSetSpawnEvent) raw;
                if (event.getPlayer() != player || !event.isCancelled()) return;
                seen.add(event);
                if (event.getCause() == PlayerSetSpawnEvent.Cause.BED) {
                    event.setCancelled(false);
                    event.getLocation().setYaw(270);
                    event.setNotifyPlayer(false);
                } else if (event.getCause() == PlayerSetSpawnEvent.Cause.COMMAND && !event.willNotifyPlayer()
                    && event.getNotification() == null && !event.isForced()) {
                    event.setCancelled(false);
                    event.getLocation().setPitch(-95);
                } else if (event.getCause() == PlayerSetSpawnEvent.Cause.RESPAWN_ANCHOR && event.willNotifyPlayer()
                    && event.getNotification() != null && !event.isForced() && event.getLocation().getZ() == 3) {
                    event.setCancelled(false);
                }
            }, owner);
        var frame = ByteBuffer.allocate(PlayerLocations.SET_SPAWN_LENGTH).putInt(4, 64).put(22, (byte) 1);
        if (!"spawn -1 64 0 -90.0 0.0 true false".equals(PlayerLocations.setSpawn(host, player, frame.array(), frame.capacity()))
            || seen.size() != 1 || seen.getFirst().getNotification() == null) throw new AssertionError("Spawn edit");
        doReturn(false).when(host).ownsEntity(player);
        frame.put(20, (byte) 1).put(22, (byte) 0);
        if (!"cancel".equals(PlayerLocations.setSpawn(host, player, frame.array(), frame.capacity()))
            || seen.size() != 2 || seen.getLast().getCause() != PlayerSetSpawnEvent.Cause.PLAYER_RESPAWN
            || seen.getLast().getLocation() != null || seen.getLast().getNotification() != null) {
            throw new AssertionError("Detached reset veto");
        }
        frame.putInt(0, 4096).put(20, (byte) 2).put(21, (byte) 1);
        if (!"cancel".equals(PlayerLocations.setSpawn(host, player, frame.array(), frame.capacity()))
            || seen.size() != 2) throw new AssertionError("Command without player ownership");
        doReturn(true).when(host).ownsEntity(player);
        if (!"spawn 4096 64 -1 0.0 -90.0 false false".equals(PlayerLocations.setSpawn(host, player, frame.array(), frame.capacity()))
            || seen.size() != 3) throw new AssertionError("Remote command spawn edit");
        frame.putInt(0, 4).put(20, (byte) 3).put(21, (byte) 0).put(22, (byte) 1);
        if (!"spawn 4 64 3 0.0 0.0 false true".equals(PlayerLocations.setSpawn(host, player, frame.array(), frame.capacity()))
            || seen.size() != 4) throw new AssertionError("Anchor spawn edit");
        Bootstrap.realStdoutPrintln("ANCHOR SPAWN PROBE cause reapproval and notification");
        Bootstrap.realStdoutPrintln("SPAWN PROBE redirected BED and cancelled missing block reset");
    }

    private static void beds(LiveHost host, World world) {
        var player = mock(Player.class);
        doReturn(true).when(host).ownsEntity(player);
        when(player.getWorld()).thenReturn(world);
        var block = mock(org.bukkit.block.Block.class);
        when(world.getBlockAt(0, 64, 0)).thenReturn(block);
        when(block.getWorld()).thenReturn(world);
        when(block.getY()).thenReturn(64);
        var head = Blocks.BED.red().defaultBlockState().setValue(BlockStateProperties.BED_PART, BedPart.HEAD);
        when(block.getBlockData()).thenReturn(head.asBlockData());
        var owner = host.manager.getPlugin("Foundation");
        var entered = new ArrayList<PlayerBedEnterEvent>();
        var left = new AtomicInteger();
        host.manager.registerEvent(PlayerBedEnterEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerBedEnterEvent) raw;
                if (event.getBed() != block || event.getPlayer() != player) return;
                entered.add(event);
                if (entered.size() == 2) event.setUseBed(org.bukkit.event.Event.Result.ALLOW);
                if (entered.size() == 3) event.setCancelled(true);
            }, owner);
        host.manager.registerEvent(PlayerBedLeaveEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerBedLeaveEvent) raw;
                if (event.getBed() == block && event.getPlayer() == player) event.setCancelled(left.incrementAndGet() == 1);
            }, owner);
        var frame = ByteBuffer.allocate(BedEvents.LENGTH).putInt(4, 64);
        var failures = new ArrayList<PlayerBedFailEnterEvent>();
        var custom = Component.text("Try later", NamedTextColor.GOLD);
        host.manager.registerEvent(PlayerBedFailEnterEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerBedFailEnterEvent) raw;
                if (event.getBed() != block || event.getPlayer() != player || event.getWillExplode()) return;
                failures.add(event);
                switch (event.getFailReason()) {
                    case TOO_FAR_AWAY -> event.setCancelled(true);
                    case OBSTRUCTED -> event.setMessage(null);
                    case OTHER_PROBLEM -> {
                        if (event.getMessage() == null) event.setMessage(custom);
                    }
                }
            }, owner);
        String[] failuresExpected = {"0 overlay", "cancel", "0 none", "0 default", "0 default"};
        for (int code = 6; code <= 10; code++) {
            frame.put(12, (byte) code).put(13, (byte) (code == 10 ? 1 : 0));
            var reply = BedEvents.dispatch(host, player, frame.array(), frame.capacity());
            if (reply.startsWith("0 overlay ")) {
                var data = HexFormat.of().parseHex(reply.substring("0 overlay ".length()));
                var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data), CraftRegistry.getMinecraftRegistry());
                try {
                    var decoded = ComponentSerialization.TRUSTED_STREAM_CODEC.decode(bytes);
                    if (!PaperAdventure.asAdventure(decoded).equals(custom) || bytes.isReadable()) {
                        throw new AssertionError("Bed overlay lost formatting");
                    }
                } finally {
                    bytes.release();
                }
                reply = "0 overlay";
            }
            if (!failuresExpected[code - 6].equals(reply)) throw new AssertionError("Bed failure " + code);
        }
        if (failures.size() != 5 || failures.getFirst().enterAction().problem() != BedEnterProblem.OTHER
            || failures.get(3).getFailReason() != PlayerBedFailEnterEvent.FailReason.NOT_POSSIBLE_NOW
            || !Component.translatable("block.minecraft.bed.no_sleep").equals(failures.get(3).getMessage())
            || failures.getLast().enterAction().problem() != BedEnterProblem.NOT_SAFE) {
            throw new AssertionError("Bed failure context");
        }
        Bootstrap.realStdoutPrintln("BED FAILURE PROBE verified default, styled, cleared and cancelled feedback");
        var expected = new String[] {"default", "allow", "cancel", "default", "default", "default", "cancel", "allow"};
        int i = 0;
        for (int code : new int[] {3, 3, 0, 1, 2, 4, 5, 5}) {
            if (code == 5) when(block.getBlockData()).thenReturn(Blocks.AIR.defaultBlockState().asBlockData());
            frame.put(12, (byte) code).put(13, (byte) (code == 0 || code == 4 ? 1 : 0));
            if (!expected[i++].equals(BedEvents.dispatch(host, player, frame.array(), frame.capacity()))) {
                throw new AssertionError("Bed decision " + code);
            }
        }
        if (entered.size() != 6 || left.get() != 2 || !entered.getFirst().isCancelled()
            || entered.getFirst().enterAction().canSleep() != BedRuleResult.TOO_MUCH_LIGHT
            || entered.getFirst().enterAction().canSetSpawn() != BedRuleResult.ALLOWED
            || entered.get(3).enterAction().problem() != BedEnterProblem.TOO_FAR_AWAY
            || entered.get(4).enterAction().problem() != BedEnterProblem.OBSTRUCTED
            || entered.get(5).enterAction().problem() != BedEnterProblem.NOT_SAFE) throw new AssertionError("Bed context");
        Bootstrap.realStdoutPrintln("BED PROBE default, force, deny and veto leaving broken bed");
    }

    private static void cauldrons(LiveHost host, org.bukkit.block.Block block, World world, Player player) {
        var manager = host.manager;
        when(player.getName()).thenReturn("Probe");
        when(player.getWorld()).thenReturn(world);
        var uuid = new UUID(3, 5);
        var washes = new AtomicInteger();
        manager.registerEvent(CauldronLevelChangeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (CauldronLevelChangeEvent) raw;
                if (event.getBlock() != block || event.isAsynchronous()) throw new AssertionError("Cauldron context");
                switch (event.getReason()) {
                    case NATURAL_FILL -> {
                        if (event.getEntity() != null) throw new AssertionError("Precipitation actor");
                        var data = (Levelled) event.getNewState().getBlockData();
                        data.setLevel(2);
                        event.getNewState().setBlockData(data);
                    }
                    case EXTINGUISH -> {
                        if (event.getEntity() != player && (!(event.getEntity() instanceof Pig pig)
                            || !pig.getUniqueId().equals(uuid) || pig.getEntityId() != 71
                            || pig.getWorld() != world || pig.getLocation().getZ() != 0.75
                            || !pig.isValid() || !host.ownsEntity(pig))) throw new AssertionError("Extinguish actor");
                        event.setCancelled(true);
                    }
                    case BANNER_WASH -> {
                        if (event.getEntity() != player || CauldronEvents.current.get() != event
                            || event.getNewState().getType() != Material.CAULDRON) {
                            throw new AssertionError("Banner wash context");
                        }
                        washes.incrementAndGet();
                        event.setCancelled(true);
                    }
                    default -> throw new AssertionError(event.getReason());
                }
            }, manager.getPlugin("Foundation"));
        var water = Blocks.WATER_CAULDRON.defaultBlockState();
        var packet = ByteBuffer.allocate(65).position(12).putInt(Block.getId(water)).put((byte) 6);
        var expected = "state " + Block.getId(water.setValue(BlockStateProperties.LEVEL_CAULDRON, 2));
        if (!expected.equals(host.environment(31, packet.array(), 17))) {
            throw new AssertionError("Precipitation state edit");
        }
        packet.put(16, (byte) 7).putInt(71).putLong(3).putLong(5)
            .putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.PIG))
            .putDouble(0.5).putDouble(0).putDouble(0.75);
        if (!"cancel".equals(CauldronEvents.dispatch(host, player, packet.array(), 17))
            || !"cancel".equals(host.environment(31, packet.array(), 65))
            || CauldronEvents.current.get() != null) throw new AssertionError("Extinguish veto");
        Bootstrap.realStdoutPrintln("CAULDRON PROBE edited natural fill and vetoed player and mob extinguish");
        // Washing in one level of water proposes an empty cauldron.
        packet.putInt(12, Block.getId(Blocks.CAULDRON.defaultBlockState())).put(16, (byte) 8);
        if (!"cancel".equals(CauldronEvents.dispatch(host, player, packet.array(), 17))
            || washes.get() != 1 || CauldronEvents.current.get() != null) throw new AssertionError("Banner wash veto");
        packet.putInt(0, 16);
        if (!"cancel".equals(CauldronEvents.dispatch(host, player, packet.array(), 17))
            || washes.get() != 1) throw new AssertionError("Wrong banner wash owner");
        Bootstrap.realStdoutPrintln("BANNER PROBE vetoed wash and rejected unowned block");
    }

    private static void decay(LiveHost host, org.bukkit.block.Block block) {
        var owner = host.manager.getPlugin("Foundation");
        var veto = new AtomicBoolean();
        var seen = new AtomicInteger();
        host.manager.registerEvent(LeavesDecayEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (LeavesDecayEvent) raw;
                if (event.getBlock() != block || !host.isPrimaryThread()) throw new AssertionError("Leaf context");
                event.setCancelled(veto.get());
                seen.incrementAndGet();
            }, owner);
        host.manager.registerEvent(BlockFadeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (BlockFadeEvent) raw;
                var proposal = event.getNewState();
                var expected = switch (block.getType()) {
                    case GRASS_BLOCK, MYCELIUM -> Material.DIRT;
                    case SNOW -> Material.AIR;
                    case ICE -> Material.WATER;
                    default -> throw new AssertionError(block.getType());
                };
                if (!host.isPrimaryThread() || event.getBlock() != block || proposal.getBlock() != block
                    || proposal.getType() != expected || !proposal.isPlaced()) throw new AssertionError("Fade context");
                proposal.setBlockData(Blocks.STONE.defaultBlockState().asBlockData());
                event.setCancelled(veto.get());
                seen.incrementAndGet();
            }, owner);
        var packet = ByteBuffer.allocate(16);
        record Change(Material source, Block target) {}
        for (var change : new Change[] {new Change(Material.OAK_LEAVES, null),
            new Change(Material.GRASS_BLOCK, Blocks.DIRT), new Change(Material.MYCELIUM, Blocks.DIRT),
            new Change(Material.SNOW, Blocks.AIR), new Change(Material.ICE, Blocks.WATER)}) {
            when(block.getType()).thenReturn(change.source);
            packet.putInt(12, change.target == null ? -1 : Block.getId(change.target.defaultBlockState()));
            for (boolean cancel : new boolean[] {false, true}) {
                veto.set(cancel);
                var result = host.environment(32, packet.array(), 16);
                if (!result.equals(cancel ? "cancel" : "allow")) throw new AssertionError(change + " " + result);
            }
        }
        veto.set(false);
        packet.putInt(12, -1);
        when(block.getType()).thenReturn(Material.OAK_LEAVES, Material.DIRT);
        if (!"cancel".equals(host.environment(32, packet.array(), 16))) throw new AssertionError("Replaced leaf");
        packet.putInt(0, 16);
        if (!"cancel".equals(host.environment(32, packet.array(), 16)) || seen.get() != 11) {
            throw new AssertionError("Wrong owner or missing events");
        }
        Bootstrap.realStdoutPrintln("DECAY PROBE verified leaves, grass, mycelium, snow and ice");
    }

    private static void formation(LiveHost host, org.bukkit.block.Block block) {
        var walker = mock(Player.class);
        when(walker.getWorld()).thenReturn(host.blocks.world);
        doReturn(true).when(host).ownsEntity(walker);
        var veto = new AtomicBoolean();
        var seen = new AtomicInteger();
        host.manager.registerEvent(BlockFormEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (BlockFormEvent) raw;
                var proposal = event.getNewState();
                boolean frost = event instanceof EntityBlockFormEvent;
                if (event.isAsynchronous() || event.getBlock() != block || proposal.getBlock() != block
                    || !proposal.isPlaced()) throw new AssertionError("Formation context");
                if (event instanceof EntityBlockFormEvent formed) {
                    if (formed.getEntity() != walker || !host.ownsEntity(walker) || block.getType() != Material.WATER) {
                        throw new AssertionError("Frost Walker source");
                    }
                } else if (!host.isPrimaryThread() || event.getClass() != BlockFormEvent.class) {
                    throw new AssertionError("Natural formation context");
                }
                if (block.getType() == Material.WATER) {
                    var expected = frost ? Material.FROSTED_ICE : Material.ICE;
                    if (proposal.getType() != expected) throw new AssertionError("Freezing proposal");
                    proposal.setBlockData(Blocks.PACKED_ICE.defaultBlockState().asBlockData());
                } else {
                    var snow = (Snow) proposal.getBlockData();
                    int layers = block.getType() == Material.AIR ? 1 : 2;
                    if (snow.getLayers() != layers) throw new AssertionError("Accumulation proposal");
                    snow.setLayers(3);
                    proposal.setBlockData(snow);
                }
                event.setCancelled(veto.get());
                seen.incrementAndGet();
            }, host.manager.getPlugin("Foundation"));
        var snow = Blocks.SNOW.defaultBlockState();
        var packet = ByteBuffer.allocate(16);
        for (var source : new Material[] {Material.WATER, Material.AIR, Material.SNOW}) {
            when(block.getType()).thenReturn(source);
            var proposed = switch (source) {
                case WATER -> Blocks.ICE.defaultBlockState();
                case AIR -> snow;
                default -> snow.setValue(BlockStateProperties.LAYERS, 2);
            };
            packet.putInt(12, Block.getId(proposed));
            var edited = source == Material.WATER ? Blocks.PACKED_ICE.defaultBlockState()
                : snow.setValue(BlockStateProperties.LAYERS, 3);
            for (boolean cancel : new boolean[] {false, true}) {
                veto.set(cancel);
                String expected = cancel ? "cancel" : "state " + Block.getId(edited);
                if (!expected.equals(host.environment(33, packet.array(), 16))) throw new AssertionError(source);
            }
        }
        if (seen.get() != 6) throw new AssertionError("Missing formation events");
        Bootstrap.realStdoutPrintln("FORM PROBE edited and cancelled ice, new snow and snow accumulation");

        when(block.getType()).thenReturn(Material.WATER);
        packet.putInt(12, Block.getId(Blocks.FROSTED_ICE.defaultBlockState()));
        veto.set(false);
        String edited = "state " + Block.getId(Blocks.PACKED_ICE.defaultBlockState());
        if (!edited.equals(EnvironmentEvents.dispatch(host, walker, packet.array(), 16, true))) {
            throw new AssertionError("Edited Frost Walker proposal");
        }
        veto.set(true);
        if (!"cancel".equals(EnvironmentEvents.dispatch(host, walker, packet.array(), 16, true))) {
            throw new AssertionError("Cancelled Frost Walker");
        }
        doReturn(false).when(host).ownsEntity(walker);
        if (!"cancel".equals(EnvironmentEvents.dispatch(host, walker, packet.array(), 16, true)) || seen.get() != 8) {
            throw new AssertionError("Unowned Frost Walker");
        }
        Bootstrap.realStdoutPrintln("FROST WALKER PROBE edited and cancelled player ice");
    }
}
