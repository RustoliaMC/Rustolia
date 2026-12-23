import com.google.common.collect.ImmutableMultimap;
import com.mojang.authlib.GameProfile;
import com.mojang.authlib.properties.Property;
import com.mojang.authlib.properties.PropertyMap;
import io.netty.buffer.Unpooled;
import java.util.List;
import java.util.UUID;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.server.MinecraftServer;
import net.minecraft.world.item.Items;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.Fireball;
import org.bukkit.entity.Mob;
import org.bukkit.event.entity.EntityTargetLivingEntityEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.inventory.meta.SkullMeta;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** Standalone host regressions. Run with the plugin host classpath and Mockito agent. */
@SuppressWarnings("deprecation")
final class EntityMutationProbe {
    private static void check(boolean result) {
        if (!result) throw new AssertionError();
    }

    public static void main(String[] args) throws Exception {
        CraftAliases.install();
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        var constructor = PluginProbe.class.getDeclaredConstructor();
        constructor.setAccessible(true);
        var probe = constructor.newInstance();
        var host = mock(LiveHost.class);
        PluginProbe.field(probe, "live", host);
        var properties = new PropertyMap(ImmutableMultimap.of("textures", new Property("textures", "e30=", "signed")));
        var profile = new GameProfile(UUID.randomUUID(), "SkullOwner", properties);
        var player = CraftHandles.player(7, profile);
        doReturn(List.of(player)).when(host).onlinePlayers();
        skull(player, profile);
        projectiles(host, player);
        targets(host, player);
        itemData(player.getWorld());
        itemPickupPolicy();
        net.minecraft.server.Bootstrap.realStdoutPrintln("PASS skull profiles, arrow launch, creative trident, fireball launch, cancellation, target replacement, item PDC, item pickup policy and world");
    }

    private static void skull(CraftPlayer player, GameProfile profile) {
        check(player.getProfile() == profile);
        var list = MinecraftServer.getServer().getPlayerList();
        check(list.getPlayer(profile.id()) == player.getHandle());
        check(list.getPlayerByName("absent") == null);
        for (boolean byName : new boolean[] {false, true}) {
            var skull = (SkullMeta) Bukkit.getItemFactory().getItemMeta(Material.PLAYER_HEAD);
            check(byName ? skull.setOwner("skullowner") : skull.setOwningPlayer(player));
            var owner = skull.getPlayerProfile();
            check(owner.getId().equals(profile.id()) && owner.getName().equals(profile.name()));
            check(owner.getProperties().stream().anyMatch(p -> p.getName().equals("textures")
                && p.getValue().equals("e30=") && "signed".equals(p.getSignature())));
        }
    }

    @SuppressWarnings("unchecked")
    private static void itemData(World world) throws Exception {
        var api = mock(RustApiBridge.class);
        var level = mock(RustWorld.class);
        PluginProbe.field(level, "world", world);
        PluginProbe.field(level, "api", api);
        doCallRealMethod().when(level).entityPersistentData(any());
        var field = RustWorld.class.getDeclaredField("LIVE_LEVELS");
        field.setAccessible(true);
        var levels = (java.util.Map<World, java.lang.ref.WeakReference<RustWorld>>) field.get(null);
        var uuid = UUID.randomUUID();
        var holder = RustApiBridge.PersistentHolder.EVENT;
        var data = new java.util.concurrent.atomic.AtomicReference<>(LivePersistentData.encode(new net.minecraft.nbt.CompoundTag()));
        doAnswer(call -> data.get()).when(api).persistentDataIfAvailable(holder, 0, 35, uuid.hashCode());
        doAnswer(call -> data.get()).when(api).persistentData(holder, 0, 35, uuid.hashCode());
        doAnswer(call -> {
            data.set(call.getArgument(4));
            return null;
        }).when(api).setPersistentData(eq(holder), eq(0), eq(35), eq(uuid.hashCode()), any(byte[].class));
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        levels.put(world, new java.lang.ref.WeakReference<>(level));
        try {
            bytes.writeInt(35).writeUUID(uuid);
            for (double v : new double[] {0, 65, 0, 0, 0, 0}) bytes.writeDouble(v);
            bytes.writeShort(0).writeBoolean(false).writeBoolean(false);
            net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(bytes, new net.minecraft.world.item.ItemStack(Items.STONE));
            var key = new org.bukkit.NamespacedKey("test", "marker");
            var type = org.bukkit.persistence.PersistentDataType.INTEGER;
            var drop = new GroundItemView(bytes, world, false).view;
            drop.getPersistentDataContainer().set(key, type, 42);
            check(LivePersistentData.decode(data.get()).getIntOr("test:marker", 0) == 42);
            bytes.readerIndex(0);
            var pickup = new GroundItemView(bytes, world, true).view;
            check(pickup.getPersistentDataContainer().get(key, type) == 42);
            pickup.getPersistentDataContainer().remove(key);
            check(!drop.getPersistentDataContainer().has(key));
        } finally {
            levels.remove(world);
            bytes.release();
        }
    }

    private static void itemPickupPolicy() throws Exception {
        var host = mock(LiveHost.class);
        var worlds = mock(MountedWorlds.class);
        var manager = mock(io.papermc.paper.plugin.manager.PaperPluginManagerImpl.class);
        var player = mock(org.bukkit.entity.Player.class);
        var nether = mock(World.class);
        var owner = UUID.fromString("01020304-0506-0708-090a-0b0c0d0e0f10");
        var worldField = LiveHost.class.getDeclaredField("worlds");
        worldField.setAccessible(true);
        worldField.set(host, worlds);
        var managerField = LiveHost.class.getDeclaredField("manager");
        managerField.setAccessible(true);
        managerField.set(host, manager);
        doReturn(nether).when(worlds).world(1);
        doAnswer(call -> {
            var event = (org.bukkit.event.player.PlayerAttemptPickupItemEvent) call.getArgument(0);
            var item = event.getItem();
            check(item.getWorld() == nether && item.getLocation().getWorld() == nether);
            check(item.getOwner() == null && item.getThrower().equals(owner));
            item.setOwner(owner);
            item.setThrower(null);
            item.setCanPlayerPickup(false);
            check(!item.canPlayerPickup() && item.getPickupDelay() == Short.MAX_VALUE);
            item.setCanPlayerPickup(true);
            check(item.canPlayerPickup() && item.getPickupDelay() == 0);
            item.setPickupDelay(200);
            item.setCanMobPickup(false);
            check(item.getPickupDelay() == 200 && !item.canMobPickup());
            check(item.getOwner().equals(owner) && item.getThrower() == null);
            event.setCancelled(true);
            event.setFlyAtPlayer(false);
            return null;
        }).when(manager).callEvent(any(org.bukkit.event.player.PlayerAttemptPickupItemEvent.class));
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            bytes.writeByte(0).writeByte(1).writeInt(35).writeUUID(UUID.randomUUID());
            for (double v : new double[] {0, 65, 0, 0, 0, 0}) bytes.writeDouble(v);
            bytes.writeShort(0).writeBoolean(false).writeBoolean(true).writeUUID(owner);
            net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(bytes,
                new net.minecraft.world.item.ItemStack(Items.STONE));
            var packet = new byte[bytes.readableBytes()];
            bytes.readBytes(packet);
            check(ItemPickup.dispatch(host, player, packet, packet.length)
                .equals("cancel false 0 200:" + owner + ":null:false"));
        } finally {
            bytes.release();
        }
    }

    private static void targets(LiveHost host, CraftPlayer player) throws Exception {
        var world = player.getWorld();
        var level = mock(RustWorld.class);
        PluginProbe.field(level, "world", world);
        var blocks = LiveHost.class.getDeclaredField("blocks");
        blocks.setAccessible(true);
        blocks.set(host, level);
        doReturn(true).when(host).ownsEntity(player);
        var third = mock(Mob.class);
        doReturn(world).when(third).getWorld();
        doReturn(34).when(third).getEntityId();
        doReturn(true).when(level).ownsLiving(third);
        doAnswer(call -> {
            var event = call.<EntityTargetLivingEntityEvent>getArgument(0);
            check(event.getTarget() == player);
            event.setTarget(third);
            return null;
        }).when(host.manager).callEvent(any(EntityTargetLivingEntityEvent.class));
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            bytes.writeByte(0).writeByte(0).writeByte(1).writeInt(player.getEntityId());
            bytes.writeByte(0).writeInt(33).writeUUID(UUID.randomUUID());
            var types = net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE;
            var key = org.bukkit.craftbukkit.util.CraftNamespacedKey.toMinecraft(org.bukkit.entity.EntityType.ZOMBIE.getKey());
            bytes.writeInt(types.getId(types.getValue(key)));
            bytes.writeDouble(0).writeDouble(65).writeDouble(0).writeZero(32).writeFloat(20);
            check("target 34".equals(TargetEvents.dispatch(host, bytes.array(), bytes.writerIndex())));
            doReturn(false).when(level).ownsLiving(third);
            check("cancel".equals(TargetEvents.dispatch(host, bytes.array(), bytes.writerIndex())));
            bytes.clear();
            var itemId = UUID.randomUUID();
            var redirection = mock(org.bukkit.entity.Item.class);
            doReturn(36).when(redirection).getEntityId();
            doReturn(UUID.randomUUID()).when(redirection).getUniqueId();
            doReturn(world).when(redirection).getWorld();
            doReturn(true).when(redirection).isValid();
            doReturn(redirection).when(level).liveEntity(36);
            doReturn(true).when(host).owns(world, 0, 0);
            var selection = new java.util.concurrent.atomic.AtomicInteger();
            doAnswer(call -> {
                var event = call.<org.bukkit.event.entity.EntityTargetEvent>getArgument(0);
                check(event.getClass() == org.bukkit.event.entity.EntityTargetEvent.class);
                check(event.getEntity() instanceof org.bukkit.entity.Allay);
                check(event.getReason() == org.bukkit.event.entity.EntityTargetEvent.TargetReason.CLOSEST_ENTITY);
                check(event.getTarget() instanceof org.bukkit.entity.Item drop && drop.getUniqueId().equals(itemId));
                switch (selection.incrementAndGet()) {
                    case 1 -> event.setCancelled(true);
                    case 2 -> event.setTarget(redirection);
                    case 3 -> event.setTarget(player);
                }
                return null;
            }).when(host.manager).callEvent(any(org.bukkit.event.entity.EntityTargetEvent.class));
            bytes.writeByte(1).writeByte(0).writeByte(3).writeInt(35);
            bytes.writeUUID(itemId);
            bytes.writeDouble(0).writeDouble(65).writeDouble(0).writeZero(24);
            bytes.writeShort(0).writeByte(0).writeBoolean(false);
            net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(bytes,
                new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.STONE));
            bytes.writeByte(0).writeInt(33).writeUUID(UUID.randomUUID());
            bytes.writeInt(types.getId(net.minecraft.world.entity.EntityTypes.ALLAY));
            bytes.writeDouble(0).writeDouble(65).writeDouble(0).writeZero(32).writeFloat(20);
            for (String expected : new String[] {"cancel", "target 36", "clear", "target 35"}) {
                check(expected.equals(TargetEvents.dispatch(host, bytes.array(), bytes.writerIndex())));
            }
        } finally {
            bytes.release();
        }
    }

    private static void projectiles(LiveHost host, CraftPlayer player) throws Exception {
        var world = mock(World.class);
        doReturn(world).when(player).getWorld();
        doReturn(true).when(host).owns(world, 0, 0);
        var manager = mock(io.papermc.paper.plugin.manager.PaperPluginManagerImpl.class);
        var field = LiveHost.class.getDeclaredField("manager");
        field.setAccessible(true);
        field.set(host, manager);
        var cancel = new java.util.concurrent.atomic.AtomicBoolean();
        doAnswer(call -> {
            var event = call.<ProjectileLaunchEvent>getArgument(0);
            if (event.getEntity() instanceof AbstractArrow arrow) {
                if (arrow instanceof org.bukkit.entity.Trident) {
                    check(arrow.getPickupStatus() == AbstractArrow.PickupStatus.CREATIVE_ONLY);
                    arrow.setPickupStatus(AbstractArrow.PickupStatus.ALLOWED);
                    return null;
                }
                arrow.setDamage(7.5);
                arrow.setCritical(false);
                arrow.setPickupStatus(AbstractArrow.PickupStatus.CREATIVE_ONLY);
                arrow.setPierceLevel(3);
                check(arrow.getDamage() == 7.5 && !arrow.isCritical() && arrow.getPierceLevel() == 3);
                arrow.setVelocity(new Vector(0, 2, -1));
            } else {
                var fire = (Fireball) event.getEntity();
                fire.setVelocity(new Vector(0, 0, 3));
                fire.setDirection(new Vector(2, 0, 0));
                check(fire.getVelocity().equals(new Vector(3, 0, 0)));
                fire.setPower(new Vector(0, 0.5, 0));
                fire.setYield(2.5F);
                fire.setIsIncendiary(false);
                check(fire.getPower().equals(fire.getVelocity()) && !fire.isIncendiary());
            }
            event.setCancelled(cancel.get());
            return null;
        }).when(manager).callEvent(any(ProjectileLaunchEvent.class));
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            bytes.writeInt(31).writeUUID(UUID.randomUUID());
            for (double v : new double[] {0, 65, 0, 0, 0, 1}) bytes.writeDouble(v);
            bytes.writeFloat(0).writeFloat(0);
            int start = bytes.writerIndex();
            bytes.writeByte(0).writeFloat(1).writeByte(1);
            for (var item : List.of(Items.BOW, Items.ARROW))
                net.minecraft.world.item.ItemStack.STREAM_CODEC.encode(bytes, new net.minecraft.world.item.ItemStack(item));
            check("consume 0.0 2.0 -1.0 arrow 7.5 false 2 3".equals(
                ArrowEvents.dispatch(host, player, 136, bytes.array(), bytes.writerIndex())));
            bytes.writerIndex(start);
            doReturn(true).when(host).ownsEntity(player);
            bytes.writeInt(player.getEntityId()).writeUUID(player.getUniqueId()).writeInt(0).writeByte(4);
            bytes.writeDouble(8).writeByte(2).writeByte(5).writeInt(-1);
            net.minecraft.world.item.ItemStack.STREAM_CODEC.encode(bytes, new net.minecraft.world.item.ItemStack(Items.TRIDENT));
            check("consume 0.0 0.0 1.0 arrow 8.0 false 1 -".equals(
                ArrowEvents.dispatch(host, player, 177, bytes.array(), bytes.writerIndex())));
            bytes.writerIndex(start);
            bytes.writeInt(0).writeUUID(new UUID(0, 0)).writeByte(1).writeInt(0);
            check("velocity 0.0 0.5 0.0 fireball 2.5 false".equals(
                FireballEvents.dispatch(host, player, 112, bytes.array(), bytes.writerIndex())));
            cancel.set(true);
            check("cancel".equals(FireballEvents.dispatch(host, player, 112, bytes.array(), bytes.writerIndex())));
        } finally {
            bytes.release();
        }
    }
}
