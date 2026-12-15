import com.google.gson.Gson;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.nbt.TagParser;
import net.minecraft.server.Bootstrap;

/** The same parser and chat formatter as /data, without command routing. */
public final class SnbtTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var root = Path.of(args[0]);
        var json = new Gson();
        record Sample(String input, String pretty) {}
        var rows = new ArrayList<String>();
        for (var input : List.of(
            "{}", " { k: hello, k: world, flag:TrUe, value:false, } ",
            "{id:'demo:test',a:[1,2,{x:1},'hello',false],empty:[],meta:{owner:\"Mé 🌙\"}}",
            "{bytes:[B;1,-2b,255ub],ints:[I;2b,3s,-4],longs:[L;9,10L,5i,],empty:[B;]}",
            "{n:[-128B,127b,32767S,-32768s,2147483647,-2147483648,-9223372036854775808L]}",
            "{f:[0F,-0.0d,1d,+.5F,5.,3.14,1.5e-3f,-7e6,3.15e+12,1e-7f,1e7d]}",
            "{radix:[0xFF,0b1101,0xffub,65_535us,4294967295ui,18446744073709551615uL,2_001i]}",
            "{'space key':'a\"b\\'c',a:\"'hey'\",b:'\\n\\t\\b\\r\\f\\x1B\\u2603\\U0001F331\\\\'}",
            "{abc.def:word+1, +:false, 1:1, '-id':true, 'a:b':'two words', '🎈':leaf}",
            "{Aa:1,BB:2,k:3,f:4,h:5,g:6,z:7,a:8,b:9,c:10,d:11,e:12,j:13,x:14,y:15}",
            "{nested:[{a:[B;]},[1b,2b],[],[L;4,],],b:[I;],l:[L;]}",
            "{a:[I;" + "1,".repeat(129) + "],b:[" + "1,".repeat(129) + "]}",
            "{n:128b}", "{n:32768s}", "{n:2147483648}", "{n:-1ub}", "{n:18446744073709551616ul}",
            "{n:01}", "{n:1e999}", "{n:1e}", "{n:123abc}", "{n:0x}", "{n:1_}",
            "{a:[B;128]}", "{a:[B;1s]}", "{a:[I;1L]}", "{a:[L;1.0]}", "{a:[b;1]}",
            "{'':1}", "{x:'\\q'}", "{k:}", "{x:1,,y:2}", "{x:one two}", "{x:[0}", "{a:3} extra", "[1,2]")) {
            String pretty = null;
            try {
                var value = TagParser.parseCompoundFully(input);
                pretty = NbtUtils.toPrettyComponent(value).getString();
                NbtIo.write(value, root.resolve(rows.size() + ".nbt"));
            } catch (CommandSyntaxException rejected) {
                // Omitted pretty field marks a rejection.
            }
            rows.add(json.toJson(new Sample(input, pretty)));
        }
        Files.write(root.resolve("trace.jsonl"), rows);
    }
}
