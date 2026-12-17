import java.lang.classfile.ClassFile;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import org.mockito.internal.PremainAttachAccess;

/** Restore two older Craft signatures before plugins link against Canvas 26.3. */
final class CraftAliases implements ClassFileTransformer {
    private static final String BLOCK = "org.bukkit.craftbukkit.block.CraftBlock";
    private static final String STACK = "org.bukkit.craftbukkit.inventory.CraftItemStack";

    static void install() throws ReflectiveOperationException {
        var instrumentation = PremainAttachAccess.getInstrumentation();
        var aliases = new CraftAliases();
        instrumentation.addTransformer(aliases);
        try {
            var loader = CraftAliases.class.getClassLoader();
            Class.forName(BLOCK, false, loader).getMethod("getNMS");
            Class.forName(STACK, false, loader)
                .getMethod("asCraftCopy", org.bukkit.inventory.ItemStack.class);
        } finally {
            instrumentation.removeTransformer(aliases);
        }
    }

    @Override
    public byte[] transform(ClassLoader loader, String name, Class<?> type, ProtectionDomain domain, byte[] bytes) {
        if (loader != getClass().getClassLoader()) return null;
        boolean block = BLOCK.replace('.', '/').equals(name);
        if (!block && !STACK.replace('.', '/').equals(name)) return null;
        var format = ClassFile.of();
        var model = format.parse(bytes);
        var alias = block ? "getNMS" : "asCraftCopy";
        if (model.methods().stream().anyMatch(method -> method.methodName().equalsString(alias))) return null;
        return format.build(model.thisClass().asSymbol(), builder -> {
            model.forEach(builder::with);
            if (block) {
                // Virtual dispatch keeps the Rust view's ownership-checked read.
                var getter = MethodTypeDesc.of(ClassDesc.of("net.minecraft.world.level.block.state.BlockState"));
                builder.withMethodBody(alias, getter, ClassFile.ACC_PUBLIC, code ->
                    code.aload(0).invokevirtual(ClassDesc.of(BLOCK), "getBlockState", getter).areturn());
            } else {
                var copy = MethodTypeDesc.of(ClassDesc.of(STACK), ClassDesc.of("org.bukkit.inventory.ItemStack"));
                builder.withMethodBody(alias, copy, ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC, code ->
                    code.aload(0).invokestatic(ClassDesc.of(STACK), "getCraftStack", copy)
                        .invokevirtual(ClassDesc.of(STACK), "clone", MethodTypeDesc.of(ClassDesc.of(STACK))).areturn());
            }
        });
    }
}
