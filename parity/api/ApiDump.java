import java.io.IOException;
import java.lang.classfile.*;
import java.lang.classfile.constantpool.ClassEntry;
import java.lang.reflect.AccessFlag;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.*;
import java.util.jar.JarFile;
import java.util.stream.Collectors;

/** JDK 25 class-file reader. Never initialize an API class to inspect it. */
public final class ApiDump {
    private static String flags(Set<AccessFlag> flags) {
        return flags.stream().map(Enum::name).sorted().collect(Collectors.joining(","));
    }

    private static String names(List<ClassEntry> entries) {
        return entries.stream().map(ClassEntry::asInternalName).collect(Collectors.joining(","));
    }

    private static String signature(AttributedElement element) {
        return element.findAttribute(Attributes.signature())
            .map(s -> "\tsignature=" + s.signature().stringValue()).orElse("");
    }

    private static String escape(String value) {
        return value.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n").replace("\r", "\\r");
    }

    private static String describe(ClassModel model) {
        var name = model.thisClass().asInternalName();
        var header = new StringBuilder(name).append("\tclass\t").append(flags(model.flags().flags()))
            .append("\textends=").append(model.superclass().map(ClassEntry::asInternalName).orElse(""))
            .append("\tinterfaces=").append(names(model.interfaces())).append(signature(model));
        model.findAttribute(Attributes.innerClasses()).ifPresent(classes -> {
            for (var nested : classes.classes()) {
                if (nested.innerClass().asInternalName().equals(name)) {
                    header.append("\tnested=").append(flags(nested.flags()))
                        .append("\touter=").append(nested.outerClass().map(ClassEntry::asInternalName).orElse(""));
                }
            }
        });
        model.findAttribute(Attributes.permittedSubclasses()).ifPresent(permitted ->
            header.append("\tpermits=").append(names(permitted.permittedSubclasses())));
        model.findAttribute(Attributes.record()).ifPresent(record -> {
            header.append("\trecord");
            for (var component : record.components()) {
                header.append("\tcomponent=").append(component.name().stringValue())
                    .append(":").append(component.descriptor().stringValue()).append(signature(component));
            }
        });
        return header.toString();
    }

    private static String describe(String owner, FieldModel field) {
        return owner + "\tfield\t" + field.fieldName().stringValue() + "\t" + field.fieldType().stringValue()
            + "\t" + flags(field.flags().flags()) + signature(field)
            + field.findAttribute(Attributes.constantValue())
                .map(c -> "\tconstant=" + escape(c.constant().constantValue().toString())).orElse("");
    }

    private static String describe(String owner, MethodModel method) {
        return owner + "\tmethod\t" + method.methodName().stringValue() + "\t" + method.methodType().stringValue()
            + "\t" + flags(method.flags().flags()) + signature(method)
            + method.findAttribute(Attributes.exceptions()).map(e -> "\tthrows=" + names(e.exceptions())).orElse("");
    }

    private static String digest(byte[] bytes) throws NoSuchAlgorithmException {
        return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
    }

    private record Surface(byte[] lines, int fields, int methods, int constructors) {
        static Surface inspect(ClassModel model) {
            var owner = model.thisClass().asInternalName();
            List<String> lines = new ArrayList<>();
            lines.add(describe(model));
            int fields = 0, methods = 0, constructors = 0;
            for (var field : model.fields()) {
                if (field.flags().has(AccessFlag.PUBLIC)) {
                    lines.add(describe(owner, field));
                    ++fields;
                }
            }
            for (var method : model.methods()) {
                if (method.flags().has(AccessFlag.PUBLIC)) {
                    lines.add(describe(owner, method));
                    if (method.methodName().equalsString("<init>")) ++constructors;
                    else ++methods;
                }
            }
            Collections.sort(lines);
            var bytes = (String.join("\n", lines) + "\n").getBytes(StandardCharsets.UTF_8);
            return new Surface(bytes, fields, methods, constructors);
        }
    }

    public static void main(String[] args) throws IOException, NoSuchAlgorithmException {
        if (args.length != 2) throw new IllegalArgumentException("Expected API JAR and output directory");
        var directory = Path.of(args[1]);
        Files.createDirectories(directory);
        var classes = new TreeMap<String, Surface>();
        var parser = ClassFile.of();
        try (var jar = new JarFile(args[0])) {
            // The pinned API has no version overlays. Refuse ambiguous inputs.
            if (jar.isMultiRelease()) throw new IOException("Multi-release JAR requires an explicit JVM target");
            var entries = jar.entries();
            while (entries.hasMoreElements()) {
                var entry = entries.nextElement();
                if (!entry.getName().endsWith(".class")) continue;
                ClassModel model;
                try (var input = jar.getInputStream(entry)) {
                    model = parser.parse(input.readAllBytes());
                }
                var name = model.thisClass().asInternalName();
                if (!entry.getName().equals(name + ".class")) throw new IOException("Bad class path " + entry);
                if (!model.flags().has(AccessFlag.PUBLIC)) continue;
                if (classes.put(name, Surface.inspect(model)) != null) throw new IOException("Duplicate type " + name);
            }
        }
        if (classes.isEmpty()) throw new IOException("No public API classes");
        int fields = 0, methods = 0, constructors = 0;
        var total = MessageDigest.getInstance("SHA-256");
        var manifest = new StringBuilder();
        try (var output = Files.newOutputStream(directory.resolve("signatures.tsv"))) {
            for (var entry : classes.entrySet()) {
                var type = entry.getValue();
                fields += type.fields();
                methods += type.methods();
                constructors += type.constructors();
                total.update(type.lines());
                output.write(type.lines());
                manifest.append(entry.getKey()).append('\t').append(type.fields()).append('\t')
                    .append(type.methods()).append('\t').append(type.constructors()).append('\t')
                    .append(digest(type.lines())).append('\n');
            }
        }
        var summary = "classes=" + classes.size() + "\tfields=" + fields + "\tmethods=" + methods
            + "\tconstructors=" + constructors + "\tsha256=" + HexFormat.of().formatHex(total.digest());
        Files.writeString(directory.resolve("snapshot.tsv"), summary + "\n" + manifest, StandardCharsets.UTF_8);
        System.out.println("Public API " + summary);
    }
}
