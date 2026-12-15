import ca.spottedleaf.moonrise.common.util.TickThread;
import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.tags.BlockTags;
import net.minecraft.util.BlockUtil;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemCooldowns;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.consume_effects.TeleportRandomlyConsumeEffect;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LevelEvent;
import net.minecraft.world.level.blockscan.BlockMatcher;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import org.mockito.Answers;
import static org.mockito.Mockito.*;

public final class ChorusTrace {
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final DataOutputStream out;
    final ItemStack fruit = new ItemStack(Items.CHORUS_FRUIT);
    final LegacyRandomSource random = new LegacyRandomSource(0);
    final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    Vec3 position;
    int scenario;
    final Player player = mock(Player.class, call -> switch (call.getMethod().getName()) {
        case "getX" -> position.x;
        case "getY" -> position.y;
        case "getZ" -> position.z;
        case "position" -> position;
        case "blockPosition" -> BlockPos.containing(position);
        case "level" -> level;
        case "getRandom" -> random;
        case "randomTeleport" -> call.callRealMethod();
        case "makeBoundingBox" -> {
            Vec3 pos = call.getArgument(0);
            double half = 0.6F / 2.;
            yield new AABB(pos.x-half, pos.y, pos.z-half, pos.x+half, pos.y+1.8F, pos.z+half);
        }
        case "canRandomlyTeleportTo", "isIsSameRegion" -> scenario != 3;
        case "teleportAsync$internal" -> {
            position = call.getArgument(1);
            yield Entity.AsyncTeleportResult.SUCCESS;
        }
        default -> Answers.RETURNS_DEFAULTS.answer(call);
    });

    ChorusTrace(RegistryAccess.Frozen access, DataOutputStream out) {
        this.out = out;
        buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
    }
    void packet(Packet<? super ClientGamePacketListener> packet) throws Exception {
        client.codec().encode(buf, packet);
        out.writeInt(buf.readableBytes());
        buf.readBytes(out, buf.readableBytes());
        buf.clear();
    }
    void cooldown() throws Exception {
        var timers = new ItemCooldowns();
        var ticks = fruit.get(DataComponents.USE_COOLDOWN).ticks();
        timers.addCooldown(fruit, ticks);
        var group = timers.getCooldownGroup(fruit);
        packet(new ClientboundCooldownPacket(group, ticks));
        for (int i=0;i<=ticks;i++) {
            out.writeInt(timers.getRemainingCooldown(group));
            timers.tick();
        }
        packet(new ClientboundCooldownPacket(group,0));
    }

    void teleport() throws Exception {
        var operation = (TeleportRandomlyConsumeEffect)fruit.get(DataComponents.CONSUMABLE).onConsumeEffects().getFirst();
        var border = mock(WorldBorder.class, withSettings().stubOnly());
        when(border.clampVec3ToBound(anyDouble(),anyDouble(),anyDouble())).thenAnswer(call ->
            new Vec3(call.getArgument(0), call.getArgument(1), call.getArgument(2)));
        var chunk = mock(LevelChunk.class, withSettings().stubOnly());
        when(chunk.getBlockState(any(BlockPos.class))).thenAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            return (pos.getY()<64 ? Blocks.GRASS_BLOCK : Blocks.AIR).defaultBlockState();
        });
        var scan = mock(BlockMatcher.class, RETURNS_SELF);
        when(level.getWorldBorder()).thenReturn(border);
        when(level.getMinY()).thenReturn(-64);
        when(level.getLogicalHeight()).thenReturn(384);
        when(level.getChunkIfLoaded(any(BlockPos.class))).thenReturn(chunk);
        when(level.findBlocksIn(any(AABB.class))).thenReturn(scan);
        when(level.noCollision(any(AABB.class))).thenAnswer(call -> {
            AABB box = call.getArgument(0);
            return box.minY>=64 && (scenario!=1 || box.maxX<=-10);
        });
        when(level.containsAnyLiquid(any(AABB.class))).thenAnswer(call -> {
            AABB box = call.getArgument(0);
            return scenario==2 && box.maxZ>=10 || scenario==4;
        });
        try (var thread = mockStatic(TickThread.class, call ->
                call.getMethod().getName().equals("isTickThreadFor") ? true : Answers.RETURNS_DEFAULTS.answer(call))) {
            for (scenario=0;scenario<6;scenario++) {
                for (int i=0;i<32;i++) {
                    random.setSeed(777 + 3871*i);
                    position = new Vec3(-10.25,scenario==5?320:64.5,10.75);
                    var origin = BlockPos.containing(position);
                    boolean ok = operation.apply(level,fruit,player);
                    out.writeBoolean(ok);
                    out.writeInt(random.nextInt());
                    if (ok) {
                        out.writeDouble(position.x);
                        out.writeDouble(position.y);
                        out.writeDouble(position.z);
                        packet(new ClientboundLevelEventPacket(LevelEvent.PARTICLES_CONSUME_EFFECT_TELEPORT, origin,
                            BlockUtil.clampedPackDifferenceInPosition(origin,BlockPos.containing(position),127,127,127), false));
                        packet(new ClientboundSoundPacket(BuiltInRegistries.SOUND_EVENT.wrapAsHolder(SoundEvents.CHORUS_FRUIT_TELEPORT),
                            SoundSource.PLAYERS, position.x, position.y, position.z, 1, 1, -12345678L));
                    }
                }
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access=RegistryDump.load().compositeAccess();
        if (!Blocks.GRASS_BLOCK.defaultBlockState().is(BlockTags.ENTITIES_CAN_TELEPORT_TO)) throw new AssertionError();
        try (var out=new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            var trace=new ChorusTrace(access,out);
            try { trace.cooldown(); trace.teleport(); }
            finally { trace.buf.release(); }
        }
    }
}
