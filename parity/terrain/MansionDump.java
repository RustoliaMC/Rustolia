import java.nio.file.Path;
import java.util.TreeSet;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.resources.Identifier;

/** All mansion pieces and their mirror-before-rotation block states. */
public final class MansionDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup) -> {
            var ids = new TreeSet<Identifier>();
            manager.listTemplates()
                .filter(id -> id.getNamespace().equals("minecraft") && id.getPath().startsWith("woodland_mansion/"))
                .forEach(ids::add);
            if (ids.isEmpty()) throw new IllegalStateException("No woodland mansion templates");
            TemplateDump.write(Path.of(args[0]), "RMAN", manager, lookup, new CompoundTag(), ids);
        });
    }
}
