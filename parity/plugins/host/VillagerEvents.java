import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerTradeEvent;
import java.nio.charset.StandardCharsets;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.AbstractVillager;
import org.bukkit.entity.Player;
import org.bukkit.entity.Villager;
import org.bukkit.event.entity.VillagerAcquireTradeEvent;
import org.bukkit.event.entity.VillagerCareerChangeEvent;
import org.bukkit.event.entity.VillagerCareerChangeEvent.ChangeReason;
import org.bukkit.event.entity.VillagerReplenishTradeEvent;
import org.bukkit.inventory.MerchantRecipe;

/** Bounded views of the villager before the pending change. */
final class VillagerEvents {
    private static final int MAX_TRADE_BYTES = 256 * 1024;

    static boolean validTradeLength(int length) {
        return length >= 118 && length <= MAX_TRADE_BYTES;
    }

    private static NamespacedKey identifier(FriendlyByteBuf input) {
        String name = input.readCharSequence(input.readUnsignedByte(), StandardCharsets.US_ASCII).toString();
        var key = NamespacedKey.fromString(name);
        if (key == null || !key.getNamespace().equals("minecraft")) {
            throw new IllegalArgumentException("Invalid villager identifier");
        }
        return key;
    }

    private static AbstractVillager merchant(LiveHost host, FriendlyByteBuf input, Player trader, boolean acquiring) {
        int header = input.readUnsignedByte();
        int level = header & 127;
        boolean wandering = (header & 128) != 0;
        int delay = wandering ? input.readInt() : 0;
        var target = wandering && input.readBoolean()
            ? new org.bukkit.Location(LiveHost.captured(host).world, input.readInt(), input.readInt(), input.readInt())
            : null;
        var type = Registry.VILLAGER_TYPE.getOrThrow(identifier(input));
        var profession = Registry.VILLAGER_PROFESSION.getOrThrow(identifier(input));
        var actor = MobSnapshot.animal(host, input, name -> switch (name) {
            case "getVillagerLevel" -> level;
            case "getVillagerType" -> type;
            case "getProfession" -> profession;
            case "getDespawnDelay" -> delay;
            case "getWanderingTowards" -> target == null ? null : target.clone();
            // Both goals are enabled on every supported native trader.
            case "canDrinkMilk", "canDrinkPotion" -> true;
            case "getTrader" -> trader;
            case "isTrading" -> trader != null;
            default -> throw new UnsupportedOperationException(name);
        });
        if (!(actor instanceof AbstractVillager villager)
            || wandering != (actor instanceof org.bukkit.entity.WanderingTrader) || level < 1 || level > 5 || (!acquiring && actor.isDead())) {
            throw new IllegalArgumentException("Invalid villager snapshot");
        }
        return villager;
    }

    static MerchantRecipe recipe(RegistryFriendlyByteBuf input) {
        int uses = input.readInt(), maxUses = input.readInt(), xp = input.readInt();
        int demand = input.readInt(), special = input.readInt();
        float multiplier = input.readFloat();
        int flags = input.readUnsignedByte();
        var first = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var second = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var result = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        if (first.isEmpty() || result.isEmpty() || flags > 3 || !Float.isFinite(multiplier))
            throw new IllegalArgumentException("Invalid merchant offer");
        var recipe = new MerchantRecipe(CraftItemStack.asBukkitCopy(result), uses, maxUses,
            (flags & 1) != 0, xp, multiplier, demand, special, (flags & 2) != 0);
        recipe.addIngredient(CraftItemStack.asBukkitCopy(first));
        if (!second.isEmpty()) recipe.addIngredient(CraftItemStack.asBukkitCopy(second));
        return recipe;
    }

    // The native transaction can change XP and use accounting only. Reject
    // ingredient, price or result edits before touching either inventory.
    private static boolean unchanged(MerchantRecipe before, MerchantRecipe after) {
        return before.getUses() == after.getUses() && before.getMaxUses() == after.getMaxUses()
            && before.getDemand() == after.getDemand() && before.getSpecialPrice() == after.getSpecialPrice()
            && before.getPriceMultiplier() == after.getPriceMultiplier()
            && before.hasExperienceReward() == after.hasExperienceReward()
            && before.shouldIgnoreDiscounts() == after.shouldIgnoreDiscounts()
            && before.getVillagerExperience() == after.getVillagerExperience()
            && before.getIngredients().equals(after.getIngredients()) && before.getResult().equals(after.getResult());
    }

    static String trade(LiveHost host, Player player, byte[] data, int length) {
        if (!validTradeLength(length) || length > data.length || MobSnapshot.current.get() != null
            || player != null && !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte();
            if (action > 3 || player == null && (action == 1 || action == 2)
                || player != null && action == 3) return "cancel";
            // Infection may generate the victim's first offers after lethal damage.
            var villager = merchant(host, input, action == 1 || action == 2 ? player : null, action == 0);
            if (!(villager instanceof Villager) && (action == 3 || villager.isDead())) return "cancel";
            if (player != null && player.getWorld() != villager.getWorld()) return "cancel";
            var before = recipe(input);
            if (action != 2 && input.isReadable()) return "cancel";
            MobSnapshot.current.set(villager);
            if (action == 2) return TradeSelection.call(host, player, villager, input);
            var offer = new MerchantRecipe(before);
            if (action == 3) {
                var event = new VillagerReplenishTradeEvent(villager, offer);
                host.manager.callEvent(event);
                // Both restock and catch-up reset the original offer only on approval.
                return event.isCancelled() || !unchanged(before, offer) ? "cancel" : "trade 3";
            }
            if (action == 0) {
                var event = new VillagerAcquireTradeEvent(villager, offer);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : tradeReply(3, event.getRecipe(), false);
            }
            if (action != 1 || player == null) return "cancel";
            var event = new PlayerTradeEvent(player, villager, offer, true, true);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            int flags = (event.willIncreaseTradeUses() ? 1 : 0) | (event.isRewardingExp() ? 2 : 0);
            return tradeReply(flags, event.getTrade(), event.getTrade() != offer);
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String tradeReply(int flags, MerchantRecipe recipe, boolean replacement) {
        var output = Unpooled.buffer(128, MAX_TRADE_BYTES);
        try {
            TradeSelection.writeOffer(output, recipe);
            return "trade " + (flags | (replacement ? 8 : 0)) + "|" + io.netty.buffer.ByteBufUtil.hexDump(output);
        } finally {
            output.release();
        }
    }

    private static org.bukkit.entity.Mob collector(LiveHost host, RegistryFriendlyByteBuf input) {
        if (input.getUnsignedByte(input.readerIndex()) != 0) {
            var merchant = merchant(host, input, null, false);
            return merchant instanceof Villager ? merchant : null;
        }
        input.readByte();
        return collector(host, input, ItemStack.OPTIONAL_STREAM_CODEC.decode(input));
    }

    private static org.bukkit.entity.Mob collector(LiveHost host, RegistryFriendlyByteBuf input, ItemStack sample) {
        var holder = new java.util.concurrent.atomic.AtomicReference<org.bukkit.entity.Mob>();
        var actor = MobSnapshot.animal(host, input, name -> {
            if (!name.equals("getEquipment")) throw new UnsupportedOperationException(name);
            var hand = holder.get() instanceof org.bukkit.entity.PiglinAbstract
                ? org.bukkit.inventory.EquipmentSlot.OFF_HAND : org.bukkit.inventory.EquipmentSlot.HAND;
            return MobSnapshot.equipment(holder.get(), hand, sample);
        });
        if (!(actor instanceof org.bukkit.entity.Allay || actor instanceof org.bukkit.entity.PiglinAbstract
            || actor instanceof org.bukkit.entity.Fox || actor instanceof org.bukkit.entity.Panda
            || actor instanceof org.bukkit.entity.Dolphin
            || actor instanceof org.bukkit.entity.Armadillo || actor instanceof org.bukkit.entity.Goat
            || actor instanceof org.bukkit.entity.Sheep || actor instanceof org.bukkit.entity.Bogged
            || actor instanceof org.bukkit.entity.Snowman)
            || actor.isDead()) return null;
        holder.set(actor);
        return actor;
    }

    static String barter(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            // PiglinAi clears the offhand before it rolls the barter table.
            if (!(collector(host, input, ItemStack.EMPTY) instanceof org.bukkit.entity.Piglin piglin)) return "cancel";
            var payment = CraftItemStack.asBukkitCopy(ItemStack.STREAM_CODEC.decode(input));
            int count = input.readUnsignedShort();
            var original = new java.util.ArrayList<ItemStack>(count);
            var outcomes = new java.util.ArrayList<org.bukkit.inventory.ItemStack>(count);
            for (int i = 0; i < count; i++) {
                var item = ItemStack.STREAM_CODEC.decode(input);
                original.add(item);
                outcomes.add(CraftItemStack.asBukkitCopy(item));
            }
            if (input.isReadable()) return "cancel";
            MobSnapshot.current.set(piglin);
            var event = new org.bukkit.event.entity.PiglinBarterEvent(piglin, payment, outcomes);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : TrialEvents.edits(original, event.getOutcome());
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String item(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || HopperEvents.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            boolean dead = input.getUnsignedByte(input.readerIndex()) == 255;
            org.bukkit.entity.Mob actor;
            if (dead) {
                input.skipBytes(1);
                actor = MobSnapshot.read(host, input.readInt(), input, 0, null);
                if (!actor.isDead()) return "cancel";
            } else {
                actor = collector(host, input);
                if (actor == null) return "cancel";
            }
            int drop = input.readUnsignedByte(), remaining = input.readInt();
            var world = actor.getWorld();
            var item = new GroundItemView(input, world, drop == 0);
            var pos = item.view.getLocation();
            if (dead && (drop != 1 || item.view.getItemStack().getType() != org.bukkit.Material.WITHER_ROSE)) return "cancel";
            if (drop > 1 || remaining < 0 || input.isReadable()
                || !host.owns(world, pos.getBlockX() >> 4, pos.getBlockZ() >> 4)) return "cancel";
            MobSnapshot.current.set(actor);
            HopperEvents.current.set(item.view);
            if (drop == 0) {
                var event = new org.bukkit.event.entity.EntityPickupItemEvent(actor, item.view, remaining);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
            } else {
                var event = new org.bukkit.event.entity.EntityDropItemEvent(actor, item.view);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
            }
            return item.change() == 0 ? "allow" : "cancel";
        } finally {
            HopperEvents.current.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String career(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            if (!(merchant(host, input, null, false) instanceof Villager villager)) return "cancel";
            int reason = input.readUnsignedByte();
            var next = Registry.VILLAGER_PROFESSION.getOrThrow(identifier(input));
            if (reason > 1 || input.isReadable()) return "cancel";
            MobSnapshot.current.set(villager);
            var event = new VillagerCareerChangeEvent(villager, next,
                reason == 0 ? ChangeReason.EMPLOYED : ChangeReason.LOSING_JOB);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "profession " + event.getProfession().getKey();
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }
}
