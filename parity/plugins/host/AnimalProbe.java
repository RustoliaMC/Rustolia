import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.entity.EntityTypes;
import org.bukkit.entity.Animals;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Player;
import org.bukkit.entity.Sheep;
import org.bukkit.entity.Strider;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityEnterLoveModeEvent;
import static org.mockito.Mockito.*;

final class AnimalProbe {
    static void run(LiveHost host) {
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(host.blocks.world);
        doReturn(true).when(host).ownsEntity(player);
        var seen = new ArrayList<Animals>();
        host.manager.registerEvent(EntityEnterLoveModeEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityEnterLoveModeEvent) raw;
                if (event.getHumanEntity() != player) return;
                var animal = event.getEntity();
                if (event.getTicksInLove() != 600 || !host.isPrimaryThread() || !host.ownsEntity(animal)
                    || !animal.isValid() || !animal.getUniqueId().equals(new UUID(1, 2))
                    || animal.getEntityId() != 63 || animal.getLocation().getX() != 4.5
                    || animal.getHealth() != 7 || !animal.isAdult() || !animal.canBreed()
                    || animal.getAge() != 0 || animal.isLoveMode()) return;
                if (animal instanceof Cow && animal.getBreedCause() == null && animal.getLoveModeTicks() == 0) {
                    event.setCancelled(true);
                } else if (animal instanceof Sheep && new UUID(3, 4).equals(animal.getBreedCause())
                    && animal.getLoveModeTicks() == -1) {
                    event.setTicksInLove(1500);
                } else if (animal instanceof Strider && new UUID(3, 4).equals(animal.getBreedCause())) {
                    event.setTicksInLove(900);
                } else return;
                seen.add(animal);
            }, host.manager.getPlugin("Foundation"));
        var data = ByteBuffer.allocate(80).putInt(63).putLong(1).putLong(2)
            .putInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.COW))
            .putDouble(4.5).putDouble(65).putDouble(1).putFloat(125).putFloat(-5).putFloat(7).putInt(0);
        if (!"cancel".equals(AnimalEvents.dispatch(host, player, data.array(), 64))) throw new AssertionError("Love veto");
        data.putInt(20, BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.SHEEP)).putInt(60, -1).putLong(3).putLong(4);
        if (!"ticks 1500".equals(AnimalEvents.dispatch(host, player, data.array(), 80))) throw new AssertionError("Love edit");
        data.putInt(20, BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.STRIDER));
        if (!"ticks 900".equals(AnimalEvents.dispatch(host, player, data.array(), 80))) throw new AssertionError("Strider love");
        data.putDouble(24, 16.0);
        if (!"reject".equals(AnimalEvents.dispatch(host, player, data.array(), 80))
            || seen.size() != 3 || seen.stream().anyMatch(a -> a.isValid() || host.ownsEntity(a))) {
            throw new AssertionError("Animal ownership");
        }
        System.out.println("ANIMAL LOVE veto ticks ownership");
    }
}
