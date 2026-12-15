import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import net.kyori.adventure.text.Component;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import org.bukkit.craftbukkit.CraftRegistry;

import static java.lang.foreign.ValueLayout.*;

/** A zero-length final word commits the entire component payload. */
final class ComponentWriter {
    private final MethodHandle write;
    private final int limit;

    ComponentWriter(SymbolLookup symbols, String symbol, int limit) {
        this.limit = limit;
        write = Linker.nativeLinker().downcallHandle(symbols.findOrThrow(symbol),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT));
    }

    boolean sendBytes(int id, int mode, java.nio.ByteBuffer bytes) {
        int size = bytes.position();
        if (size > limit) return false;
        try {
            for (int i = 0; i < size; i += 8) {
                int count = Math.min(8, size - i);
                long word = 0;
                for (int n = 0; n < count; n++) word |= Byte.toUnsignedLong(bytes.get(i + n)) << (56 - 8 * n);
                if ((int) write.invokeExact(id, mode, i, word, count) != 1) return false;
            }
            return (int) write.invokeExact(id, mode, size, 0L, 0) == 1;
        } catch (Throwable e) {
            throw new IllegalStateException(e);
        }
    }

    boolean send(int id, int mode, byte[] prefix, Component... components) {
        var data = new RegistryFriendlyByteBuf(Unpooled.buffer(128, limit), CraftRegistry.getMinecraftRegistry());
        try {
            if (prefix != null) {
                data.writeByte(prefix.length);
                data.writeBytes(prefix);
            }
            for (var component : components)
                ComponentSerialization.TRUSTED_STREAM_CODEC.encode(data, PaperAdventure.asVanillaNullToEmpty(component));
            int end = data.writerIndex();
            for (int i = 0; i < end; i += 8) {
                int count = Math.min(8, end - i);
                long word = 0;
                for (int n = 0; n < count; n++) word |= (long) data.getUnsignedByte(i + n) << (56 - 8 * n);
                if ((int) write.invokeExact(id, mode, i, word, count) != 1) return false;
            }
            return (int) write.invokeExact(id, mode, end, 0L, 0) == 1;
        } catch (IndexOutOfBoundsException | io.netty.handler.codec.EncoderException oversized) {
            return false;
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        } finally {
            data.release();
        }
    }
}
