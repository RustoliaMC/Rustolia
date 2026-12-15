import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.HashedStack;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ServerboundContainerClickPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.util.HashOps;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.CraftingInput;
import net.minecraft.world.item.crafting.RepairItemRecipe;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.item.enchantment.ItemEnchantments;
import static org.mockito.Mockito.*;

public class EnchantmentTrace {
    private static void send(DataOutputStream out, RegistryFriendlyByteBuf buf) throws Exception {
        out.writeInt(buf.readableBytes());
        buf.readBytes(out, buf.readableBytes());
        buf.clear();
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var dir = Path.of(args[0]);
        var access = RegistryDump.load().compositeAccess();
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        try (var server = mockStatic(MinecraftServer.class);
             var out = new DataOutputStream(Files.newOutputStream(dir.resolve("trace")))) {
            server.when(MinecraftServer::getServer).thenReturn(instance);
            new EffectTrace().run(dir, access, instance);
            var hashes = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
            var ops = access.createSerializationContext(NbtOps.INSTANCE);
            var enchantments = access.lookupOrThrow(Registries.ENCHANTMENT);
            var first = new ItemStack(Items.DIAMOND_PICKAXE);
            first.setDamageValue(1510);
            first.enchant(enchantments.getOrThrow(Enchantments.UNBREAKING), 3);
            first.enchant(enchantments.getOrThrow(Enchantments.VANISHING_CURSE), 1);
            first.enchant(enchantments.getOrThrow(Enchantments.EFFICIENCY), 5);
            first.set(DataComponents.REPAIR_COST, 130);
            var second = new ItemStack(Items.DIAMOND_PICKAXE);
            second.setDamageValue(1461);
            second.enchant(enchantments.getOrThrow(Enchantments.VANISHING_CURSE), 3);
            second.enchant(enchantments.getOrThrow(Enchantments.BINDING_CURSE), 1);
            var repaired = RepairItemRecipe.INSTANCE.assemble(CraftingInput.of(2, 1, List.of(first, second)));
            var book = new ItemStack(Items.ENCHANTED_BOOK);
            var stored = new ItemEnchantments.Mutable(ItemEnchantments.EMPTY);
            for (int i = enchantments.size()-1; i >= 0; --i) {
                stored.set(enchantments.get(i).orElseThrow(), 255 - i);
            }
            book.set(DataComponents.STORED_ENCHANTMENTS, stored.toImmutable());
            var helmet = new ItemStack(Items.DIAMOND_HELMET);
            helmet.enchant(enchantments.getOrThrow(Enchantments.RESPIRATION), 3);
            helmet.enchant(enchantments.getOrThrow(Enchantments.PROTECTION), 4);
            var rust = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(Files.readAllBytes(dir.resolve("wire"))), access);
            var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
            try {
                var inventory = new ListTag();
                for (var stack : List.of(first, second, repaired, book, helmet)) {
                    var decoded = ItemStack.OPTIONAL_STREAM_CODEC.decode(rust);
                    if (!ItemStack.matches(stack, decoded)) throw new AssertionError("server stack for " + stack);
                    var fields = (CompoundTag)ItemStack.CODEC.encodeStart(ops, stack).getOrThrow();
                    fields.putByte("Slot", (byte)inventory.size());
                    inventory.add(fields);
                    ItemStack.OPTIONAL_STREAM_CODEC.encode(buf, stack);
                    send(out, buf);
                    DataComponentPatch.DELIMITED_STREAM_CODEC.encode(buf, stack.getComponentsPatch());
                    send(out, buf);
                    var changes = new Int2ObjectOpenHashMap<HashedStack>();
                    changes.put(36, HashedStack.EMPTY);
                    var carried = HashedStack.create(stack, component -> component.encodeValue(hashes).getOrThrow().asInt());
                    ServerboundContainerClickPacket.STREAM_CODEC.encode(buf,
                        new ServerboundContainerClickPacket(0, 0, (short)36, (byte)0, ContainerInput.PICKUP, changes, carried));
                    send(out, buf);
                }
                if (rust.isReadable()) throw new AssertionError("extra Rust bytes");
                var root = new CompoundTag();
                root.put("Inventory", inventory);
                NbtIo.write(root, dir.resolve("java.nbt"));
            } finally {
                rust.release();
                buf.release();
            }
        }
    }
}
