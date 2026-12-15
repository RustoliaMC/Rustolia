import ca.spottedleaf.ioutil.stream.wrapped.BufferedBufferOutputStream;
import ca.spottedleaf.moonrise.patches.nbt_rw.FastNBTParser;
import ca.spottedleaf.moonrise.patches.nbt_rw.FastNBTSerialiser;
import java.io.*;
import java.util.HexFormat;
import java.util.LinkedHashMap;
import net.minecraft.nbt.*;

/** Trace the compiled server serializers, parsers and NbtAccounter. */
public class NbtTrace {
    private static void trace(String name, long usage, byte[] data) {
        System.out.println("TRACE " + name + " " + usage + " " + HexFormat.of().formatHex(data));
    }

    private static void network(String name, Tag tag) throws IOException {
        var buffer = new ByteArrayOutputStream();
        NbtIo.writeAnyTag(tag, new DataOutputStream(buffer));
        var bytes = buffer.toByteArray();
        var budget = NbtAccounter.defaultQuota();
        var input = new DataInputStream(new ByteArrayInputStream(bytes));
        var decoded = NbtIo.readAnyTag(input, budget);
        // FloatTag.valueOf and DoubleTag.valueOf map either zero to +0.
        if (!tag.equals(decoded) && !name.equals("negativeZero")) {
            throw new AssertionError("mismatch for " + name);
        }
        if (input.available() != 0 || budget.getDepth() != 0) throw new AssertionError(name);
        trace(name, budget.getUsage(), bytes);
    }

    @SuppressWarnings("removal")
    public static void main(String[] args) throws IOException {
        String text = new String(new char[]{0, 'A', 0x7f, 0x80, 0x7ff, 0x800, 0xd83d, 0xde80, 0xd800, '.', 0xdfff});
        var wrapper = new CompoundTag();
        wrapper.putInt("", 42);
        var mixed = new ListTag();
        mixed.add(StringTag.valueOf(text));
        mixed.add(IntTag.valueOf(7));
        mixed.add(new CompoundTag());
        mixed.add(wrapper);
        var homogeneous = new ListTag();
        homogeneous.add(IntTag.valueOf(0));
        homogeneous.add(IntTag.valueOf(Integer.MAX_VALUE));
        // Fix entry order only to make byte-for-byte comparison deterministic.
        var root = new CompoundTag(new LinkedHashMap<>());
        root.putByte("byte", (byte)-128);
        root.putShort("short", (short)-32768);
        root.putInt("int", Integer.MIN_VALUE);
        root.putLong("long", Long.MIN_VALUE);
        root.putFloat("float", 1.25f);
        root.putDouble("double", Double.NEGATIVE_INFINITY);
        root.putByteArray("bytes", new byte[]{-128, -1, 0, 1, 127});
        root.putString("text", text);
        root.put("list", mixed);
        root.put("same", homogeneous);
        root.put(text, wrapper);
        root.putIntArray("ints", new int[]{Integer.MIN_VALUE, 0, Integer.MAX_VALUE});
        root.putLongArray("longs", new long[]{Long.MIN_VALUE, 0, Long.MAX_VALUE});
        network("end", EndTag.INSTANCE);
        network("empty", new ListTag());
        network("negativeZero", new FloatTag(-0.0f));
        network("nan", new DoubleTag(Double.longBitsToDouble(0x7ff8123456789abcL)));
        network("root", root);

        var bytes = new ByteArrayOutputStream();
        var out = new BufferedBufferOutputStream(new byte[32768], bytes);
        FastNBTSerialiser.writeNamedTag(root, text, out, false);
        out.writeBuffer();
        var budget = NbtAccounter.defaultQuota();
        var read = FastNBTParser.nbtIoReadStream(new ByteArrayInputStream(bytes.toByteArray()), budget);
        if (!read.equals(root)) throw new AssertionError("named");
        trace("named", budget.getUsage(), bytes.toByteArray());

        bytes.reset();
        NbtIo.write(root, new DataOutputStream(bytes));
        budget = NbtAccounter.defaultQuota();
        read = NbtIo.read(new DataInputStream(new ByteArrayInputStream(bytes.toByteArray())), budget);
        if (!read.equals(root)) throw new AssertionError("file");
        trace("file", budget.getUsage(), bytes.toByteArray());
    }
}
