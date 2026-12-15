import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.HexFormat;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import net.kyori.adventure.resource.ResourcePackCallback;
import net.kyori.adventure.resource.ResourcePackRequest;
import net.kyori.adventure.resource.ResourcePackStatus;
import net.kyori.adventure.text.Component;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.protocol.common.ServerboundResourcePackPacket;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerResourcePackStatusEvent;
import org.bukkit.event.player.PlayerResourcePackStatusEvent.Status;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

@SuppressWarnings({"deprecation", "removal"})
final class PlayerResourcePacks {
    private final LiveHost host;
    private final MethodHandle operation;
    private final ConcurrentHashMap<Integer, ConcurrentHashMap<UUID, ResourcePackCallback>> sessions = new ConcurrentHashMap<>();
    private record Prior(Player player, Status status) {}
    private final ThreadLocal<Prior> prior = new ThreadLocal<>();

    PlayerResourcePacks(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        operation = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_resource_pack"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT));
    }

    private boolean write(int id, int mode, Consumer<RegistryFriendlyByteBuf> build) {
        var output = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 4 * 1024 * 1024), CraftRegistry.getMinecraftRegistry());
        try {
            build.accept(output);
            int size = output.writerIndex();
            for (int i = 0; i < size; i += 8) {
                int count = Math.min(size - i, 8);
                long word = 0;
                for (int k = 0; k < count; k++)
                    word |= (long) output.getUnsignedByte(i + k) << (56 - k * 8);
                if ((int) operation.invokeExact(id, mode, i, word, count) != 1) return false;
            }
            return (int) operation.invokeExact(id, mode, size, 0L, 0) == 1;
        } catch (RuntimeException e) {
            throw e;
        } catch (Throwable e) {
            throw new IllegalStateException(e);
        } finally {
            output.release();
        }
    }

    private static void text(RegistryFriendlyByteBuf output, String value) {
        var bytes = value.getBytes(StandardCharsets.UTF_8);
        output.writeInt(bytes.length);
        output.writeBytes(bytes);
    }

    private static void pack(RegistryFriendlyByteBuf output, UUID uuid, String url,
                             String hash, boolean required, Component prompt) {
        if (hash.length() > 40) throw new IllegalArgumentException("Resource pack hash exceeds 40 characters");
        output.writeUUID(uuid);
        output.writeBoolean(required);
        text(output, url);
        text(output, hash);
        int size = output.writerIndex();
        output.writeInt(0);
        if (prompt != null) ComponentSerialization.TRUSTED_STREAM_CODEC.encode(output, PaperAdventure.asVanilla(prompt));
        output.setInt(size, output.writerIndex() - size - 4);
    }

    private Void pop(int id, UUID uuid) {
        write(id, 1, output -> { if (uuid != null) output.writeUUID(uuid); });
        return null;
    }

    private Void legacy(int id, UUID uuid, String url, byte[] bytes, Object message, boolean force, boolean reset) {
        if (uuid == null) throw new IllegalArgumentException("Resource pack ID cannot be null");
        if (url == null) throw new IllegalArgumentException("Resource pack URL cannot be null");
        if (bytes != null && bytes.length != 20)
            throw new IllegalArgumentException("Resource pack hash should be 20 bytes long but was " + bytes.length);
        var hash = bytes == null ? "" : HexFormat.of().formatHex(bytes);
        var prompt = message instanceof String text
            ? CraftChatMessage.fromStringOrOptional(text, true).map(PaperAdventure::asAdventure).orElse(null)
            : (Component) message;
        if (reset) pop(id, null);
        write(id, 0, output -> pack(output, uuid, url, hash, force, prompt));
        return null;
    }

    private void request(int id, ResourcePackRequest request) {
        var pending = sessions.get(id);
        if (pending == null) return;
        if (request.replace()) pop(id, null);
        var callback = request.callback();
        // A response on another worker must not race callback installation.
        synchronized (pending) {
            boolean sent = write(id, 2, output -> {
                var packs = request.packs().iterator();
                while (packs.hasNext()) {
                    var info = packs.next();
                    pack(output, info.id(), info.uri().toASCIIString(), info.hash(), request.required(),
                        packs.hasNext() ? null : request.prompt());
                }
            });
            if (sent && callback != ResourcePackCallback.noOp())
                for (var pack : request.packs()) pending.put(pack.id(), callback);
        }
    }

    void status(Player player, byte[] data) {
        var input = ByteBuffer.wrap(data);
        var uuid = new UUID(input.getLong(), input.getLong());
        int index = Byte.toUnsignedInt(input.get()), previous = Byte.toUnsignedInt(input.get());
        var action = ServerboundResourcePackPacket.Action.values()[index];
        var pending = sessions.get(player.getEntityId());
        if (pending != null) {
            ResourcePackCallback callback;
            synchronized (pending) {
                callback = action.isTerminal() ? pending.remove(uuid) : pending.get(uuid);
            }
            if (callback != null) {
                prior.set(new Prior(player, previous == 255 ? null : Status.values()[previous]));
                try {
                    callback.packEventReceived(uuid, ResourcePackStatus.valueOf(action.name()), player);
                } finally {
                    prior.remove();
                }
            }
        }
        host.manager.callEvent(new PlayerResourcePackStatusEvent(player, uuid, Status.values()[index]));
    }

    void detach(int id) {
        sessions.remove(id);
    }

    void attach(Player player, int id) {
        sessions.put(id, new ConcurrentHashMap<>());
        when(player.getResourcePackStatus()).thenAnswer(c -> {
            var old = prior.get();
            if (old != null && old.player() == player) return old.status();
            int status = (int) operation.invokeExact(id, -1, 0, 0L, 0);
            return status < 0 ? null : Status.values()[status];
        });
        doCallRealMethod().when(player).hasResourcePack();
        doCallRealMethod().when(player).setTexturePack(nullable(String.class));
        doCallRealMethod().when(player).setResourcePack(nullable(String.class));
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(byte[].class));
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(byte[].class), nullable(String.class));
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(byte[].class), nullable(Component.class));
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(byte[].class), anyBoolean());
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(byte[].class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(byte[].class), nullable(Component.class), anyBoolean());
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(String.class));
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).setResourcePack(nullable(String.class), nullable(String.class), anyBoolean(), nullable(Component.class));
        doCallRealMethod().when(player).setResourcePack(nullable(UUID.class), nullable(String.class), nullable(String.class),
            nullable(Component.class), anyBoolean());
        org.mockito.stubbing.Answer<Void> replace = c -> legacy(id, c.getArgument(0), c.getArgument(1),
            c.getArgument(2), c.getArgument(3), c.getArgument(4), true);
        doAnswer(replace).when(player).setResourcePack(nullable(UUID.class), nullable(String.class),
            nullable(byte[].class), nullable(String.class), anyBoolean());
        doAnswer(replace).when(player).setResourcePack(nullable(UUID.class), nullable(String.class),
            nullable(byte[].class), nullable(Component.class), anyBoolean());
        doAnswer(c -> legacy(id, c.getArgument(0), c.getArgument(1), c.getArgument(2),
            c.getArgument(3), c.getArgument(4), false)).when(player).addResourcePack(nullable(UUID.class),
            nullable(String.class), nullable(byte[].class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(player).sendResourcePacks(any(ResourcePackRequest.Builder.class));
        doAnswer(c -> { request(id, c.getArgument(0)); return null; })
            .when(player).sendResourcePacks(any(ResourcePackRequest.class));
        doAnswer(c -> {
            UUID key = c.getArgument(0);
            if (key == null) throw new IllegalArgumentException("Resource pack id cannot be null");
            return pop(id, key);
        }).when(player).removeResourcePack(nullable(UUID.class));
        doAnswer(c -> {
            var arguments = c.getRawArguments();
            write(id, 3, output -> {
                output.writeUUID((UUID) arguments[0]);
                for (UUID other : (UUID[]) arguments[1]) output.writeUUID(other);
            });
            return null;
        }).when(player).removeResourcePacks(any(UUID.class), any(UUID[].class));
        doAnswer(c -> pop(id, null)).when(player).removeResourcePacks();
        doAnswer(c -> pop(id, null)).when(player).clearResourcePacks();
    }
}
