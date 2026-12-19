import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import io.netty.buffer.Unpooled;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundCustomChatCompletionsPacket;
import net.minecraft.network.protocol.game.ClientboundCustomChatCompletionsPacket.Action;
import net.minecraft.network.protocol.game.ClientboundHurtAnimationPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import static java.lang.foreign.ValueLayout.*;
import java.nio.file.Path;
import java.util.Collection;
import java.util.List;
import java.util.LinkedHashSet;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicBoolean;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.EnderPearl;
import org.bukkit.entity.EntityType;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import net.minecraft.core.BlockPos;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Block;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Player;
import org.bukkit.event.HandlerList;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.java.JavaPlugin;

import static org.mockito.Mockito.*;

/** Scripted two-lifetime fixture using the shared JVM host. */
@SuppressWarnings({"deprecation", "removal"})
final class LiveGame extends LiveHost {
    private JavaPlugin plugin;
    private PermissibleBase permissions;
    private PermissionAttachment grant;
    private volatile Player player;
    private LocalClient first;

    LiveGame(Arena arena, Path library, PaperPluginManagerImpl manager) throws ReflectiveOperationException {
        super(arena, library, manager, null);
    }

    @Override boolean ownsEntity(org.bukkit.entity.Entity entity) {
        return entity == player && scheduler.ownsEntity(entity.getEntityId());
    }

    @Override List<Player> onlinePlayers() {
        var current = player;
        return current != null && current.isOnline() ? List.of(current) : List.of();
    }

    @Override void onPlayer(String name, UUID uuid, int id, int x, int z, Lifecycle event) {
        if (!plugin.isEnabled()) return; // Second visit reopens the world without a plugin.
        if (x != (event == Lifecycle.QUIT ? 98 : 2) || z != 2) {
            throw new AssertionError("Incorrect lifecycle location or player");
        }
        notifyPlayer(actor(name, uuid), event);
    }

    @Override void onServer(int port) throws Exception {
        blocks.world.setViewDistance(2);
        blocks.world.setSimulationDistance(2);
        if (first == null) exercisePlugin(port);
        else LiveClient.visit(port, first, () -> {}, () -> null, () -> null);
    }

    // The session registration is live only during the native run. Keep
    // enable, disable and all task state queries inside that lifetime.
    private void exercisePlugin(int port) throws Exception {
        manager.enablePlugin(plugin);
        try {
            if (!plugin.isEnabled() || HandlerList.getRegisteredListeners(plugin).size() != 11) {
                throw new AssertionError("Missing live plugin listeners");
            }
            first = LiveClient.visit(port, null,
                () -> grant = permissions.addAttachment(plugin, "fixture.edit", true),
                this::verifyTasks, () -> checkEntity("awaitDestination", List.of(
                    "destination true true NEXT_RUNS_CANCELLED", "arrival true false GRASS_BLOCK", "CANCELLED")));
            checkEntity("awaitDisconnect", List.of("retired true true", "removed true false",
                "CANCELLED", "CANCELLED", "after false true 0"));
            checkEntity("lifecycle", List.of("join PluginPlayer true true true true",
                "loaded false PluginPlayer true true true true", "quit PluginPlayer true true true true"));
            System.out.println("TRACE LiveSession verified join, client loaded and quit on two owners");
            if (scheduler.findEntity(player.getUniqueId()) != -1) throw new AssertionError("Disconnected player retained");
            System.out.println("TRACE LiveEntity verified 11 observations across migration and retirement");
        } finally {
            if (grant != null) permissions.removeAttachment(grant);
            manager.disablePlugin(plugin);
        }
        var cancelled = plugin.getClass().getMethod("cancellations").invoke(plugin);
        if (!List.of("CANCELLED_BY_CALLER", "CANCELLED", "CANCELLED").equals(cancelled)) {
            throw new AssertionError("Task states after disable " + cancelled);
        }
        System.out.println("TRACE LiveScheduler verified 5 task observations and 3 cancellation states");
    }

    private Object checkEntity(String method, List<String> expected) throws ReflectiveOperationException {
        var trace = plugin.getClass().getMethod(method).invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError(method + " " + trace);
        return trace;
    }

    private Object verifyTasks() throws ReflectiveOperationException {
        var expected = List.of(
            "global true true true NEXT_RUNS_CANCELLED",
            "immediate true GRASS_BLOCK",
            "published true false AIR STONE true true true NEXT_RUNS_CANCELLED",
            "nested true false true",
            "delayed RUNNING true STONE");
        var trace = plugin.getClass().getMethod("awaitTasks").invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError("Live task trace " + trace);
        checkEntity("awaitOrigin", List.of("execute true", "next RUNNING true", "origin true false true"));
        System.out.println("Live task trace " + trace);
        return trace;
    }

    private synchronized Player actor(String name, UUID id) {
        if (!LiveClient.PLAYER.equals(name) || !UUIDUtil.createOfflinePlayerUUID(name).equals(id)) {
            throw new AssertionError("Incorrect event profile " + name + " " + id);
        }
        if (player == null) {
            int entity = scheduler.findEntity(id);
            if (entity < 0) throw new AssertionError("Missing connected player entity");
            var tasks = scheduler.entity(entity);
            player = CraftHandles.player(entity, new com.mojang.authlib.GameProfile(id, name));
            when(player.getScheduler()).thenReturn(tasks);
            var inventory = new PlayerInventoryView(symbols, api);
            inventory.attach(player, this);
            new PlayerLocations(symbols, worlds).attach(player);
            worlds.distances.attach(player, entity);
            new PlayerFeedback(this, symbols).attach(player, entity);
            new PluginBossBars(new ViewerChanges(symbols)).attach(player);
            when(player.displayName()).thenReturn(Component.text(name));
            when(player.getDisplayName()).thenReturn(name);
            bindMovement(this, player);
            attachPlayerMethods(this, player);
            var admission = new PluginAdmission(this);
            admission.bindPlayer(player);
            admission.attach(player);
            when(player.isOnline()).thenAnswer(call -> scheduler.findEntity(id) == entity);
            when(player.getWorld()).thenAnswer(call -> worlds.player(entity));
            when(player.hasPermission(anyString())).thenAnswer(call -> {
                synchronized (permissions) {
                    return permissions.hasPermission((String) call.getArgument(0));
                }
            });
        }
        return player;
    }

    private static void bindMovement(LiveHost host, Player player) {
        int id = player.getEntityId();
        when(player.getAllowFlight()).thenAnswer(call -> host.api.playerState(id, RustApiBridge.PlayerState.ALLOW_FLIGHT) == 1);
        when(player.getFlySpeed()).thenAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.FLY_SPEED));
        when(player.getWalkSpeed()).thenAnswer(call -> host.api.playerSpeed(id, RustApiBridge.PlayerState.WALK_SPEED));
        when(player.getCurrentInput()).thenAnswer(call -> {
            int bits = host.api.playerState(id, RustApiBridge.PlayerState.CONTROL_STATE) >>> 16;
            return new org.bukkit.craftbukkit.CraftInput(new net.minecraft.world.entity.player.Input(
                (bits & 1) != 0, (bits & 2) != 0, (bits & 4) != 0, (bits & 8) != 0,
                (bits & 16) != 0, (bits & 32) != 0, (bits & 64) != 0));
        });
    }

    static void attachPlayerMethods(LiveHost host, Player player) {
        var affectsSpawning = new AtomicBoolean(true);
        var packets = new PlayPackets(host.symbols);
        attachPlayerState(host, player);
        attachLivingMethods(host, player, packets);
        when(player.getType()).thenReturn(EntityType.PLAYER);
        when(player.getWidth()).thenAnswer(call -> player.getBoundingBox().getWidthX());
        when(player.getHeight()).thenAnswer(call -> player.getBoundingBox().getHeight());
        when(player.getDefaultGravity()).thenReturn(0.08);
        when(player.getAirDrag()).thenReturn(0.98F);
        when(player.getSoundCategory()).thenReturn(org.bukkit.SoundCategory.PLAYERS);
        when(player.getSpawnCategory()).thenReturn(org.bukkit.entity.SpawnCategory.MISC);
        when(player.getPistonMoveReaction()).thenReturn(org.bukkit.block.PistonMoveReaction.MOVE);
        when(player.isAlliedTo(nullable(org.bukkit.entity.Entity.class))).thenAnswer(call ->
            EntityAdapterDefaults.alliedTo(player, call.getArgument(0)));
        when(player.collidesAt(nullable(Location.class))).thenAnswer(call ->
            EntityAdapterDefaults.collidesAt(player, call.getArgument(0)));
        when(player.wouldCollideUsing(nullable(org.bukkit.util.BoundingBox.class))).thenAnswer(call ->
            EntityAdapterDefaults.collides(player, call.getArgument(0)));
        when(player.getCategory()).thenReturn(org.bukkit.entity.EntityCategory.NONE);
        when(player.isCollidable()).thenReturn(true);
        when(player.getCollidableExemptions()).thenReturn(java.util.concurrent.ConcurrentHashMap.<UUID>newKeySet());
        when(player.getMaximumNoDamageTicks()).thenReturn(20);
        when(player.isGliding()).thenAnswer(call -> player.getPose() == org.bukkit.entity.Pose.FALL_FLYING);
        when(player.getItemInUse()).thenAnswer(call -> player.isHandRaised() ? player.getActiveItem() : null);
        when(player.hasLineOfSight(nullable(org.bukkit.entity.Entity.class))).thenAnswer(call ->
            EntityAdapterDefaults.hasLineOfSight(player, call.getArgument(0)));
        when(player.hasLineOfSight(nullable(Location.class))).thenAnswer(call ->
            EntityAdapterDefaults.hasLineOfSight(player, call.getArgument(0)));
        when(player.getLineOfSight(nullable(java.util.Set.class), anyInt())).thenAnswer(call ->
            EntityAdapterDefaults.lineOfSight(player, call.getArgument(0), call.getArgument(1)));
        when(player.getTargetBlock(nullable(java.util.Set.class), anyInt())).thenAnswer(call -> {
            var blocks = EntityAdapterDefaults.lineOfSight(player, call.getArgument(0), call.getArgument(1));
            return blocks.isEmpty() ? null : blocks.getLast();
        });
        when(player.getAffectsSpawning()).thenAnswer(call -> affectsSpawning.get());
        doAnswer(call -> { affectsSpawning.set(call.getArgument(0)); return null; }).when(player).setAffectsSpawning(anyBoolean());
        when(player.getCooldownPeriod()).thenAnswer(call -> (float) (20.0 / attackSpeed(player)));
        when(player.getCooledAttackStrength(anyFloat())).thenReturn(1F);
        when(player.getEnderPearls()).thenAnswer(call -> Bukkit.getWorlds().stream()
            .flatMap(world -> world.getEntities().stream()).filter(EnderPearl.class::isInstance).map(EnderPearl.class::cast)
            .filter(pearl -> player.getUniqueId().equals(pearl.getOwnerUniqueId())).toList());
        doAnswer(call -> {
            String text = Objects.requireNonNull(call.getArgument(0), "message");
            if (text.isEmpty()) return null;
            if (text.startsWith("/")) {
                var event = new org.bukkit.event.player.PlayerCommandPreprocessEvent(player, text,
                    new LinkedHashSet<>(host.onlinePlayers()));
                host.manager.callEvent(event);
                if (!event.isCancelled() && event.getMessage().startsWith("/")) {
                    Bukkit.dispatchCommand(player, event.getMessage().substring(1));
                }
            } else {
                CompletableFuture.runAsync(() -> {
                    for (var delivery : ChatEvents.dispatch(host, player, text)) {
                        host.api.playerSendMessage(delivery.recipient(), delivery.text());
                    }
                }).exceptionally(error -> {
                    Bukkit.getLogger().log(java.util.logging.Level.WARNING, "Plugin chat failed", error);
                    return null;
                });
            }
            return null;
        }).when(player).chat(nullable(String.class));
        doAnswer(call -> sendCompletions(packets, player, Action.ADD, call.getArgument(0)))
            .when(player).addCustomChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.REMOVE, call.getArgument(0)))
            .when(player).removeCustomChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.SET, call.getArgument(0)))
            .when(player).setCustomChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.ADD, call.getArgument(0)))
            .when(player).addAdditionalChatCompletions(nullable(Collection.class));
        doAnswer(call -> sendCompletions(packets, player, Action.REMOVE, call.getArgument(0)))
            .when(player).removeAdditionalChatCompletions(nullable(Collection.class));
        doAnswer(call -> {
            packets.send(player.getEntityId(), new ClientboundHurtAnimationPacket(player.getEntityId(),
                call.<Float>getArgument(0) + 90F));
            return null;
        }).when(player).sendHurtAnimation(anyFloat());
        doAnswer(call -> {
            Collection<Player> viewers = call.getArgument(0);
            var packet = new ClientboundHurtAnimationPacket(player.getEntityId(), 0F);
            for (var viewer : viewers) packets.send(viewer.getEntityId(), packet);
            return null;
        }).when(player).broadcastHurtAnimation(nullable(Collection.class));
    }

    private static void attachPlayerState(LiveHost host, Player player) {
        var deathScreenScore = new java.util.concurrent.atomic.AtomicInteger();
        var saturatedRegen = new java.util.concurrent.atomic.AtomicInteger(10);
        var unsaturatedRegen = new java.util.concurrent.atomic.AtomicInteger(80);
        var starvation = new java.util.concurrent.atomic.AtomicInteger(80);
        when(player.getDeathScreenScore()).thenAnswer(call -> deathScreenScore.get());
        doAnswer(call -> { deathScreenScore.set(call.getArgument(0)); return null; }).when(player).setDeathScreenScore(anyInt());
        when(player.getSaturatedRegenRate()).thenAnswer(call -> saturatedRegen.get());
        when(player.getUnsaturatedRegenRate()).thenAnswer(call -> unsaturatedRegen.get());
        when(player.getStarvationRate()).thenAnswer(call -> starvation.get());
        doAnswer(call -> setFoodRate(saturatedRegen, call.getArgument(0))).when(player).setSaturatedRegenRate(anyInt());
        doAnswer(call -> setFoodRate(unsaturatedRegen, call.getArgument(0))).when(player).setUnsaturatedRegenRate(anyInt());
        doAnswer(call -> breakBlock(host, player, call.getArgument(0))).when(player).breakBlock(nullable(org.bukkit.block.Block.class));
        doCallRealMethod().when(player).boostElytra(nullable(org.bukkit.inventory.ItemStack.class));
    }

    private static Void setFoodRate(java.util.concurrent.atomic.AtomicInteger rate, int value) {
        if (value < 0) throw new IllegalArgumentException("Negative food tick rate");
        rate.set(value);
        return null;
    }

    private static boolean breakBlock(LiveHost host, Player player, org.bukkit.block.Block block) {
        if (block == null || block.getWorld() != player.getWorld()) {
            throw new IllegalArgumentException("Block must be in the player's world");
        }
        if (!host.ownsEntity(player) || !host.owns(block.getWorld(), block.getX() >> 4, block.getZ() >> 4)) {
            throw new IllegalStateException("Breaking a block requires the player and block owner");
        }
        var before = block.getBlockData();
        var mode = player.getGameMode();
        if (before.getMaterial().isAir() || mode == org.bukkit.GameMode.SPECTATOR) return false;
        var tool = player.getInventory().getItemInMainHand();
        var event = new org.bukkit.event.block.BlockBreakEvent(block, player);
        host.manager.callEvent(event);
        if (event.isCancelled() || !before.equals(block.getBlockData())) return false;
        if (event.isDropItems() && mode != org.bukkit.GameMode.CREATIVE) return block.breakNaturally(tool);
        block.setType(Material.AIR, false);
        return true;
    }

    private static void attachLivingMethods(LiveHost host, Player player, PlayPackets packets) {
        org.mockito.stubbing.Answer<Object> shared = call ->
            EntityAdapterDefaults.living(player, call.getMethod().getName(), call.getArguments());
        doAnswer(shared).when(player).getTargetEntity(anyInt(), anyBoolean());
        doCallRealMethod().when(player).getTargetEntity(anyInt());
        doAnswer(shared).when(player).getTargetEntityInfo(anyInt(), anyBoolean());
        doCallRealMethod().when(player).getTargetEntityInfo(anyInt());
        doAnswer(shared).when(player).getTargetBlockInfo(anyInt(),
            nullable(com.destroystokyo.paper.block.TargetBlockInfo.FluidMode.class));
        doCallRealMethod().when(player).getTargetBlockInfo(anyInt());
        doAnswer(shared).when(player).getTargetBlockFace(anyInt(), nullable(org.bukkit.FluidCollisionMode.class));
        doAnswer(shared).when(player).getTargetBlockFace(anyInt(),
            nullable(com.destroystokyo.paper.block.TargetBlockInfo.FluidMode.class));
        doCallRealMethod().when(player).getTargetBlockFace(anyInt());
        doAnswer(shared).when(player).getLastTwoTargetBlocks(nullable(java.util.Set.class), anyInt());
        doAnswer(shared).when(player).getMemory(any(org.bukkit.entity.memory.MemoryKey.class));
        doAnswer(shared).when(player).setMemory(any(org.bukkit.entity.memory.MemoryKey.class), nullable(Object.class));
        doAnswer(shared).when(player).getForwardsMovement();
        doAnswer(shared).when(player).getSidewaysMovement();
        doAnswer(shared).when(player).getUpwardsMovement();
        doAnswer(shared).when(player).getBodyYaw();
        doAnswer(shared).when(player).setBodyYaw(anyFloat());
        doAnswer(shared).when(player).getHurtDirection();
        doAnswer(shared).when(player).getNoActionTicks();
        doAnswer(shared).when(player).setNoActionTicks(anyInt());
        doAnswer(shared).when(player).getShieldBlockingDelay();
        doAnswer(shared).when(player).setShieldBlockingDelay(anyInt());
        doAnswer(shared).when(player).getArrowCooldown();
        doAnswer(shared).when(player).setArrowCooldown(anyInt());
        doCallRealMethod().when(player).getNextArrowRemoval();
        doAnswer(shared).when(player).getBeeStingerCooldown();
        doAnswer(shared).when(player).setBeeStingerCooldown(anyInt());
        doCallRealMethod().when(player).getNextBeeStingerRemoval();
        doAnswer(shared).when(player).getCombatTracker();
        doAnswer(shared).when(player).getWaypointStyle();
        doAnswer(shared).when(player).setWaypointStyle(nullable(net.kyori.adventure.key.Key.class));
        doAnswer(shared).when(player).getWaypointColor();
        doAnswer(shared).when(player).setWaypointColor(nullable(org.bukkit.Color.class));
        doAnswer(shared).when(player).isClimbing();
        doAnswer(shared).when(player).isJumping();
        doAnswer(shared).when(player).setJumping(anyBoolean());
        doAnswer(shared).when(player).canBreatheUnderwater();
        doAnswer(shared).when(player).canUseEquipmentSlot(any(EquipmentSlot.class));
        doAnswer(shared).when(player).getDeathSound();
        doAnswer(shared).when(player).getHurtSound();
        doAnswer(shared).when(player).getHurtSound(nullable(org.bukkit.damage.DamageSource.class));
        doAnswer(shared).when(player).getEatingSound(any(org.bukkit.inventory.ItemStack.class));
        doAnswer(shared).when(player).getDrinkingSound(any(org.bukkit.inventory.ItemStack.class));
        doAnswer(shared).when(player).getFallDamageSound(anyInt());
        doAnswer(shared).when(player).getFallDamageSoundBig();
        doAnswer(shared).when(player).getFallDamageSoundSmall();
        doAnswer(shared).when(player).getSoundVolume();
        doAnswer(shared).when(player).getSoundPitch();
        doAnswer(shared).when(player).damageItemStack(any(org.bukkit.inventory.ItemStack.class), anyInt());
        doAnswer(shared).when(player).damageItemStack(any(EquipmentSlot.class), anyInt());
        doAnswer(call -> {
            org.bukkit.entity.Entity target = call.getArgument(0);
            if (target == player || target.getWorld() != player.getWorld()
                    || !(target instanceof org.bukkit.entity.Damageable damageable)) return null;
            if (!host.ownsEntity(player) || !host.ownsEntity(target)) {
                throw new IllegalStateException("Attacking requires the player and target owner");
            }
            float strength = player.getCooledAttackStrength(0.5F);
            if (!AttackEvents.attack(host, player, target, strength).equals("cancel")) {
                double damage = EntityAdapterDefaults.attackDamage(player) * (0.2 + 0.8 * strength * strength);
                if (damage > 0) damageable.damage(damage, player);
            }
            return null;
        }).when(player).attack(any(org.bukkit.entity.Entity.class));
        doAnswer(shared).when(player).knockback(anyDouble(), anyDouble(), anyDouble());
        doAnswer(call -> {
            broadcastSlotBreak(packets, player, call.getArgument(0), player.getWorld().getPlayers());
            return null;
        }).when(player).broadcastSlotBreak(any(EquipmentSlot.class));
        doAnswer(call -> {
            broadcastSlotBreak(packets, player, call.getArgument(0), call.getArgument(1));
            return null;
        }).when(player).broadcastSlotBreak(any(EquipmentSlot.class), anyCollection());
    }

    private static void broadcastSlotBreak(PlayPackets packets, Player player, EquipmentSlot slot, Collection<Player> viewers) {
        if (viewers.isEmpty() || !(player instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft)) return;
        byte type = net.minecraft.world.entity.LivingEntity.entityEventForEquipmentBreak(
            org.bukkit.craftbukkit.CraftEquipmentSlot.getNMS(slot));
        var packet = new net.minecraft.network.protocol.game.ClientboundEntityEventPacket(craft.getHandle(), type);
        for (var viewer : viewers) packets.send(viewer.getEntityId(), packet);
    }

    private static double attackSpeed(Player player) {
        var actual = player.getAttribute(org.bukkit.attribute.Attribute.ATTACK_SPEED);
        if (actual != null) return actual.getValue();
        var hand = org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(player.getInventory().getItemInMainHand());
        var modifiers = hand.getOrDefault(net.minecraft.core.component.DataComponents.ATTRIBUTE_MODIFIERS,
            net.minecraft.world.item.component.ItemAttributeModifiers.EMPTY);
        return modifiers.compute(net.minecraft.world.entity.ai.attributes.Attributes.ATTACK_SPEED, 4.0,
            net.minecraft.world.entity.EquipmentSlot.MAINHAND);
    }

    private static Object sendCompletions(PlayPackets packets, Player player, Action action, Collection<String> entries) {
        if (player.isOnline()) {
            packets.send(player.getEntityId(), new ClientboundCustomChatCompletionsPacket(action, List.copyOf(entries)));
        }
        return null;
    }

    static final class PlayPackets {
        private final MethodHandle send;

        PlayPackets(SymbolLookup symbols) {
            send = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_virtual_packet"),
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT));
        }

        boolean send(int player, Packet<? super ClientGamePacketListener> packet) {
            var registry = org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry();
            var buffer = new RegistryFriendlyByteBuf(Unpooled.buffer(), registry);
            try (var arena = Arena.ofConfined()) {
                GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registry)).codec().encode(buffer, packet);
                int size = buffer.readableBytes();
                byte[] bytes = new byte[size];
                buffer.readBytes(bytes);
                return (int) send.invokeExact(player, arena.allocateFrom(JAVA_BYTE, bytes), size) == 1;
            } catch (RuntimeException | Error failure) {
                throw failure;
            } catch (Throwable failure) {
                throw new IllegalStateException("Could not send play packet", failure);
            } finally {
                buffer.release();
            }
        }
    }

    @Override int onEdit(long nameHi, long nameLo, long uuidHi, long uuidLo,
                         int x, int y, int z, int old, int next,
                         int ax, int ay, int az, int hand, int item, int count) {
        if (owns(98, 2)) throw new AssertionError("Unexpected live region owner");
        var name = playerName(nameHi, nameLo);
        var player = actor(name, new UUID(uuidHi, uuidLo));
        var pos = new BlockPos(x, y, z);
        var against = new BlockPos(ax, ay, az);
        boolean breaking = hand == -1;
        if (!(breaking ? LiveClient.TARGET : LiveClient.PLACED).equals(pos)
            || (!breaking && !against.equals(pos.below()))) {
            throw new AssertionError("Unexpected live block coordinates");
        }
        var target = blocks.world.getBlockAt(x, y, z);
        var preview = (CraftBlockData) target.getBlockData();
        if (Block.getId(preview.getState()) != (breaking ? old : next)) {
            throw new AssertionError("Incorrect placement preview");
        }
        boolean leaked = CompletableFuture.supplyAsync(() -> {
            if (owns(x >> 4, z >> 4)) return true;
            try {
                target.getType();
                return true;
            } catch (IllegalStateException expected) {
                return false;
            }
        }).join();
        if (leaked) throw new AssertionError("Live block escaped its owner");
        var held = breaking ? null : new ItemStack(BuiltInRegistries.ITEM.byId(item), count);
        var slot = hand == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
        return BlockEvents.dispatch(manager, blocks.world, player, pos, Block.stateById(old), against, held, slot);
    }

    void exercise(JavaPlugin plugin) throws Throwable {
        this.plugin = plugin;
        permissions = new PermissibleBase(null);
        try {
            runSession();
            runSession();
        } finally {
            permissions.clearPermissions();
        }
        String owner = "owner " + UUIDUtil.createOfflinePlayerUUID(LiveClient.PLAYER) + " true";
        var expected = List.of(
            "break low GRASS_BLOCK false", owner, "break monitor true true 0",
            "place low AIR GRASS_BLOCK GLASS GLASS OFF_HAND false", "held PluginPlayer 3", "place monitor true true",
            "place low AIR GRASS_BLOCK DIRT DIRT HAND true", "held PluginPlayer 4",
            "place high DIRT true", "place monitor false false",
            "place low AIR GRASS_BLOCK STONE STONE HAND true", "held PluginPlayer 5",
            "place high STONE true", "place monitor false true",
            "break low GRASS_BLOCK true", owner, "break high", "break monitor false false 3");
        var trace = plugin.getClass().getMethod("snapshot").invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError("Live plugin trace " + trace);
        System.out.println("Live plugin trace " + trace);
    }

    void verifyRetired(JavaPlugin plugin) throws Throwable {
        if (plugin.isEnabled() || !HandlerList.getRegisteredListeners(plugin).isEmpty()
            || plugin.getResource("plugin.yml") != null) {
            throw new AssertionError("Live plugin was not disabled");
        }
        blocks.verifyRetired();
    }
}
