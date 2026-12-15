import ca.spottedleaf.moonrise.common.util.TickThread;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import io.canvasmc.canvas.GlobalConfiguration;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.file.Path;
import java.util.Collection;
import java.util.List;
import java.util.function.Supplier;
import net.minecraft.SharedConstants;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.core.Holder;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.*;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.commands.EnchantCommand;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.enchantment.Enchantment;

import static net.minecraft.world.item.Items.*;
import static net.minecraft.world.item.enchantment.Enchantments.*;
import static org.mockito.Mockito.*;

/** Invoke the registered command's handler on one local living target.
 * Only target access, owner affinity and the message sink are mocked. */
public final class EnchantCommandTrace {
    private final Method command;
    private final Registry<Enchantment> registry;
    private final RegistryAccess.Frozen access;
    private final LivingEntity target = mock(LivingEntity.class);
    private final CommandSourceStack source = mock(CommandSourceStack.class);
    private final ListTag rows = new ListTag();
    private ItemStack held;
    private String result;

    private EnchantCommandTrace(RegistryAccess.Frozen access) throws Exception {
        this.access = access;
        registry = access.lookupOrThrow(Registries.ENCHANTMENT);
        command = EnchantCommand.class.getDeclaredMethod("enchant",
            CommandSourceStack.class, Collection.class, Holder.class, int.class);
        command.setAccessible(true);
        when(target.getDisplayName()).thenReturn(Component.literal("Player"));
        when(target.getMainHandItem()).thenAnswer(_ -> held);
        doAnswer(call -> {
            Supplier<Component> reply = call.getArgument(0);
            var text = (TranslatableContents)reply.get().getContents();
            if (!text.getKey().equals("commands.enchant.success.single")) throw new AssertionError(text);
            result = "success";
            return null;
        }).when(source).sendSuccess(org.mockito.ArgumentMatchers.<Supplier<Component>>any(), eq(true));
        doAnswer(call -> {
            // Canvas converts exceptions in the per-entity action to literal messages.
            Component message = call.getArgument(0);
            String item = held.getHoverName().getString();
            if (message.getString().equals(Component.translatable("commands.enchant.failed.itemless", "Player").getString()))
                result = "itemless";
            else if (message.getString().equals(Component.translatable("commands.enchant.failed.incompatible", item).getString()))
                result = "incompatible " + item;
            else throw new AssertionError(message);
            return null;
        }).when(source).sendFailure(any(Component.class));
    }

    private void save(CompoundTag row, String key) {
        if (!held.isEmpty()) row.put(key, ItemStack.CODEC.encodeStart(
            access.createSerializationContext(NbtOps.INSTANCE), held).getOrThrow());
    }

    private static final int UNCAP = 1, UNSUPPORTED = 2, INCOMPATIBLE = 4;

    private void test(ItemStack original, ResourceKey<Enchantment> key, int level, int flags) throws Exception {
        var settings = GlobalConfiguration.getInstance().enchantCommand;
        settings.uncapMaxLevel = (flags & UNCAP) != 0;
        settings.allowEnchantsOnUnsupportedItems = (flags & UNSUPPORTED) != 0;
        settings.allowEnchantingWithIncompatibleEnchants = (flags & INCOMPATIBLE) != 0;
        held = original.copy();
        var row = new CompoundTag();
        row.putString("id", key.identifier().toString());
        row.putInt("level", level);
        row.putInt("flags", flags);
        save(row, "before");
        result = null;
        try {
            command.invoke(null, source, List.of(target), registry.getOrThrow(key), level);
        } catch (InvocationTargetException error) {
            // Level rejection happens before dispatch to the target.
            if (!(error.getCause() instanceof CommandSyntaxException failure)
                    || !(failure.getRawMessage() instanceof Component message)
                    || !(message.getContents() instanceof TranslatableContents text)
                    || !text.getKey().equals("commands.enchant.failed.level")) throw error;
            result = "level " + text.getArgs()[1];
        }
        if (result == null) throw new AssertionError("Missing response for " + row);
        row.putString("result", result);
        save(row, "after");
        rows.add(row);
    }

    private void run() throws Exception {
        test(ItemStack.EMPTY, MENDING, 1, 0);
        test(ItemStack.EMPTY, MENDING, 2, 0);
        var sword = new ItemStack(DIAMOND_SWORD);
        sword.setDamageValue(41);
        sword.set(DataComponents.CUSTOM_NAME, Component.literal("Test blade"));
        test(sword, SHARPNESS, 0, 0);
        test(sword, SHARPNESS, 5, 0);
        test(sword, SHARPNESS, 6, 0);
        test(sword, SHARPNESS, 255, UNCAP);
        test(sword, SHARPNESS, 256, UNCAP);
        test(sword, RESPIRATION, 1, 0);
        sword.enchant(registry.getOrThrow(SHARPNESS), 3);
        test(sword, SHARPNESS, 4, 0);
        test(sword, SHARPNESS, 4, UNSUPPORTED);
        test(sword, SHARPNESS, 4, INCOMPATIBLE);
        test(sword, SHARPNESS, 2, INCOMPATIBLE);
        test(sword, SHARPNESS, 0, INCOMPATIBLE);
        test(sword, SMITE, 1, 0);
        test(sword, SMITE, 1, INCOMPATIBLE);
        test(sword, MENDING, 1, 0);
        test(new ItemStack(DIAMOND_AXE), SHARPNESS, 1, 0);
        test(new ItemStack(DIAMOND_BOOTS), BINDING_CURSE, 1, 0);
        var pick = new ItemStack(DIAMOND_PICKAXE);
        pick.enchant(registry.getOrThrow(FORTUNE), 3);
        test(pick, SILK_TOUCH, 1, 0);
        test(pick, SILK_TOUCH, 1, INCOMPATIBLE);
        test(new ItemStack(STONE, 12), MENDING, 1, 0);
        test(new ItemStack(STONE, 12), MENDING, 1, INCOMPATIBLE);
        test(new ItemStack(STONE, 12), MENDING, 1, UNSUPPORTED);
        test(new ItemStack(BOOK), MENDING, 1, 0);
        test(new ItemStack(BOOK), MENDING, 1, UNSUPPORTED);
        var book = new ItemStack(ENCHANTED_BOOK);
        book.enchant(registry.getOrThrow(SILK_TOUCH), 1);
        test(book, MENDING, 1, 0);
        test(book, MENDING, 1, UNSUPPORTED);
        test(book, FORTUNE, 3, UNSUPPORTED);
        test(book, FORTUNE, 255, UNCAP | UNSUPPORTED);
        test(book, FORTUNE, 255, UNCAP | INCOMPATIBLE);
        test(book, FORTUNE, 255, UNSUPPORTED | INCOMPATIBLE);
        test(book, FORTUNE, 255, UNCAP | UNSUPPORTED | INCOMPATIBLE);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var dir = Path.of(args[0]);
        var access = RegistryDump.load().compositeAccess();
        AnvilDump.dump(access, dir.resolve("anvil.json"));
        var trace = new EnchantCommandTrace(access);
        try (var owner = mockStatic(TickThread.class)) {
            owner.when(() -> TickThread.isTickThreadFor(trace.target)).thenReturn(true);
            trace.run();
        }
        var root = new CompoundTag();
        root.put("cases", trace.rows);
        NbtIo.write(root, dir.resolve("commands.nbt"));
        Bootstrap.realStdoutPrintln("TRACE enchant command " + trace.rows.size());
    }
}
