import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.Random;
import java.util.UUID;
import java.util.logging.Logger;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.dedicated.DedicatedServer;
import net.minecraft.world.RandomSequences;
import net.minecraft.world.item.alchemy.Potions;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Particle;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.inventory.CraftInventoryCustom;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.Item;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.block.BlockDispenseLootEvent;
import org.bukkit.event.entity.AreaEffectCloudApplyEvent;
import org.bukkit.event.player.PlayerHideEntityEvent;
import org.bukkit.event.player.PlayerShowEntityEvent;
import org.bukkit.loot.LootContext;
import org.bukkit.plugin.Plugin;

import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;
import static org.mockito.Mockito.*;

/** Standalone host regression. Run with the plugin host classpath and Mockito agent. */
public final class LaneBProbe {
    private static final List<Integer> visibilityWrites = new ArrayList<>();

    private static int mark(int viewer, long high, long low, int visible) {
        visibilityWrites.add(visible);
        return 1;
    }

    private static void require(boolean condition, String context) {
        if (!condition) throw new AssertionError(context);
    }

    private static void setField(Class<?> owner, Object instance, String name, Object value)
            throws ReflectiveOperationException {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        field.set(instance, value);
    }

    private static LiveHost host(World world, PaperPluginManagerImpl manager) throws Exception {
        var level = mock(RustWorld.class);
        setField(RustWorld.class, level, "world", world);
        var host = mock(LiveHost.class);
        setField(LiveHost.class, host, "blocks", level);
        setField(LiveHost.class, host, "manager", manager);
        when(host.owns(eq(world), anyInt(), anyInt())).thenReturn(true);
        return host;
    }

    private static void visibility(SymbolLookup symbols) throws Exception {
        var manager = mock(PaperPluginManagerImpl.class);
        var visibility = new PlayerVisibility(host(mock(World.class), manager), symbols);
        var viewer = mock(CraftPlayer.class);
        var bystander = mock(CraftPlayer.class);
        when(viewer.getName()).thenReturn("Viewer");
        when(bystander.getName()).thenReturn("Bystander");
        visibility.attach(viewer, 1);
        visibility.attach(bystander, 2);
        var first = mock(Plugin.class);
        var second = mock(Plugin.class);
        when(first.isEnabled()).thenReturn(true);
        when(second.isEnabled()).thenReturn(true);
        for (var entity : List.of(mock(ArmorStand.class), mock(Item.class))) {
            when(entity.getUniqueId()).thenReturn(UUID.randomUUID());
            require(viewer.canSee(entity), "entity starts visible");
            viewer.hideEntity(first, entity);
            viewer.hideEntity(second, entity);
            require(!viewer.canSee(entity) && bystander.canSee(entity), "visibility is per viewer");
            viewer.showEntity(first, entity);
            require(!viewer.canSee(entity), "second plugin still hides entity");
            viewer.showEntity(second, entity);
            require(viewer.canSee(entity), "last show restores tracking");
        }
        require(visibilityWrites.equals(List.of(0, 1, 0, 1)), "native visibility transitions");
        verify(manager, times(2)).callEvent(any(PlayerHideEntityEvent.class));
        verify(manager, times(2)).callEvent(any(PlayerShowEntityEvent.class));
    }

    private static void clouds() throws Exception {
        var world = mock(World.class);
        var manager = mock(PaperPluginManagerImpl.class);
        var host = host(world, manager);
        var original = mock(Player.class);
        var added = mock(Player.class);
        var foreign = mock(Player.class);
        for (var player : List.of(original, added, foreign)) {
            when(player.getWorld()).thenReturn(world);
        }
        when(original.getEntityId()).thenReturn(1);
        when(added.getEntityId()).thenReturn(2);
        when(foreign.getEntityId()).thenReturn(3);
        when(host.onlinePlayers()).thenReturn(List.of(original, added, foreign));
        when(host.ownsEntity(original)).thenReturn(true);
        when(host.ownsEntity(added)).thenReturn(true);
        doAnswer(call -> {
            var event = (AreaEffectCloudApplyEvent) call.getArgument(0);
            var cloud = event.getEntity();
            if (cloud.getTicksLived() == 15) {
                cloud.remove();
                require(cloud.isDead() && !cloud.isValid(), "aged cloud removal");
            } else {
                require(event.getAffectedEntities().equals(List.of(original)), "initial cloud population");
                event.getAffectedEntities().clear();
                event.getAffectedEntities().addAll(List.of(added, added, foreign));
                cloud.setRadius(6F);
                cloud.setRadiusOnUse(-0.25F);
                cloud.setRadiusPerTick(0.125F);
                cloud.setDuration(850);
                cloud.setDurationOnUse(-2);
                cloud.setWaitTime(5);
                cloud.setReapplicationDelay(35);
                cloud.setParticle(Particle.FLAME);
                require(cloud.getRadius() == 6F && cloud.getParticle() == Particle.FLAME,
                    "cloud getters reflect listener edits");
            }
            return null;
        }).when(manager).callEvent(any(Event.class));
        var data = ByteBuffer.allocate(63);
        data.putInt(110).putLong(3).putLong(4).putDouble(2).putDouble(64).putDouble(2);
        data.putInt(10).putFloat(2.25F).putInt(BuiltInRegistries.POTION.getId(Potions.STRONG_SWIFTNESS.value()));
        data.put((byte) 0).putShort((short) 1).putInt(1);
        require(CloudEvents.apply(host, null, data.array(), data.capacity())
            .startsWith("targets 2 cloud:6.0:-0.25:0.125:850:-2:5:35:"), "cloud transaction reply");
        data.putInt(44, 15);
        require(CloudEvents.apply(host, null, data.array(), data.capacity()).equals("remove"),
            "aged cloud removal crosses the bridge");
    }

    private static void explosions(RustWorld level, RustApiBridge api) {
        var world = level.world;
        var at = new Location(world, 3, 70, 5);
        var source = mock(Player.class);
        when(source.getLocation()).thenReturn(at);
        when(api.createExplosion(0, 3, 70, 5, 4, true, true, source, true)).thenReturn(1);
        when(api.createExplosion(0, 3, 70, 5, 4, false, false, source, false)).thenReturn(1);
        require(world.createExplosion(3, 70, 5, 4, true, true, source), "coordinate source overload");
        require(world.createExplosion(at, 4, true, true, source), "location source overload");
        require(world.createExplosion(source, 4), "source-only default overload");
        require(world.createExplosion(source, at, 4, false, false, false), "inclusion override");
        require(!world.createExplosion(source, at, 4, false, true), "native cancellation");
    }

    private static void trialLoot(RustWorld level) throws Exception {
        var manager = mock(PaperPluginManagerImpl.class);
        var eventWorld = mock(World.class);
        var host = host(eventWorld, manager);
        var block = mock(Block.class);
        when(eventWorld.getBlockAt(3, 70, 5)).thenReturn(block);
        when(block.getWorld()).thenReturn(eventWorld);
        when(block.getType()).thenReturn(Material.TRIAL_SPAWNER);
        var key = NamespacedKey.minecraft("spawners/trial_chamber/key");
        var custom = new NamespacedKey("fixture", "reward");
        doAnswer(call -> {
            var event = (BlockDispenseLootEvent) call.getArgument(0);
            var table = event.getLootTable();
            boolean stock = table.getKey().equals(key);
            require(stock || table.getKey().equals(custom), "trial table identity");
            Material expected = stock ? Material.TRIAL_KEY : Material.GOLD_INGOT;
            var context = new LootContext.Builder(new Location(level.world, 3, 70, 5)).luck(2F).build();
            var one = List.copyOf(table.populateLoot(new Random(42), context));
            var two = List.copyOf(table.populateLoot(new Random(42), context));
            require(!one.isEmpty() && one.equals(two), "registered table uses supplied RNG deterministically");
            require(!table.populateLoot(null, context).isEmpty(), "registered table's default RNG");
            var inventory = new CraftInventoryCustom(null, 9);
            inventory.setItem(0, new org.bukkit.inventory.ItemStack(Material.STONE));
            table.fillInventory(inventory, new Random(42), context);
            require(inventory.getItem(0).getType() == Material.STONE
                && inventory.contains(expected), "fillInventory preserves occupied slots");
            return null;
        }).when(manager).callEvent(any(Event.class));
        dispense(host, key, "");
        dispense(host, custom, """
            {"type":"minecraft:chest","pools":[{"rolls":1,
              "entries":[{"type":"minecraft:item","name":"minecraft:gold_ingot"}]}]}
            """);
        verify(manager, times(2)).callEvent(any(BlockDispenseLootEvent.class));
    }

    private static void dispense(LiveHost host, NamespacedKey key, String definition) {
        byte[] name = key.toString().getBytes(StandardCharsets.US_ASCII);
        byte[] json = definition.getBytes(StandardCharsets.UTF_8);
        var data = ByteBuffer.allocate(20 + name.length + json.length);
        data.put((byte) 1).putInt(3).putInt(70).putInt(5).put((byte) name.length).put(name);
        data.putInt(json.length).put(json).putShort((short) 0);
        require(TrialEvents.vault(host, null, data.array(), data.capacity()).equals("allow"), "trial dispense callback");
    }

    public static void main(String[] args) throws Throwable {
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var registries = RegistryDump.load().compositeAccess();
        CraftRegistry.setMinecraftRegistry(registries);
        var server = mock(CraftServer.class);
        var dedicated = mock(DedicatedServer.class);
        when(server.getLogger()).thenReturn(Logger.getLogger("LaneBProbe"));
        when(server.getServer()).thenReturn(dedicated);
        var manager = mock(PaperPluginManagerImpl.class);
        when(server.getPluginManager()).thenReturn(manager);
        when(dedicated.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(registries));
        var sequences = new RandomSequences();
        when(dedicated.getRandomSequence(any())).thenAnswer(call -> sequences.get(call.getArgument(0), 0));
        doCallRealMethod().when(server).getLootTable(any(NamespacedKey.class));
        Bukkit.setServer(server);
        try (var arena = Arena.ofConfined()) {
            var target = MethodHandles.lookup().findStatic(LaneBProbe.class, "mark",
                MethodType.methodType(int.class, int.class, long.class, long.class, int.class));
            var stub = Linker.nativeLinker().upcallStub(target,
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT), arena);
            SymbolLookup symbols = ignored -> Optional.of(stub);
            var api = mock(RustApiBridge.class);
            var level = RustWorld.live(symbols, api, 0);
            visibility(symbols);
            System.out.println("PASS #474");
            clouds();
            System.out.println("PASS #493");
            explosions(level, api);
            System.out.println("PASS #495");
            var config = new GlobalConfiguration();
            config.misc = config.new Misc();
            try (var configuration = mockStatic(GlobalConfiguration.class)) {
                configuration.when(GlobalConfiguration::get).thenReturn(config);
                trialLoot(level);
            }
            System.out.println("PASS #507");
        }
    }
}
