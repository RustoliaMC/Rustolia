import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.PufferFishStateChangeEvent;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftTropicalFish;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Axolotl;
import org.bukkit.entity.Fish;
import org.bukkit.event.player.PlayerBucketEntityEvent;
import org.bukkit.entity.Player;
import org.bukkit.entity.PufferFish;
import org.bukkit.entity.Salmon;
import org.bukkit.event.player.PlayerBucketFishEvent;
import org.bukkit.inventory.EquipmentSlot;

/** Both events run on the fish owner before the proposed change. */
final class FishEvents {
    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            boolean capture = player != null;
            int hand = capture ? input.readUnsignedByte() : 0;
            int salmon = capture ? input.readUnsignedByte() : 0;
            int puff = input.readUnsignedByte();
            int packed = capture ? input.readInt() : 0;
            int next = capture ? 0 : input.readUnsignedByte();
            boolean fromBucket = capture && input.readBoolean();
            int variant = capture ? input.readUnsignedByte() : 255;
            int age = capture ? input.readInt() : 0;
            boolean locked = capture && input.readBoolean();
            boolean axolotl = variant != 255;
            if (axolotl && variant >= Axolotl.Variant.values().length) return "cancel";
            int nameLength = capture ? input.readUnsignedShort() : 0;
            if (input.readableBytes() < nameLength + 4 + MobSnapshot.LENGTH) return "cancel";
            String name = nameLength == 0 ? null
                : input.readCharSequence(nameLength, java.nio.charset.StandardCharsets.UTF_8).toString();
            if (hand > 1 || puff > 2 || next > 2 || salmon >= Salmon.Variant.values().length) return "cancel";
            var actor = MobSnapshot.animal(host, input, method -> switch (method) {
                case "getVariant" -> axolotl ? Axolotl.Variant.values()[variant] : Salmon.Variant.values()[salmon];
                case "getAge" -> age;
                case "getAgeLock" -> locked;
                case "isAdult" -> age >= 0;
                case "isBaby" -> age < 0;
                case "getPuffState" -> puff;
                case "isFromBucket" -> {
                    if (!capture) throw new UnsupportedOperationException(method);
                    yield fromBucket;
                }
                case "getCustomName", "customName" -> {
                    if (!capture) throw new UnsupportedOperationException(method);
                    yield name == null || method.equals("getCustomName") ? name
                        : net.kyori.adventure.text.Component.text(name);
                }
                case "getPattern" -> CraftTropicalFish.getPattern(packed);
                case "getBodyColor" -> CraftTropicalFish.getBodyColor(packed);
                case "getPatternColor" -> CraftTropicalFish.getPatternColor(packed);
                default -> throw new UnsupportedOperationException(method);
            });
            if (actor.isDead() || !(axolotl ? actor instanceof Axolotl : actor instanceof Fish)) return "cancel";
            var fish = actor;
            MobSnapshot.current.set(fish);
            if (!capture) {
                if (!(fish instanceof PufferFish puffer) || input.isReadable()) return "cancel";
                var event = new PufferFishStateChangeEvent(puffer, next);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (player.getWorld() != fish.getWorld() || !host.ownsEntity(player)) return "cancel";
            var bucket = ItemStack.STREAM_CODEC.decode(input);
            var filled = ItemStack.STREAM_CODEC.decode(input);
            var expected = switch (fish.getType()) {
                case AXOLOTL -> Items.AXOLOTL_BUCKET;
                case TADPOLE -> Items.TADPOLE_BUCKET;
                case COD -> Items.COD_BUCKET;
                case SALMON -> Items.SALMON_BUCKET;
                case PUFFERFISH -> Items.PUFFERFISH_BUCKET;
                case TROPICAL_FISH -> Items.TROPICAL_FISH_BUCKET;
                default -> null;
            };
            if (input.isReadable() || !bucket.is(Items.WATER_BUCKET) || expected == null
                || !filled.is(expected) || filled.getCount() != 1) return "cancel";
            var used = CraftItemStack.asBukkitCopy(bucket);
            var result = CraftItemStack.asBukkitCopy(filled);
            var slot = hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND;
            PlayerBucketEntityEvent event = fish instanceof Fish ordinary
                ? new PlayerBucketFishEvent(player, ordinary, used, result, slot)
                : new PlayerBucketEntityEvent(player, fish, used, result, slot);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "bucket " + ItemChanges.encode(filled, event.getEntityBucket());
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }
}
