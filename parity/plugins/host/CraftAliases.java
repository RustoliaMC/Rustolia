import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.TypeCheckInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import org.mockito.internal.PremainAttachAccess;

/** Adapt Craft signatures and scoreboard entity resolution before plugins link against Canvas. */
final class CraftAliases implements ClassFileTransformer {
    private static final String BLOCK = "org.bukkit.craftbukkit.block.CraftBlock";
    private static final String STACK = "org.bukkit.craftbukkit.inventory.CraftItemStack";

    private static final String SCOREBOARD = "org.bukkit.craftbukkit.scoreboard.";
    private static final java.util.List<String> BOARDS = java.util.List.of(
        SCOREBOARD + "CraftScoreboard", SCOREBOARD + "CraftObjective", SCOREBOARD + "CraftTeam");

    static void install() throws ReflectiveOperationException {
        var instrumentation = PremainAttachAccess.getInstrumentation();
        var aliases = new CraftAliases();
        instrumentation.addTransformer(aliases);
        try {
            var loader = CraftAliases.class.getClassLoader();
            for (var name : BOARDS) Class.forName(name, false, loader);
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
        if (name != null && BOARDS.contains(name.replace('/', '.'))) return scoreboard(bytes);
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

    // CraftTeam (including its bulk-operation lambdas), CraftObjective and
    // CraftScoreboard cast to CraftEntity just to obtain an NMS ScoreHolder.
    // Use the same name-based holder as their String overloads for host views.
    private static byte[] scoreboard(byte[] bytes) {
        var format = ClassFile.of();
        var craft = ClassDesc.of("org.bukkit.craftbukkit.entity.CraftEntity");
        var entity = ClassDesc.of("org.bukkit.entity.Entity");
        var holder = ClassDesc.of("net.minecraft.world.scores.ScoreHolder");
        var string = ClassDesc.of("java.lang.String");
        return format.transformClass(format.parse(bytes), ClassTransform.transformingMethodBodies((code, element) -> {
            if (element instanceof TypeCheckInstruction cast && cast.type().asSymbol().equals(craft)) {
                code.checkcast(entity);
            } else if (element instanceof InvokeInstruction call && call.owner().asSymbol().equals(craft)
                    && call.name().equalsString("getHandle")) {
                code.invokeinterface(entity, "getScoreboardEntryName", MethodTypeDesc.of(string))
                    .invokestatic(ClassDesc.of(SCOREBOARD + "CraftScoreboard"), "getScoreHolder",
                        MethodTypeDesc.of(holder, string));
            } else if (element instanceof InvokeInstruction call && call.name().equalsString("getScoreboardName")
                    && call.owner().asSymbol().equals(ClassDesc.of("net.minecraft.world.entity.Entity"))) {
                code.invokeinterface(holder, "getScoreboardName", MethodTypeDesc.of(string));
            } else code.with(element);
        }));
    }
}
