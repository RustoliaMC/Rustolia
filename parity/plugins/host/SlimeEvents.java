import io.netty.buffer.Unpooled;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Slime;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason;
import org.bukkit.event.entity.SlimeSplitEvent;

final class SlimeEvents {
    static final int LENGTH = 3 * Integer.BYTES + MobSnapshot.LENGTH;

    static String dispatch(LiveHost host, byte[] data, int length, boolean split) {
        if (length != LENGTH || data.length < length || MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int size = input.readInt(), value = input.readInt(), id = input.readInt();
            if (size != 1 && size != 2 && size != 4) return "cancel";
            SpawnReason reason = split ? null : switch (value) {
                case 0 -> SpawnReason.COMMAND;
                case 1 -> SpawnReason.SPAWNER_EGG;
                case 2 -> SpawnReason.SPAWNER;
                case 3 -> SpawnReason.POTION_EFFECT;
                case 4 -> SpawnReason.SLIME_SPLIT;
                case 5 -> SpawnReason.NATURAL;
                case 6 -> SpawnReason.DISPENSE_EGG;
                default -> throw new IllegalArgumentException("Unknown slime spawn reason");
            };
            if (split && (size == 1 || value < 2 || value > 4)) return "cancel";
            var mob = MobSnapshot.read(host, id, input, size, reason, null, LiveHost.captured(host).world);
            if (!(mob instanceof Slime slime) || (mob.getType() != EntityType.SLIME && mob.getType() != EntityType.MAGMA_CUBE)
                || mob.isDead() != split || input.isReadable()) return "cancel";
            MobSnapshot.current.set(mob);
            if (!split) {
                var spawn = new CreatureSpawnEvent(slime, reason);
                host.manager.callEvent(spawn);
                return spawn.isCancelled() ? "cancel" : "allow";
            }
            var event = new SlimeSplitEvent(slime, value);
            host.manager.callEvent(event);
            return event.isCancelled() || event.getCount() <= 0 ? "cancel" : Integer.toString(event.getCount());
        } catch (IndexOutOfBoundsException | IllegalArgumentException malformed) {
            return "cancel";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }
}
