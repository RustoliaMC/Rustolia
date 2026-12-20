import io.canvasmc.canvas.WorldConfig;
import java.util.List;
import java.util.UUID;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Prediction;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.ExperienceOrb;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.bukkit.GameMode;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftExperienceOrb;
import org.bukkit.craftbukkit.entity.CraftItem;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftInventoryPlayer;
import org.bukkit.entity.ExperienceOrb.SpawnReason;
import org.bukkit.event.block.BlockBreakEvent;
import static org.mockito.Mockito.*;

/** Independent Java award and repair decisions with the same GardenGuard
 * listener. No host-side event dispatcher or native callbacks run here. */
final class AwardReference {
    static void run(ServerLevel level, CraftPlayer player, ServerPlayer handle) {
        var access = (RegistryAccess.Frozen) CraftRegistry.getMinecraftRegistry();
        var server = mock(MinecraftServer.class);
        var registry = new ReloadableServerRegistries.Holder(access);
        when(server.reloadableRegistries()).thenReturn(registry);
        when(level.getServer()).thenReturn(server);
        when(level.registryAccess()).thenReturn(access);
        var config = mock(WorldConfig.class);
        config.entities = new WorldConfig.Entities();
        when(level.canvasConfig()).thenReturn(config);
        var random = new LegacyRandomSource(27103L);
        when(level.getRandom()).thenReturn(random);
        when(handle.getRandom()).thenReturn(random);
        var tool = new ItemStack(Items.IRON_PICKAXE);
        tool.enchant(access.lookupOrThrow(Registries.ENCHANTMENT).getOrThrow(Enchantments.MENDING), 1);
        tool.setDamageValue(4);
        var inventory = new Inventory(handle, new EntityEquipment());
        when(handle.getInventory()).thenReturn(inventory);
        inventory.setSelectedSlot(3);
        inventory.setItem(3, tool);
        var contents = new CraftInventoryPlayer(inventory);
        when(player.getInventory()).thenReturn(contents);
        when(handle.getItemBySlot(any())).thenAnswer(call ->
            call.getArgument(0) == EquipmentSlot.MAINHAND ? tool : ItemStack.EMPTY);
        when(player.getGameMode()).thenReturn(GameMode.SURVIVAL);
        when(player.getCanPickupItems()).thenReturn(true);
        when(player.hasPermission("garden.break")).thenReturn(true);
        when(player.getExpCooldown()).thenAnswer(call -> handle.takeXpDelay);
        var block = mock(Block.class);
        when(block.getType()).thenReturn(Material.DIAMOND_ORE);
        int[] credited = {0};
        doAnswer(call -> {
            credited[0] += (int) call.getArgument(0);
            return null;
        }).when(handle).giveExperiencePoints(anyInt());
        int diamonds = 0;
        for (int i = 0; i < 4; i++) {
            var event = new BlockBreakEvent(block, player);
            event.setExpToDrop(Blocks.DIAMOND_ORE.getExpDrop(Blocks.DIAMOND_ORE.defaultBlockState(),
                level, new BlockPos(1578, 64, 41), tool, true));
            if (!event.callEvent() || event.isDropItems() != (i > 0) || event.getExpToDrop() != (i == 0 ? 7 : 0)) {
                throw new AssertionError("Incorrect reference ore decision");
            }
            // The reference supplies one ordinary mining wear per break.
            tool.setDamageValue(tool.getDamageValue() + 1);
            if (event.isDropItems()) diamonds += drop(level, handle, i);
            if (event.getExpToDrop() == 0) continue;
            var orb = mock(ExperienceOrb.class);
            var view = mock(CraftExperienceOrb.class, EntityAdapterDefaults::mockDefault);
            when(orb.getBukkitEntity()).thenReturn(view);
            when(orb.level()).thenReturn(level);
            when(orb.getValue()).thenReturn(event.getExpToDrop());
            orb.count = 1;
            when(view.getExperience()).thenAnswer(call -> orb.getValue());
            when(view.getCount()).thenAnswer(call -> orb.count);
            when(view.getUniqueId()).thenReturn(new UUID(0, 2));
            when(view.getSpawnReason()).thenReturn(SpawnReason.BLOCK_BREAK);
            var trigger = player.getUniqueId();
            when(view.getTriggerEntityId()).thenReturn(trigger);
            doCallRealMethod().when(orb).playerTouch(handle);
            orb.playerTouch(handle);
            if (orb.count != 1 || handle.takeXpDelay != 0) throw new AssertionError("Pickup veto failed");
            orb.playerTouch(handle);
            if (orb.count != 0 || handle.takeXpDelay != 5) throw new AssertionError("Pickup did not finish");
        }
        if (diamonds != 2 || !inventory.getItem(0).is(Items.DIAMOND)) throw new AssertionError("Wrong pickup");
        when(player.getHandle()).thenReturn(handle);
        throwsFromHand(level, handle, inventory);
        Bootstrap.realStdoutPrintln("AWARD RESULT " + credited[0] + " " + tool.getDamageValue()
            + " " + inventory.getItem(0).getCount() + " " + inventory.getItem(5).getCount());
    }

    // This overload contains the CraftBukkit cancellation and hand restore
    // path. Only the pending entity and the server endpoint are stand-ins.
    private static void throwsFromHand(ServerLevel level, ServerPlayer player, Inventory inventory) {
        inventory.setSelectedSlot(5);
        inventory.setItem(5, new ItemStack(Items.COAL, 4));
        doCallRealMethod().when(player).drop(any(), eq(true), eq(Prediction.PREDICTED), eq(false), eq(true), isNull());
        for (int pass = 1; pass <= 3; ++pass) {
            var removed = inventory.removeFromSelected(pass == 2);
            var entity = mock(ItemEntity.class);
            var view = mock(CraftItem.class, EntityAdapterDefaults::mockDefault);
            when(player.createItemStackToDrop(removed, false, true)).thenReturn(entity);
            when(entity.getBukkitEntity()).thenReturn(view);
            when(view.getHandle()).thenReturn(entity);
            var thrower = player.getBukkitEntity().getUniqueId();
            when(view.getThrower()).thenReturn(thrower);
            entity.pickupDelay = 40;
            when(view.getPickupDelay()).thenCallRealMethod();
            var stack = new ItemStack[] {removed};
            when(entity.getItem()).thenAnswer(call -> stack[0]);
            doAnswer(call -> {
                stack[0] = call.getArgument(0);
                return null;
            }).when(entity).setItem(any());
            when(view.getItemStack()).thenCallRealMethod();
            doCallRealMethod().when(view).setItemStack(any());
            var result = player.drop(removed, true, Prediction.PREDICTED, false, true, null);
            if (inventory.getSelectedItem().getCount() != 5 - pass) throw new AssertionError("Missing hand correction");
            if (pass < 3) {
                if (result != null) throw new AssertionError("Cancelled throw");
                verify(level, never()).addFreshEntity(entity);
            } else {
                if (result != entity || !entity.getItem().is(Items.GOLD_NUGGET) || entity.getItem().getCount() != 2) {
                    throw new AssertionError("Incorrect throw result");
                }
                verify(level).addFreshEntity(entity);
            }
        }
    }

    // Route an ordinary captured diamond through the real CraftBukkit
    // handler. Count only stacks that would reach level.addFreshEntity.
    private static int drop(ServerLevel level, ServerPlayer player, int pass) {
        var after = mock(Block.class);
        when(after.getType()).thenReturn(Material.AIR);
        var before = mock(org.bukkit.block.BlockState.class);
        when(before.getType()).thenReturn(Material.DIAMOND_ORE);
        when(before.getBlock()).thenReturn(after);
        var item = mock(ItemEntity.class);
        var view = mock(CraftItem.class, EntityAdapterDefaults::mockDefault);
        when(item.getBukkitEntity()).thenReturn(view);
        when(item.level()).thenReturn(level);
        when(view.getUniqueId()).thenReturn(new UUID(1, pass));
        when(view.getHandle()).thenReturn(item);
        item.pickupDelay = 10;
        when(view.getPickupDelay()).thenCallRealMethod();
        var stack = new ItemStack[] {new ItemStack(Items.DIAMOND)};
        when(item.getItem()).thenAnswer(call -> stack[0]);
        doAnswer(call -> {
            stack[0] = call.getArgument(0);
            return null;
        }).when(item).setItem(any());
        when(view.getItemStack()).thenCallRealMethod();
        doCallRealMethod().when(view).setItemStack(any());
        int[] total = {0};
        when(level.addFreshEntity(item)).thenAnswer(call -> {
            if (!item.getItem().is(Items.DIAMOND)) throw new AssertionError("Wrong material");
            total[0] += item.getItem().getCount();
            return true;
        });
        CraftEventFactory.handleBlockDropItemEvent(after, before, player, List.of(item));
        if (total[0] > 0) {
            item.pickupDelay = 0;
            when(view.isValid()).thenReturn(true);
            doCallRealMethod().when(item).playerTouch(player);
            for (int i = 1; i <= 4; ++i) {
                item.playerTouch(player);
                if (i < 4 && (!player.getInventory().getItem(0).isEmpty() || item.getItem().getCount() != 2)) {
                    throw new AssertionError("Cancelled pickup mutated inventory or item");
                }
                verify(player, times(i < 4 ? 1 : 2)).take(item, 2);
            }
        }
        return total[0];
    }
}
