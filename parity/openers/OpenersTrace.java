import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Collections;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.ChestType;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.mockito.Answers;
import static org.mockito.Mockito.mock;

// Drive the actual block entity callbacks. The mock replaces only the world's
// sound RNG, spatial search and packet sinks. No MinecraftServer is created.
public class OpenersTrace {
    static final BlockPos POS = new BlockPos(-17, 65, 33);
    final DataOutputStream out;
    final ProtocolInfo<ClientGamePacketListener> client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
        RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
    final LegacyRandomSource pitches = new LegacyRandomSource(654);
    final LegacyRandomSource seeds = new LegacyRandomSource(987);
    final Player viewer = mock(Player.class);
    int viewers;
    int written;
    int delay;
    final Level level = mock(Level.class, call -> {
        switch (call.getMethod().getName()) {
            case "getRandom": return pitches;
            case "getEntities": return Collections.nCopies(viewers, viewer);
            case "scheduleTick":
                delay = call.getArgument(2);
                return null;
            case "playSound": {
                SoundEvent sound = call.getArgument(4);
                SoundSource source = call.getArgument(5);
                float volume = call.getArgument(6);
                if (source != SoundSource.BLOCKS || sound.getRange(volume) != 16.0F) throw new AssertionError(sound);
                record(new ClientboundSoundPacket(BuiltInRegistries.SOUND_EVENT.wrapAsHolder(sound), source,
                    call.getArgument(1), call.getArgument(2), call.getArgument(3), volume, call.getArgument(7), seeds.nextLong()));
                return null;
            }
            case "blockEvent":
                record(new ClientboundBlockEventPacket(call.getArgument(0), call.getArgument(1),
                    call.getArgument(2), call.getArgument(3)));
                return null;
            case "setBlockAndUpdate":
                BlockState state = call.getArgument(1);
                record(new ClientboundBlockUpdatePacket(call.getArgument(0), state));
                return true;
            default: return Answers.RETURNS_DEFAULTS.answer(call);
        }
    });

    OpenersTrace(DataOutputStream output) { out = output; }

    void record(Packet<? super ClientGamePacketListener> packet) throws Exception {
        var buf = Unpooled.buffer();
        try {
            client.codec().encode(buf, packet);
            out.writeInt(buf.readableBytes());
            buf.readBytes(out, buf.readableBytes());
            ++written;
        } finally {
            buf.release();
        }
    }

    void check(ContainerOpenersCounter counter, int count, int expectedDelay) {
        if (counter.getOpenerCount() != count || delay != expectedDelay)
            throw new AssertionError("count=" + counter.getOpenerCount() + ", delay=" + delay);
        delay = 0;
    }

    void scenario(BlockState state) throws Exception {
        var tile = ((EntityBlock)state.getBlock()).newBlockEntity(POS, state);
        tile.setLevel(level);
        var counter = switch (tile) {
            case ChestBlockEntity c -> c.openersCounter;
            case EnderChestBlockEntity e -> e.openersCounter;
            case BarrelBlockEntity b -> b.openersCounter;
            default -> throw new AssertionError(tile);
        };
        if (!counter.delayCallbacks()) throw new AssertionError("expected delayed close");
        viewers = 1;
        counter.incrementOpeners(viewer, level, POS, state, 4.5);
        check(counter, 1, 5);
        viewers = 2;
        counter.incrementOpeners(viewer, level, POS, state, 4.5);
        check(counter, 2, 0);
        counter.recheckOpeners(level, POS, state);
        check(counter, 2, 5);
        for (int remaining = 1; remaining >= 0; --remaining) {
            viewers = remaining;
            counter.decrementOpeners(viewer, level, POS, state);
            check(counter, remaining + 1, 1);
            counter.recheckOpeners(level, POS, state);
            check(counter, remaining, remaining == 0 ? 0 : 5);
        }
        out.writeInt(0);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            var trace = new OpenersTrace(out);
            for (var side : Direction.values()) {
                trace.scenario(Blocks.BARREL.defaultBlockState().setValue(BarrelBlock.FACING, side));
                if (side.getAxis().isHorizontal()) {
                    for (var type : new ChestType[]{ChestType.SINGLE, ChestType.RIGHT, ChestType.LEFT}) {
                        trace.scenario(Blocks.CHEST.defaultBlockState().setValue(ChestBlock.FACING, side)
                            .setValue(ChestBlock.TYPE, type));
                    }
                    trace.scenario(Blocks.ENDER_CHEST.defaultBlockState().setValue(EnderChestBlock.FACING, side));
                }
            }
            Bootstrap.realStdoutPrintln("TRACE opener packets " + trace.written);
        }
    }
}
