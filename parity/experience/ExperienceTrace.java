import ca.spottedleaf.moonrise.patches.collisions.CollisionUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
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
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.level.material.Fluids;
import org.bukkit.Bukkit;
import org.bukkit.plugin.PluginManager;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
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

public class ExperienceTrace {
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

    // Use ExperienceOrb's actual tick, gravity and friction. Provide an isolated
    // floor and wall instead of a server world. Resolve each requested move
    // with Moonrise and apply the game's ordinary collision restitution.
    private static void trajectory(DataOutputStream out, int scenario) throws Exception {
        var level = mock(Level.class);
        var worldConfig = new io.canvasmc.canvas.WorldConfig();
        when(level.canvasConfig()).thenReturn(worldConfig);
        when(level.noCollision(any(AABB.class))).thenReturn(true);
        when(level.getBlockState(any())).thenReturn(Blocks.STONE.defaultBlockState());
        when(level.getFluidState(any())).thenReturn(Fluids.EMPTY.defaultFluidState());
        var colliders = List.of(new AABB(-100, 63, -100, 100, 64, 100), new AABB(-14, 64, -100, -13, 80, 100));
        var restitution = Entity.class.getDeclaredMethod("restituteMovementAfterCollisions",
            BlockState.class, boolean.class, boolean.class, Vec3.class);
        restitution.setAccessible(true);
        class Box {
            Vec3 pos = START;
            boolean grounded;
            AABB bounds() { return EntityTypes.EXPERIENCE_ORB.getDimensions().makeBoundingBox(pos); }
            void move(ExperienceOrb entity, Vec3 delta) throws Exception {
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
        var drop = mock(ExperienceOrb.class, call -> switch (call.getMethod().getName()) {
            case "tick", "getDeltaMovement", "setDeltaMovement", "getGravity", "getDefaultGravity",
                 "applyGravity", "getAirDrag", "getEffectiveGravity" -> call.callRealMethod();
            case "isEyeInFluid" -> scenario == 2;
            case "getId" -> ID;
            case "level" -> level;
            case "getX" -> box.pos.x;
            case "getY" -> box.pos.y;
            case "getZ" -> box.pos.z;
            case "onGround" -> box.grounded;
            case "getBoundingBox" -> box.bounds();
            case "move" -> { box.move((ExperienceOrb)call.getMock(), call.getArgument(1)); yield null; }
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        set(Entity.class, drop, "despawnTime", -1);
        drop.setDeltaMovement(VELOCITY);
        if (scenario == 1) {
            // A retained target does not fire a Bukkit target transition.
            var player = mock(Player.class);
            when(player.getX()).thenReturn(-19.25);
            when(player.getY()).thenReturn(65.0);
            when(player.getZ()).thenReturn(9.5);
            when(player.getEyeHeight()).thenReturn(1.62F);
            set(ExperienceOrb.class, drop, "followingPlayer", player);
        }
        for (int i = 1; i <= 100; ++i) {
            drop.tickCount = i;
            drop.needsSync = false;
            drop.tick();
            for (var v : List.of(box.pos, drop.getDeltaMovement())) {
                out.writeDouble(v.x); out.writeDouble(v.y); out.writeDouble(v.z);
            }
            out.writeBoolean(box.grounded);
            out.writeBoolean(drop.needsSync);
        }
    }

    private static void saved(Path dir, HolderLookup.Provider lookup) throws Exception {
        var problems = new ProblemReporter.Collector();
        var input = TagValueInput.create(problems, lookup, NbtIo.read(dir.resolve("rust.nbt")));
        var output = TagValueOutput.createWithContext(problems, lookup);
        int[] value = {0};
        var orb = mock(ExperienceOrb.class, call -> switch(call.getMethod().getName()) {
            case "readAdditionalSaveData", "addAdditionalSaveData" -> call.callRealMethod();
            case "getValue" -> value[0];
            case "setValue" -> { value[0] = call.getArgument(0); yield null; }
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        var read = ExperienceOrb.class.getDeclaredMethod("readAdditionalSaveData", ValueInput.class);
        read.setAccessible(true);
        read.invoke(orb, input);
        if (value[0] != 130001 || orb.count != 7) throw new AssertionError("Rust orb data");
        orb.count = 4;
        orb.setValue(160001);
        orb.spawnReason = org.bukkit.entity.ExperienceOrb.SpawnReason.FURNACE;
        orb.sourceEntityId = new UUID(1,2);
        orb.triggerEntityId = new UUID(3,4);
        var write = ExperienceOrb.class.getDeclaredMethod("addAdditionalSaveData", ValueOutput.class);
        write.setAccessible(true);
        write.invoke(orb, output);
        var profile = TagValueInput.create(problems, lookup, NbtIo.read(dir.resolve("player.nbt")));
        if (profile.getFloatOr("XpP", -1) != 0.75F || profile.getIntOr("XpLevel", -1) != 15
            || profile.getIntOr("XpTotal", -1) != 333 || profile.getIntOr("XpSeed", -1) != -444
            || profile.getIntOr("Score", -1) != 777) throw new AssertionError("Rust player data");
        if (!problems.isEmpty()) throw new AssertionError(problems.getReport());
        NbtIo.write(output.buildResult(), dir.resolve("java.nbt"));
    }

    private static void groups(DataOutputStream out, boolean fast) throws Exception {
        var level = mock(ServerLevel.class);
        var config = new io.canvasmc.canvas.WorldConfig();
        config.entities.fastOrbs = fast;
        when(level.canvasConfig()).thenReturn(config);
        when(level.getRandom()).thenReturn(new net.minecraft.world.level.levelgen.LegacyRandomSource(321));
        var orb = mock(ExperienceOrb.class);
        when(orb.level()).thenReturn(level);
        when(orb.isAlive()).thenReturn(true);
        when(orb.getId()).thenReturn(ID);
        when(orb.getValue()).thenReturn(17);
        var canMerge = ExperienceOrb.class.getDeclaredMethod("canMerge", ExperienceOrb.class, int.class, int.class);
        canMerge.setAccessible(true);
        for (int delta=-84;delta<=84;++delta) {
            for (int value : new int[]{1,17}) {
                out.writeBoolean((boolean)canMerge.invoke(null, orb, ID+delta, value));
            }
        }
        // Delegate splitting and the early return to the real Canvas award method.
        try (var constructed = mockConstruction(ExperienceOrb.class, (obj,ctx) -> out.writeInt((int)ctx.arguments().get(3)))) {
            for (int amount : new int[]{-1,0,1,2,4,8,999,4957,4958,100003,162670130,Integer.MAX_VALUE}) {
                ExperienceOrb.award(level, START, amount);
                out.writeInt(0);
            }
        }
        var player = mock(ServerPlayer.class);
        when(player.getItemBySlot(any())).thenReturn(ItemStack.EMPTY);
        int[] score = {0};
        doAnswer(call -> { score[0] += (int)call.getArgument(0); return null; }).when(player).giveExperiencePoints(anyInt());
        doCallRealMethod().when(orb).playerTouch(any());
        orb.count = 4;
        for (int i=0;i<4;++i) {
            if (player.takeXpDelay > 0) --player.takeXpDelay;
            orb.playerTouch(player);
            out.writeInt(player.takeXpDelay);
            out.writeInt(orb.count);
            out.writeInt(score[0]);
        }
    }

    @SuppressWarnings("unchecked")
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
        try (var bukkit = mockStatic(Bukkit.class);
             var serverFacade = mockStatic(MinecraftServer.class);
             var out = new DataOutputStream(Files.newOutputStream(dir.resolve("trace")))) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(mock(PluginManager.class));
            serverFacade.when(MinecraftServer::getServer).thenReturn(instance);
            var config = new GlobalConfiguration();
            config.misc = config.new Misc();
            config.anticheat = config.new Anticheat();
            var anti = config.anticheat;
            anti.obfuscation = anti.new Obfuscation();
            var obfuscation = anti.obfuscation;
            obfuscation.items = obfuscation.new Items();
            obfuscation.items.bindDataSanitizer();
            set(GlobalConfiguration.class, null, "instance", config);
            var field = ExperienceOrb.class.getDeclaredField("DATA_VALUE");
            field.setAccessible(true);
            var accessor = (EntityDataAccessor<Integer>)field.get(null);
            write(out, client, new ClientboundAddEntityPacket(ID, UUID_VALUE, START.x, START.y, START.z,
                0, 0, EntityTypes.EXPERIENCE_ORB, 0, VELOCITY, 0));
            write(out, client, new ClientboundSetEntityMotionPacket(ID, VELOCITY));
            write(out, client, new ClientboundEntityPositionSyncPacket(ID, PositionPath.of(START), 0, 0, false));
            write(out, client, new ClientboundSetEntityDataPacket(ID,
                List.of(SynchedEntityData.DataValue.create(accessor, 130001))));
            write(out, client, new ClientboundTakeItemEntityPacket(ID, 517, 1));
            write(out, client, new ClientboundRemoveEntitiesPacket(ID));
            var player = mock(Player.class);
            doCallRealMethod().when(player).giveExperiencePoints(anyInt());
            doCallRealMethod().when(player).giveExperienceLevels(anyInt());
            doCallRealMethod().when(player).getXpNeededForNextLevel();
            for (int i : new int[]{1,2,4,17,291,300,780,1,1234,-200,-1341,-33,-20000,100000,9,-56789}) {
                player.giveExperiencePoints(i);
                out.writeInt(player.getXpNeededForNextLevel());
                write(out, client, new ClientboundSetExperiencePacket(player.experienceProgress, player.totalExperience, player.experienceLevel));
            }
            var orb = mock(ExperienceOrb.class);
            doCallRealMethod().when(orb).getIcon();
            for (int threshold : new int[]{1,3,7,17,37,73,149,307,617,1237,2477,4957,9923,19853,39709,79423,
                    158849,317701,635413,1270849,2541701,5083423,10166857,20333759,40667527,81335063,162670129}) {
                for (int i=threshold-1;i<=threshold+1;++i) {
                    int value = ExperienceOrb.getExperienceValue(i);
                    when(orb.getValue()).thenReturn(value);
                    out.writeInt(value);
                    out.writeInt(orb.getIcon());
                }
            }
            groups(out,false);
            groups(out,true);
            for (int scenario=0;scenario<3;++scenario) trajectory(out,scenario);
        }
    }
}
