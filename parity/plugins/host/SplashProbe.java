import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.WaterBottleSplashEvent;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import org.bukkit.Material;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Player;
import org.bukkit.entity.SplashPotion;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import org.bukkit.event.entity.PotionSplashEvent;
import static org.mockito.Mockito.*;

final class SplashProbe {
    private static Player player(LiveHost host, int id, boolean owned) {
        var player = mock(Player.class);
        when(player.getWorld()).thenReturn(host.blocks.world);
        when(player.getEntityId()).thenReturn(id);
        when(player.getUniqueId()).thenReturn(new UUID(id, 2));
        doReturn(owned).when(host).ownsEntity(player);
        return player;
    }

    private static void blocks(LiveHost host, Player shooter, RegistryFriendlyByteBuf input) {
        var block = mock(org.bukkit.block.Block.class);
        when(host.blocks.world.getBlockAt(0, 2, 0)).thenReturn(block);
        var dirt = Blocks.DIRT.defaultBlockState();
        var campfire = Blocks.CAMPFIRE.defaultBlockState();
        when(block.getBlockData()).thenReturn(dirt.asBlockData());
        var seen = new ArrayList<org.bukkit.entity.Entity>();
        var phases = new ArrayList<org.bukkit.entity.Entity>();
        var order = new StringBuilder();
        var plugin = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(PotionSplashEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var shot = ((PotionSplashEvent) raw).getPotion();
                if (shot.getEntityId() == 120 && host.ownsEntity(shot)) {
                    phases.add(shot);
                    order.append(raw instanceof WaterBottleSplashEvent ? 'W' : 'P');
                }
            }, plugin);
        host.manager.registerEvent(org.bukkit.event.entity.LingeringPotionSplashEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var shot = ((org.bukkit.event.entity.LingeringPotionSplashEvent) raw).getEntity();
                if (shot.getEntityId() == 120 && host.ownsEntity(shot)) {
                    phases.add(shot);
                    order.append('L');
                }
            }, plugin);
        host.manager.registerEvent(EntityChangeBlockEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (EntityChangeBlockEvent) raw;
                var actor = event.getEntity();
                if (event.getBlock() != block || !host.ownsEntity(actor)) return;
                if (actor == shooter) {
                    if (event.getTo() != Material.MUD) return;
                } else if (!(actor instanceof org.bukkit.entity.ThrownPotion potion)
                    || event.getTo() != Material.CAMPFIRE || !actor.isValid()
                    || potion.getShooter() != (seen.size() == 2 ? shooter : null)
                    || potion.getPotionMeta().getBasePotionType() != org.bukkit.potion.PotionType.WATER) return;
                if (actor != shooter) {
                    phases.add(actor);
                    order.append('B');
                }
                seen.add(actor);
                event.setCancelled(seen.size() % 2 == 1);
            }, host.manager.getPlugin("Foundation"));
        int mud = Block.getId(Blocks.MUD.defaultBlockState());
        for (var item : List.of(Items.POTION, Items.SPLASH_POTION, Items.LINGERING_POTION)) {
            var place = PluginLauncher.placementStack(Item.getId(item), 1, mud);
            if (!ItemStack.matches(place, PotionContents.createItemStack(item, Potions.WATER))) {
                throw new AssertionError("Mud placement item");
            }
        }
        var proposal = ByteBuffer.allocate(EnvironmentEvents.CHANGE_LENGTH).putInt(0).putInt(2).putInt(0).putInt(mud).put((byte)0).flip();
        if (!"cancel".equals(EnvironmentEvents.change(host, shooter, proposal))
            || !"allow".equals(EnvironmentEvents.change(host, shooter, proposal.rewind()))) throw new AssertionError("Mud event");
        when(block.getBlockData()).thenReturn(campfire.asBlockData());
        for (var item : List.of(Items.SPLASH_POTION, Items.LINGERING_POTION)) {
            input.clear();
            input.writeInt(120).writeLong(1).writeLong(2).writeDouble(0.5).writeDouble(2).writeDouble(0.5);
            input.writeDouble(0).writeDouble(-0.5).writeDouble(0).writeFloat(0).writeFloat(-90);
            input.writeInt(8);
            int phaseAt = input.writerIndex();
            input.writeByte(0).writeByte(3);
            input.writeUUID(shooter.getUniqueId());
            input.writeVarInt(1).writeVarInt(Item.getId(item)).writeVarInt(1).writeVarInt(0);
            input.writeVarInt(BuiltInRegistries.DATA_COMPONENT_TYPE.getId(DataComponents.POTION_CONTENTS));
            PotionContents.STREAM_CODEC.encode(input, new PotionContents(Potions.WATER));
            boolean first = item == Items.SPLASH_POTION;
            int payload = input.writerIndex();
            phases.clear();
            for (int phase : new int[]{1, 0, 2}) {
                input.writerIndex(payload).setByte(phaseAt, phase);
                if (phase == 0) {
                    input.writeInt(0).writeInt(2).writeInt(0).writeInt(Block.getId(campfire.setValue(BlockStateProperties.LIT, false)));
                    input.writeByte(0);
                } else {
                    input.writeInt(-1).writeInt(0).writeInt(2).writeInt(0).writeByte(1).writeShort(0).writeShort(0);
                    if (!first) input.writeInt(121).writeLong(3).writeLong(4).writeDouble(0.5).writeDouble(2).writeDouble(0.5);
                }
                int action = phase == 0 ? 67 : first ? 57 : 60;
                String reply = LaunchEvents.dispatch(host, first ? shooter : null, input.array(), input.writerIndex(), action);
                String expected = phase == 0 ? (first ? "cancel" : "allow")
                    : "splash " + (phase == 1) + " " + (phase == 2) + (first ? "" : " false");
                if (!expected.equals(reply) || host.ownsEntity(phases.getLast())) throw new AssertionError("Water phase " + reply);
            }
            if (phases.size() != 3 || phases.stream().anyMatch(p -> p != phases.getFirst())) {
                throw new AssertionError("Water projectile identity");
            }
        }
        if (!"WBPWBL".contentEquals(order)) throw new AssertionError("Water block order " + order);
        if (seen.size() != 4 || host.ownsEntity(seen.getLast())) throw new AssertionError("Water actor scope");
        System.out.println("WATER BLOCK PROBE player mud and independent thrown douse veto");
    }

    static void run(LiveHost host) {
        var shooter = player(host, 41, true);
        var victim = player(host, 42, true);
        var remote = player(host, 43, false);
        var previous = host.onlinePlayers();
        doReturn(List.of(shooter, victim, remote)).when(host).onlinePlayers();
        var water = new ArrayList<SplashPotion>();
        var potions = new ArrayList<SplashPotion>();
        host.manager.registerEvent(PotionSplashEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PotionSplashEvent) raw;
                if (!(event.getPotion() instanceof SplashPotion shot) || !host.isPrimaryThread()
                    || !host.ownsEntity(shot) || !shot.isValid() || shot.getEffects().size() != 1) return;
                int id = shot.getEntityId();
                if (id == 91 ? event.getHitEntity() != victim || event.getHitBlock() != null
                    : event.getHitBlockFace() != BlockFace.UP || event.getHitBlock() == null) return;
                if (shot.getShooter() != (id == 94 ? null : shooter)) return;
                if (event instanceof WaterBottleSplashEvent bottle) {
                    if (bottle.getToExtinguish().size() != (id == 94 ? 0 : 1)) return;
                    if (id == 90) bottle.getToExtinguish().remove(victim);
                    event.setCancelled(id == 91 || id == 93);
                    water.add(shot);
                } else {
                    if (water.getLast() != shot || event.isCancelled()) return;
                    if (id != 94) {
                        if (event.getIntensity(shooter) != 0.5 || event.getIntensity(victim) != 0.75
                            || event.getAffectedEntities().size() != 2) return;
                        event.setIntensity(shooter, 2);
                        event.setIntensity(victim, id == 91 ? 0.125 : 0);
                        event.setIntensity(remote, 1);
                    } else if (!event.getAffectedEntities().isEmpty()) return;
                    event.setCancelled(id == 92 || id == 93);
                    potions.add(shot);
                }
            }, host.manager.getPlugin("Foundation"));

        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            blocks(host, shooter, input);
            String[] replies = {"true true 1.0 0.0 0.0 false", "false true 1.0 0.125 0.0 false",
                "true false 0.0 0.0 0.0 true", "false false 0.0 0.0 0.0 false", "true true"};
            for (int id = 90; id <= 94; id++) {
                input.clear();
                input.writeInt(id).writeLong(1).writeLong(2).writeDouble(0.5).writeDouble(1).writeDouble(0.5);
                input.writeDouble(0).writeDouble(-0.5).writeDouble(0).writeFloat(0).writeFloat(-90);
                input.writeInt(8).writeByte(0).writeByte(3);
                input.writeUUID(shooter.getUniqueId());
                LaunchProbe.potionStack(input);
                if (id == 91) input.writeInt(42);
                else input.writeInt(-1).writeInt(0).writeInt(0).writeInt(0).writeByte(1);
                if (id == 94) input.writeShort(0).writeShort(0);
                else input.writeShort(3).writeInt(41).writeDouble(0.5).writeInt(42).writeDouble(0.75)
                    .writeInt(43).writeDouble(1).writeShort(1).writeInt(42);
                String reply = LaunchEvents.dispatch(host, id == 94 ? null : shooter, input.array(), input.writerIndex(), 57);
                if (!("splash " + replies[id - 90]).equals(reply)) throw new AssertionError("Splash " + id + ": " + reply);
            }
            input.writeByte(0);
            if (!"cancel".equals(LaunchEvents.dispatch(host, null, input.array(), input.writerIndex(), 57))
                || water.size() != 5 || !water.equals(potions) || water.stream().anyMatch(host::ownsEntity)) {
                throw new AssertionError("Splash event scope");
            }
        } finally {
            doReturn(previous).when(host).onlinePlayers();
            input.release();
        }
        System.out.println("SPLASH IMPACT PROBE water potion hit context intensities and cancellation");
    }
}
