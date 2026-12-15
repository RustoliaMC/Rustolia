import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerEntity;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.ExperienceOrb;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.world.entity.InterpolationHandler;
import net.minecraft.world.entity.UpdateInterval;
import net.minecraft.world.entity.ai.attributes.AttributeMap;
import net.minecraft.world.phys.Vec3;
import static org.mockito.Mockito.*;

public class TrackingTrace {
    Vec3 position = new Vec3(-17.25, 66, 43.5);
    float yaw, pitch;
    boolean grounded;

    private ServerPlayer player() {
        var player = mock(ServerPlayer.class);
        var data = mock(SynchedEntityData.class);
        var attributes = mock(AttributeMap.class);
        when(attributes.getAttributesToSync()).thenReturn(new HashSet<>());
        when(player.getAttributes()).thenReturn(attributes);
        when(data.packDirty()).thenReturn(null);
        when(player.getId()).thenReturn(3817);
        when(player.getEntityData()).thenReturn(data);
        when(player.getInterpolation()).thenReturn(InterpolationHandler.NO_OP);
        when(player.getPassengers()).thenReturn(List.of());
        when(player.trackingPosition()).thenAnswer(c -> position);
        when(player.getYRot()).thenAnswer(c -> yaw);
        when(player.getXRot()).thenAnswer(c -> pitch);
        when(player.getYHeadRot()).thenAnswer(c -> yaw);
        when(player.onGround()).thenAnswer(c -> grounded);
        when(player.getDeltaMovement()).thenReturn(Vec3.ZERO);
        return player;
    }

    private void run(DataOutputStream output) throws Exception {
        var registries = RegistryLayer.createRegistryAccess().compositeAccess();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registries));
        var sync = mock(ServerEntity.Synchronizer.class);
        var packets = new ArrayList<Packet<? super ClientGamePacketListener>>();
        doAnswer(c -> { packets.add(c.getArgument(0)); return null; }).when(sync).sendToTrackingPlayers(any());
        var type = EntityTypes.PLAYER;
        var tracker = new ServerEntity(mock(ServerLevel.class), player(), UpdateInterval.periodic(type.updateInterval()),
            type.trackDeltas(), sync, Set.of());
        tracker.onPlayerAdd();

        var rng = new Random(1731);
        for (int tick = 0; tick < 1400; ++tick) {
            if (tick >= 814) {
                switch (rng.nextInt(10)) {
                    case 0 -> grounded = !grounded;
                    case 1 -> position = position.add(-8.0, 0, 32767.0 / 4096);
                    case 2 -> position = position.add(0, 0, 8.0);
                    case 3 -> position = position.add(-8.000244140625, 0, 0);
                    case 4 -> position = position.add(0.0001220703125, 0, -0.0001220703125);
                    case 5, 6 -> position = position.add(rng.nextDouble(), rng.nextDouble(), rng.nextDouble());
                    case 7 -> yaw = rng.nextFloat() * 720 - 360;
                    case 8 -> pitch = rng.nextFloat() * 180 - 90;
                }
            } else if (tick > 0 && tick < 120) {
                position = position.add(0.0005, 0, -0.0005);
            } else if (tick >= 120 && tick < 200) {
                yaw -= 11.25f;
            }
            output.writeDouble(position.x);
            output.writeDouble(position.y);
            output.writeDouble(position.z);
            output.writeFloat(yaw);
            output.writeFloat(pitch);
            output.writeBoolean(grounded);
            tracker.sendChanges();
            write(output, protocol, packets);
        }
    }

    private static void write(DataOutputStream output, ProtocolInfo<ClientGamePacketListener> protocol,
            List<Packet<? super ClientGamePacketListener>> packets) throws Exception {
        output.writeInt(packets.size());
        for (var packet : packets) {
            var bytes = Unpooled.buffer();
            try {
                protocol.codec().encode(bytes, packet);
                output.writeInt(bytes.readableBytes());
                bytes.getBytes(bytes.readerIndex(), output, bytes.readableBytes());
                var decoded = protocol.codec().decode(bytes);
                if (packet.type() != decoded.type() || bytes.isReadable()) throw new AssertionError(packet.type());
            } finally {
                bytes.release();
            }
        }
        packets.clear();
    }

    private Vec3 velocity = Vec3.ZERO;
    private boolean dirty;

    private void ground(DataOutputStream output, boolean item, boolean filter) throws Exception {
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(
            RegistryLayer.createRegistryAccess().compositeAccess()));
        io.canvasmc.canvas.GlobalConfiguration.getInstance().networking.filterVelocityPacket = filter;
        var sync = mock(ServerEntity.Synchronizer.class);
        var packets = new ArrayList<Packet<? super ClientGamePacketListener>>();
        doAnswer(c -> { packets.add(c.getArgument(0)); return null; }).when(sync).sendToTrackingPlayers(any());
        var type = item ? EntityTypes.ITEM : EntityTypes.EXPERIENCE_ORB;
        Entity entity = item ? mock(ItemEntity.class) : mock(ExperienceOrb.class);
        var data = mock(SynchedEntityData.class);
        when(entity.getEntityData()).thenReturn(data);
        when(data.isDirty()).thenAnswer(c -> dirty);
        when(data.packDirty()).thenReturn(null);
        when(entity.getId()).thenReturn(16492);
        when(entity.getInterpolation()).thenReturn(InterpolationHandler.NO_OP);
        when(entity.getPassengers()).thenReturn(List.of());
        when(entity.trackingPosition()).thenAnswer(c -> position);
        when(entity.getDeltaMovement()).thenAnswer(c -> velocity);
        when(entity.onGround()).thenAnswer(c -> grounded);
        var tracker = new ServerEntity(mock(ServerLevel.class), entity, UpdateInterval.periodic(type.updateInterval()),
            type.trackDeltas(), sync, Set.of());
        tracker.onPlayerAdd();
        var rng = new Random(431);
        for (int tick = 0; tick < 640; ++tick) {
            entity.needsSync = tick % 11 == 5;
            entity.syncPosition = tick % 83 == 31;
            entity.verticalCollision = tick % 4 == 1;
            entity.horizontalCollision = tick % 7 == 2;
            dirty = tick % 29 == 1;
            if (tick > 0) {
                if (tick % 71 == 6) grounded = !grounded;
                if (tick % 41 < 10) {
                    velocity = Vec3.ZERO;
                } else if (tick % 41 <= 13) {
                    velocity = new Vec3(0.00001, 0, 0);
                } else {
                    velocity = new Vec3(rng.nextDouble() * .4, rng.nextDouble() * .1, -rng.nextDouble());
                }
                if (tick % 17 >= 6 && tick % 41 >= 16) {
                    position = position.add(velocity);
                }
            }
            for (var vec : List.of(position, velocity)) {
                output.writeDouble(vec.x);
                output.writeDouble(vec.y);
                output.writeDouble(vec.z);
            }
            output.writeBoolean(grounded);
            output.writeBoolean(entity.needsSync);
            output.writeBoolean(entity.syncPosition);
            output.writeBoolean(entity.verticalCollision);
            output.writeBoolean(entity.horizontalCollision);
            output.writeBoolean(dirty);
            tracker.sendChanges();
            write(output, protocol, packets);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var output = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            if (args.length == 1) {
                new TrackingTrace().run(output);
            } else {
                for (boolean item : List.of(true, false)) {
                    for (boolean filter : List.of(false, true)) {
                        new TrackingTrace().ground(output, item, filter);
                    }
                }
            }
        }
    }
}
