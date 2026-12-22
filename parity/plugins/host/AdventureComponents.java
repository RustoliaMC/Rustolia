import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.util.HexFormat;
import net.kyori.adventure.text.Component;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import org.bukkit.craftbukkit.CraftRegistry;

final class AdventureComponents {
    static String reply(Component component) {
        try {
            return "component " + hex(component, 4000);
        } catch (IndexOutOfBoundsException | io.netty.handler.codec.EncoderException oversized) {
            return "default";
        }
    }

    static String hex(Component component, int limit) {
        var data = new RegistryFriendlyByteBuf(Unpooled.buffer(128, limit), CraftRegistry.getMinecraftRegistry());
        try {
            ComponentSerialization.TRUSTED_STREAM_CODEC.encode(data, PaperAdventure.asVanillaNullToEmpty(component));
            var bytes = new byte[data.readableBytes()];
            data.getBytes(data.readerIndex(), bytes);
            return HexFormat.of().formatHex(bytes);
        } finally {
            data.release();
        }
    }

    static Component read(RegistryFriendlyByteBuf input) {
        return PaperAdventure.asAdventure(ComponentSerialization.TRUSTED_STREAM_CODEC.decode(input));
    }

    static Component read(byte[] bytes) {
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes), CraftRegistry.getMinecraftRegistry());
        try {
            var component = read(input);
            if (input.isReadable()) throw new IllegalArgumentException("Extra component data");
            return component;
        } finally {
            input.release();
        }
    }

    static net.minecraft.nbt.Tag tag(Component component) {
        var ops = CraftRegistry.getMinecraftRegistry().createSerializationContext(net.minecraft.nbt.NbtOps.INSTANCE);
        return ComponentSerialization.CODEC.encodeStart(ops, PaperAdventure.asVanilla(component)).getOrThrow();
    }
}
