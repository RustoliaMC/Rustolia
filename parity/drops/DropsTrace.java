import ca.spottedleaf.moonrise.patches.collisions.CollisionUtil;
import ca.spottedleaf.moonrise.patches.chunk_system.level.entity.ChunkEntitySlices;
import ca.spottedleaf.moonrise.patches.chunk_system.level.entity.EntityLookup;
import net.minecraft.server.level.FullChunkStatus;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.entity.CraftItem;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.HashedStack;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.RegistryLayer;
import net.minecraft.util.Mth;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.ItemLore;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import net.minecraft.world.level.storage.ValueInput;
import net.minecraft.world.level.storage.ValueOutput;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import org.mockito.Answers;
import static org.mockito.Mockito.*;

public class DropsTrace {
    private static final int ID = 16397;
    private static final UUID UUID_VALUE = new UUID(-44L, 93L);
    private static final Vec3 START = new Vec3(-17.25, 68.25, 8.5);
    private static final Vec3 VELOCITY = new Vec3(0.32, 0.2, -0.07);

    private static <T extends PacketListener> void write(DataOutputStream out, ProtocolInfo<T> protocol,
                                                       Packet<? super T> packet) throws Exception {
        var bytes = Unpooled.buffer();
        try {
            protocol.codec().encode(bytes, packet);
            out.writeInt(bytes.readableBytes());
            bytes.getBytes(bytes.readerIndex(), out, bytes.readableBytes());
            var decoded = protocol.codec().decode(bytes);
            if (!decoded.type().equals(packet.type()) || bytes.isReadable()) throw new AssertionError(packet.type());
        } finally {
            bytes.release();
        }
    }

    private static void set(Class<?> owner, Object object, String name, Object value) throws Exception {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        field.set(object, value);
    }

    // Use ItemEntity's actual tick, gravity and friction. Provide an isolated
    // floor and wall instead of a server world. Resolve each requested move
    // with Moonrise and apply the game's ordinary collision restitution.
    private static void trajectory(DataOutputStream out, ItemStack stack) throws Exception {
        var level = mock(Level.class);
        var worldConfig = new io.canvasmc.canvas.WorldConfig();
        when(level.canvasConfig()).thenReturn(worldConfig);
        when(level.noCollision(any(Entity.class), any(AABB.class))).thenReturn(true);
        when(level.getBlockState(any())).thenReturn(Blocks.STONE.defaultBlockState());
        var colliders = List.of(new AABB(-100, 63, -100, 100, 64, 100), new AABB(-14, 64, -100, -13, 80, 100));
        var restitution = Entity.class.getDeclaredMethod("restituteMovementAfterCollisions",
            BlockState.class, boolean.class, boolean.class, Vec3.class);
        restitution.setAccessible(true);
        class Box {
            Vec3 pos = START;
            boolean grounded;
            AABB bounds() { return EntityTypes.ITEM.getDimensions().makeBoundingBox(pos); }
            void move(ItemEntity entity, Vec3 delta) throws Exception {
                Vec3 moved = CollisionUtil.performAABBCollisions(delta, bounds(), colliders);
                if (moved.lengthSqr() > 1.0E-7 || delta.lengthSqr() - moved.lengthSqr() < 1.0E-7) {
                    pos = pos.add(moved);
                }
                boolean cx = !Mth.equal(delta.x, moved.x), cz = !Mth.equal(delta.z, moved.z);
                entity.verticalCollision = delta.y != moved.y;
                entity.verticalCollisionBelow = grounded = entity.verticalCollision && delta.y < 0;
                if (entity.verticalCollision || cx || cz) {
                    restitution.invoke(entity, Blocks.STONE.defaultBlockState(), cx, cz, moved);
                }
            }
        }
        Box box = new Box();
        var drop = mock(ItemEntity.class, call -> switch (call.getMethod().getName()) {
            case "tick", "getDeltaMovement", "setDeltaMovement", "getGravity", "getDefaultGravity",
                 "applyGravity", "getAirDrag", "getEffectiveGravity" -> call.callRealMethod();
            case "getItem" -> stack;
            case "getId" -> ID;
            case "level" -> level;
            case "getX" -> box.pos.x;
            case "getY" -> box.pos.y;
            case "getZ" -> box.pos.z;
            case "onGround" -> box.grounded;
            case "getBoundingBox" -> box.bounds();
            case "move" -> { box.move((ItemEntity)call.getMock(), call.getArgument(1)); yield null; }
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        set(Entity.class, drop, "despawnTime", -1);
        set(ItemEntity.class, drop, "despawnRate", 6000);
        drop.setDeltaMovement(VELOCITY);
        drop.pickupDelay = 10;
        drop.frictionState = net.kyori.adventure.util.TriState.NOT_SET;
        for (int i = 1; i <= 100; ++i) {
            drop.tickCount = i;
            drop.needsSync = false;
            drop.tick();
            for (var v : List.of(box.pos, drop.getDeltaMovement())) {
                out.writeDouble(v.x); out.writeDouble(v.y); out.writeDouble(v.z);
            }
            out.writeBoolean(box.grounded);
            out.writeBoolean(drop.needsSync);
            out.writeInt(drop.age);
            out.writeInt(drop.pickupDelay);
        }
    }

    // Keep the game's throw direction code. The constructed ItemEntity only
    // needs the motion setter and getter, so no live Level is required.
    private static void throwing(DataOutputStream out, ItemStack stack) throws Exception {
        var player = mock(Player.class);
        set(Entity.class, player, "random", new net.minecraft.world.level.levelgen.LegacyRandomSource(777));
        when(player.getEyeY()).thenReturn(START.y + 1.62);
        when(player.getX()).thenReturn(START.x);
        when(player.getZ()).thenReturn(START.z);
        when(player.getXRot()).thenReturn(36.5F);
        when(player.getYRot()).thenReturn(-107.125F);
        doCallRealMethod().when(player).createItemStackToDrop(any(), anyBoolean(), anyBoolean());
        try (var construction = mockConstruction(ItemEntity.class, (drop,context) -> {
            for (int n=1;n<=3;++n) out.writeDouble((Double)context.arguments().get(n));
            doCallRealMethod().when(drop).setDeltaMovement(anyDouble(), anyDouble(), anyDouble());
            doCallRealMethod().when(drop).setDeltaMovement(any(Vec3.class));
            doCallRealMethod().when(drop).getDeltaMovement();
        })) {
            var drop = player.createItemStackToDrop(stack, false, true);
            verify(drop).setPickUpDelay(40);
            verify(drop).setThrower(player);
            var v = drop.getDeltaMovement();
            out.writeDouble(v.x); out.writeDouble(v.y); out.writeDouble(v.z);
        }
    }

    private static void saved(Path dir, HolderLookup.Provider lookup) throws Exception {
        var problems = new ProblemReporter.Collector();
        var input = TagValueInput.create(problems, lookup, NbtIo.read(dir.resolve("rust.nbt")));
        var output = TagValueOutput.createWithContext(problems, lookup);
        ItemStack[] slot = {ItemStack.EMPTY};
        var drop = mock(ItemEntity.class, call -> switch(call.getMethod().getName()) {
            case "readAdditionalSaveData", "addAdditionalSaveData" -> call.callRealMethod();
            case "getItem" -> slot[0];
            case "setItem" -> { slot[0] = call.getArgument(0); yield null; }
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        var read = ItemEntity.class.getDeclaredMethod("readAdditionalSaveData", ValueInput.class);
        read.setAccessible(true);
        read.invoke(drop, input);
        if (!slot[0].is(Items.DIAMOND_PICKAXE) || slot[0].getDamageValue() != 131 ||
            drop.pickupDelay != 40 || drop.age != 167 || drop.health != 5 ||
            !drop.target.equals(new UUID(1,2)) || !drop.thrower.getUUID().equals(new UUID(3,4))) {
            throw new AssertionError("ground item NBT");
        }
        drop.pickupDelay = 0;
        drop.age = -32768;
        drop.frictionState = net.kyori.adventure.util.TriState.FALSE;
        slot[0].setDamageValue(134);
        var write = ItemEntity.class.getDeclaredMethod("addAdditionalSaveData", ValueOutput.class);
        write.setAccessible(true);
        write.invoke(drop, output);
        if (!problems.isEmpty()) throw new AssertionError(problems.getReport());
        NbtIo.write(output.buildResult(), dir.resolve("java.nbt"));
    }

    @SuppressWarnings("unchecked")
    // Player.aiStep expands the active pose. Moonrise's ChunkEntitySlices
    // checks AABB.intersects directly, including the nearest double to a face.
    private static void pickupBounds(DataOutputStream out, Player player) throws Exception {
        for (var pose : List.of(Pose.STANDING, Pose.CROUCHING, Pose.SWIMMING)) {
            doCallRealMethod().when(player).getDefaultDimensions(pose);
            var area = player.getDefaultDimensions(pose).makeBoundingBox(START).inflate(1.0, 0.5, 1.0);
            for (var type : List.of(EntityTypes.ITEM, EntityTypes.EXPERIENCE_ORB)) {
                var dims = type.getDimensions();
                double r = dims.width() / 2.0;
                double[] edges = {area.minX-r, area.maxX+r, area.minY-dims.height(),
                                  area.maxY, area.minZ-r, area.maxZ+r};
                for (int face = 0; face < edges.length; ++face) {
                    double edge = edges[face];
                    for (double n : new double[]{Math.nextDown(edge), edge, Math.nextUp(edge)}) {
                        double[] point = {START.x, START.y, START.z};
                        point[face/2] = n;
                        var target = new Vec3(point[0], point[1], point[2]);
                        for (double coord : point) out.writeDouble(coord);
                        out.writeBoolean(dims.makeBoundingBox(target).intersects(area));
                    }
                }
            }
        }
    }

    private static void dropSettings(Path dir, DataOutputStream out) throws Exception {
        // Exercise Spigot's own defaults and dimension lookup in isolation.
        // Running its global startup would also rewrite the input file.
        var config = new org.bukkit.configuration.file.YamlConfiguration();
        var type = org.spigotmc.SpigotWorldConfig.class;
        var world = mock(type, Answers.CALLS_REAL_METHODS);
        set(type, world, "config", config);
        set(type, world, "worldName", "minecraft:overworld");
        var merge = type.getDeclaredMethod("itemMerge");
        var rate = type.getDeclaredMethod("itemDespawnRate");
        merge.setAccessible(true);
        rate.setAccessible(true);
        for (int i = 0; i < 8; i++) {
            var base = "world-settings.default.";
            var local = "world-settings.minecraft:overworld.";
            config.set(base + "merge-radius.item", (i & 1) == 0 ? null : 1.75);
            config.set(base + "item-despawn-rate", (i & 1) == 0 ? null : 42);
            config.set(local + "merge-radius.item", (i & 2) == 0 ? null : 0.875);
            config.set(local + "item-despawn-rate", (i & 4) == 0 ? null : 8191);
            Files.writeString(dir.resolve("item" + i + ".yml"), config.saveToString());
            merge.invoke(world);
            rate.invoke(world);
            out.writeDouble(world.itemMerge);
            out.writeInt(world.itemDespawnRate);
        }
    }

    // The fixture lists expected traversal order. Entities enter each
    // section in ID order, including two in the same vertical section.
    static void pickupOrder(Path order) throws Exception {
        var level = mock(Level.class);
        var lookup = mock(EntityLookup.class,
            withSettings().useConstructor(level, null).defaultAnswer(CALLS_REAL_METHODS));
        var expected = new java.util.ArrayList<Integer>();
        var positions = new java.util.TreeMap<Integer, Vec3>();
        for (String row : Files.readAllLines(order)) {
            String[] fields = row.split("\t");
            int id = Integer.parseInt(fields[0]);
            expected.add(id);
            positions.put(id, new Vec3(Double.parseDouble(fields[1]),
                Double.parseDouble(fields[2]), Double.parseDouble(fields[3])));
        }
        positions.forEach((id, pos) -> {
            int x = Mth.floor(pos.x) >> 4, z = Mth.floor(pos.z) >> 4;
            var chunk = lookup.getChunk(x, z);
            if (chunk == null) {
                chunk = new ChunkEntitySlices(level, x, z, FullChunkStatus.FULL, null, -4, 19);
                lookup.addChunk(x, z, chunk);
            }
            var entity = mock(ItemEntity.class);
            when(entity.getId()).thenReturn(id);
            doReturn(EntityTypes.ITEM).when(entity).getType();
            var bounds = EntityTypes.ITEM.getDimensions().makeBoundingBox(pos);
            when(entity.getBoundingBox()).thenReturn(bounds);
            if (!chunk.addEntity(entity, Mth.floor(pos.y) >> 4)) throw new AssertionError(id);
        });
        var found = new java.util.ArrayList<Entity>();
        lookup.getEntities((Entity) null, new AABB(-1.3,79.5,14.7,1.3,82.3,17.3), found, null);
        var actual = found.stream().map(Entity::getId).toList();
        if (!actual.equals(expected)) throw new AssertionError("EntityLookup order " + actual);
    }

    // Exercise the real section transfer path. The per-section list used
    // for pickup and the chunk-wide list traversed by save() are distinct.
    static void movingPickups(Path trace) throws Exception {
        var level = mock(Level.class);
        when(level.getMinSectionY()).thenReturn(-4);
        when(level.getMaxSectionY()).thenReturn(19);
        var lookup = mock(EntityLookup.class,
            withSettings().useConstructor(level, null).defaultAnswer(CALLS_REAL_METHODS));
        var move = EntityLookup.class.getDeclaredMethod("moveEntity", Entity.class);
        move.setAccessible(true);
        var entities = new ItemEntity[7];
        var positions = new Vec3[7];
        var sections = new int[7][3];
        var lines = new java.util.ArrayList<String>();
        class Slices {
            ChunkEntitySlices load(int x) {
                var chunk = new ChunkEntitySlices(level, x, 0, FullChunkStatus.FULL, null, -4, 19);
                lookup.addChunk(x, 0, chunk);
                return chunk;
            }
            void add(int id, double x, double y) {
                var entity = entities[id] = mock(ItemEntity.class);
                positions[id] = new Vec3(x,y,8.5);
                var section = sections[id];
                section[0] = Mth.floor(x) >> 4;
                section[1] = Mth.floor(y) >> 4;
                when(entity.getId()).thenReturn(id);
                doReturn(EntityTypes.ITEM).when(entity).getType();
                when(entity.getBoundingBox()).thenAnswer(c -> EntityTypes.ITEM.getDimensions().makeBoundingBox(positions[id]));
                when(entity.blockPosition()).thenAnswer(c -> net.minecraft.core.BlockPos.containing(positions[id]));
                when(entity.moonrise$getSectionX()).thenAnswer(c -> section[0]);
                when(entity.moonrise$getSectionY()).thenAnswer(c -> section[1]);
                when(entity.moonrise$getSectionZ()).thenAnswer(c -> section[2]);
                doAnswer(c -> { section[0] = c.getArgument(0); return null; }).when(entity).moonrise$setSectionX(anyInt());
                doAnswer(c -> { section[1] = c.getArgument(0); return null; }).when(entity).moonrise$setSectionY(anyInt());
                doAnswer(c -> { section[2] = c.getArgument(0); return null; }).when(entity).moonrise$setSectionZ(anyInt());
                if (!lookup.getChunk(section[0],0).addEntity(entity,section[1])) throw new AssertionError(id);
            }
            void transfer(int id, double x, double y) throws Exception {
                positions[id] = new Vec3(x,y,8.5);
                move.invoke(lookup, entities[id]);
            }
            void remove(int id) {
                if (!lookup.getChunk(sections[id][0],0).removeEntity(entities[id],sections[id][1])) throw new AssertionError(id);
            }
            String ids(List<Entity> values) {
                return values.stream().map(e -> Integer.toString(e.getId())).collect(java.util.stream.Collectors.joining(","));
            }
            void record(String step) {
                var found = new java.util.ArrayList<Entity>();
                lookup.getEntities((Entity)null, new AABB(14.7,79.5,7.2,17.3,82.3,9.8), found, null);
                lines.add(step + "\t" + ids(found) + "\t" + ids(lookup.getChunk(1,0).getAllEntities()));
            }
        }
        var slices = new Slices();
        slices.load(0);
        slices.load(1);
        slices.add(1,15.875,80.125);
        slices.add(2,16.125,79.875);
        for (int i=3;i<=6;++i) slices.add(i,16.125,80.125);
        slices.record("initial");
        slices.transfer(1,16.125,80.125);
        slices.record("cross");
        slices.transfer(2,16.125,80.125);
        slices.record("rise");
        slices.transfer(3,16.5,80.125);
        slices.record("within");
        slices.remove(4);
        slices.record("remove_middle");
        slices.remove(3);
        slices.record("remove_first");
        slices.transfer(5,16.125,79.875);
        slices.record("descend");
        slices.transfer(5,16.125,80.125);
        slices.record("return_vertical");
        slices.transfer(1,15.875,80.125);
        slices.record("leave");
        slices.transfer(1,16.125,80.125);
        slices.record("return_horizontal");
        var chunk = lookup.getChunk(1,0);
        var saved = chunk.getAllEntities();
        for (var entity : saved) slices.remove(entity.getId());
        for (var entity : saved) chunk.addEntity(entity,sections[entity.getId()][1]);
        slices.record("reopen");
        Files.write(trace, lines);
    }

    static void partialPickup() {
        var level = mock(Level.class, RETURNS_DEEP_STUBS);
        var player = mock(Player.class);
        var view = mock(CraftPlayer.class);
        var itemView = mock(CraftItem.class);
        when(view.getCanPickupItems()).thenReturn(true);
        when(player.getBukkitEntity()).thenReturn(view);
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        for (int i = 0; i < 36; ++i) inventory.setItem(i, new ItemStack(Items.DIAMOND, 64));
        inventory.setItem(0, new ItemStack(Items.DIAMOND, 62));
        var item = mock(ItemEntity.class);
        var stack = new ItemStack(Items.DIAMOND, 13);
        when(item.level()).thenReturn(level);
        when(item.getBukkitEntity()).thenReturn(itemView);
        when(item.getItem()).thenReturn(stack);
        doCallRealMethod().when(item).playerTouch(player);
        item.playerTouch(player);
        verify(player, never()).take(any(), anyInt());
        if (stack.getCount() != 11 || inventory.getItem(0).getCount() != 64)
            throw new AssertionError("partial pickup");
        item.playerTouch(player);
        verify(player, never()).take(any(), anyInt());
        if (stack.getCount() != 11 || item.pickupDelay != -1) throw new AssertionError("full pickup");
        // Release a slot and pick up the remainder. Only this touch animates.
        inventory.setItem(1, ItemStack.EMPTY);
        item.playerTouch(player);
        verify(player).take(item, 11);
        if (inventory.getItem(1).getCount() != 11) throw new AssertionError("remaining pickup");
        // Creative Inventory.add discards overflow after a partial transfer.
        when(player.hasInfiniteMaterials()).thenReturn(true);
        inventory.setItem(0, new ItemStack(Items.DIAMOND, 62));
        inventory.setItem(1, new ItemStack(Items.DIAMOND, 64));
        stack.setCount(13);
        item.playerTouch(player);
        verify(player).take(item, 13);
        verify(item, times(2)).discard(org.bukkit.event.entity.EntityRemoveEvent.Cause.PICKUP);
        if (inventory.getItem(0).getCount() != 64) throw new AssertionError("creative pickup");
    }

    private static void lore(DataOutputStream out, ProtocolInfo<ClientGamePacketListener> client,
                             RegistryAccess registries, EntityDataAccessor<ItemStack> accessor) throws Exception {
        var stack = new ItemStack(Items.STONE, 32);
        stack.set(DataComponents.CUSTOM_NAME, Component.literal("Parcel"));
        stack.set(DataComponents.LORE, new ItemLore(List.of(Component.literal("North"), Component.empty(), Component.literal("🌎"))));
        stack.set(DataComponents.REPAIR_COST, 3);
        var config = io.canvasmc.canvas.GlobalConfiguration.getInstance().networking;
        boolean saved = config.stripLoreFromEntityItems;
        var bytes = new RegistryFriendlyByteBuf(Unpooled.buffer(), registries);
        try {
            DataComponentPatch.DELIMITED_STREAM_CODEC.encode(bytes, stack.getComponentsPatch());
            out.writeInt(bytes.readableBytes());
            bytes.readBytes(out, bytes.readableBytes());
            for (boolean strip : new boolean[]{false, true, false}) {
                config.stripLoreFromEntityItems = strip;
                write(out, client, new ClientboundSetEntityDataPacket(ID,
                    List.of(SynchedEntityData.DataValue.create(accessor, stack))));
            }
            var hashes = registries.createSerializationContext(net.minecraft.util.HashOps.CRC32C_INSTANCE);
            var carried = HashedStack.create(stack, c -> c.encodeValue(hashes).getOrThrow().asInt());
            var changes = new it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap<HashedStack>();
            changes.put(36, HashedStack.EMPTY);
            ServerboundContainerClickPacket.STREAM_CODEC.encode(bytes, new ServerboundContainerClickPacket(
                0, 0, (short)36, (byte)0, net.minecraft.world.inventory.ContainerInput.PICKUP, changes, carried));
            out.writeInt(bytes.readableBytes());
            bytes.readBytes(out, bytes.readableBytes());
        } finally {
            config.stripLoreFromEntityItems = saved;
            bytes.release();
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = net.minecraft.data.registries.VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        var dir = Path.of(args[0]);
        saved(dir, lookup);
        var registries = RegistryLayer.createRegistryAccess().compositeAccess();
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registries));
        var instance = mock(MinecraftServer.class);
        var enchantments = new net.minecraft.core.MappedRegistry<>(
            net.minecraft.core.registries.Registries.ENCHANTMENT, com.mojang.serialization.Lifecycle.stable());
        when(instance.registryAccess()).thenReturn(
            new net.minecraft.core.RegistryAccess.ImmutableRegistryAccess(List.of(enchantments)).freeze());
        try (var serverFacade = mockStatic(MinecraftServer.class);
             var out = new DataOutputStream(Files.newOutputStream(dir.resolve("trace")))) {
            serverFacade.when(MinecraftServer::getServer).thenReturn(instance);
            var config = new GlobalConfiguration();
            config.anticheat = config.new Anticheat();
            var anti = config.anticheat;
            anti.obfuscation = anti.new Obfuscation();
            var obfuscation = anti.obfuscation;
            obfuscation.items = obfuscation.new Items();
            obfuscation.items.bindDataSanitizer();
            set(GlobalConfiguration.class, null, "instance", config);
            var field = ItemEntity.class.getDeclaredField("DATA_ITEM");
            field.setAccessible(true);
            var accessor = (EntityDataAccessor<ItemStack>)field.get(null);
            var stone = new ItemStack(Items.STONE, 32);
            var tool = new ItemStack(Items.DIAMOND_PICKAXE);
            tool.setDamageValue(131);
            write(out, client, new ClientboundAddEntityPacket(ID, UUID_VALUE, START.x, START.y, START.z,
                0, 0, EntityTypes.ITEM, 0, VELOCITY, 0));
            for (var v : List.of(VELOCITY, Vec3.ZERO, new Vec3(-9, 4, 7), new Vec3(1e-8, 3e-5, 0),
                                  new Vec3(-6e15, 77777, 3e-5))) {
                write(out, client, new ClientboundSetEntityMotionPacket(ID, v));
            }
            write(out, client, new ClientboundEntityPositionSyncPacket(ID, PositionPath.of(START), 0, 0, false));
            for (var stack : List.of(stone, tool)) {
                write(out, client, new ClientboundSetEntityDataPacket(ID,
                    List.of(SynchedEntityData.DataValue.create(accessor, stack))));
            }
            lore(out, client, registries, accessor);
            write(out, client, new ClientboundTakeItemEntityPacket(ID, 517, 32));
            write(out, client, new ClientboundRemoveEntitiesPacket(ID));
            for (int a = 1; a <= 64; ++a) {
                for (int b = 1; b <= 64; ++b) {
                    var first = new ItemStack(Items.STONE, a);
                    var second = new ItemStack(Items.STONE, b);
                    boolean merge = ItemEntity.areMergable(first, second);
                    out.writeBoolean(merge);
                    if (merge) {
                        var to = a > b ? first : second;
                        var from = a > b ? second : first;
                        var combined = ItemEntity.merge(to, from, 64);
                        out.writeByte((a>b ? combined : from).getCount());
                        out.writeByte((a>b ? from : combined).getCount());
                    }
                }
            }
            var player = mock(Player.class);
            for (int i=0; i<10; ++i) {
                var inventory = new Inventory(player, new EntityEquipment());
                inventory.setSelectedSlot(3);
                for (int j=0;j<36;++j) inventory.setItem(j,new ItemStack(Items.DIRT,64));
                inventory.setItem(3,new ItemStack(Items.STONE,64-i));
                inventory.setItem(0,new ItemStack(Items.STONE,57));
                inventory.setItem(Inventory.SLOT_OFFHAND,new ItemStack(Items.STONE,59));
                if (i>=5) inventory.setItem(2, ItemStack.EMPTY);
                var stack = new ItemStack(Items.STONE, 19-i);
                int canHold = inventory.canHold(stack);
                inventory.add(stack);
                out.writeByte(canHold);
                out.writeByte(stack.getCount());
                for (int j : new int[]{0,2,3,Inventory.SLOT_OFFHAND}) out.writeByte(inventory.getItem(j).getCount());
            }
            trajectory(out, stone);
            throwing(out, stone);
            pickupBounds(out, player);
            dropSettings(dir, out);
            pickupOrder(Path.of(args[1]));
            partialPickup();
            movingPickups(dir.resolve("moving.tsv"));
        }
    }
}
