import com.google.gson.JsonElement;
import com.mojang.serialization.DynamicOps;
import com.mojang.serialization.JsonOps;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.npc.villager.VillagerData;
import net.minecraft.world.item.trading.TradeSet;
import net.minecraft.world.item.trading.TradeSets;
import net.minecraft.world.item.trading.VillagerTrade;

/** Export ordered trade definitions before the merchant evaluates predicates or draws offers. */
public final class VillagerTradesDump {
    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var professions = access.lookupOrThrow(Registries.VILLAGER_PROFESSION);
        var sets = access.lookupOrThrow(Registries.TRADE_SET);
        var ops = access.createSerializationContext(JsonOps.INSTANCE);
        var text = new StringBuilder("RustoliaVillagerTrades\t1\n");
        int rows = 0;
        for (var profession : professions) {
            var name = professions.getResourceKey(profession).orElseThrow().identifier();
            for (int level = VillagerData.MIN_VILLAGER_LEVEL; level <= VillagerData.MAX_VILLAGER_LEVEL; level++) {
                var setKey = profession.getTrades(level);
                if (setKey == null) continue;
                rows += append(text, name.toString(), level, sets.getOrThrow(setKey).value(), ops);
            }
        }
        if (rows == 0) throw new IOException("No village professions provided trade definitions");
        // WanderingTrader.updateTrades evaluates these groups in order.
        var trader = java.util.List.of(TradeSets.WANDERING_TRADER_BUYING, TradeSets.WANDERING_TRADER_UNCOMMON,
            TradeSets.WANDERING_TRADER_COMMON);
        for (int group = 0; group < trader.size(); group++) {
            var set = sets.getOrThrow(trader.get(group)).value();
            if (append(text, "minecraft:wandering_trader", group + 1, set, ops) == 0)
                throw new IOException("Missing wandering trader group " + trader.get(group));
        }
        Path path = Path.of(args[0]).toAbsolutePath();
        Files.createDirectories(path.getParent());
        Path temp = Files.createTempFile(path.getParent(), "villager-trades-", ".tmp");
        try {
            Files.writeString(temp, text);
            Files.move(temp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
    }

    private static int append(StringBuilder text, String name, int level, TradeSet set, DynamicOps<JsonElement> ops) {
        int rows = 0;
        // Preserve the exact holder order selected by the pinned data pack.
        for (var trade : set.trades()) {
            var key = trade.unwrapKey().orElseThrow().identifier();
            var definition = VillagerTrade.CODEC.encodeStart(ops, trade.value()).getOrThrow();
            text.append(name).append('\t').append(level).append('\t').append(key)
                .append('\t').append(definition).append('\n');
            rows++;
        }
        return rows;
    }
}
