import io.netty.buffer.Unpooled;
import java.io.BufferedOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.Prediction;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.item.component.DyedItemColor;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.ShulkerBoxBlock;
import net.minecraft.world.level.block.entity.BannerPatternLayers;
import net.minecraft.world.level.block.entity.BannerPatterns;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.event.block.CauldronLevelChangeEvent.ChangeReason;
import org.bukkit.event.player.PlayerBucketEmptyEvent;
import org.bukkit.event.player.PlayerBucketFillEvent;
import static org.mockito.Mockito.*;

/** Real BlockState.useItemOn, CauldronInteractions, ItemUtils and Inventory.
 * The isolated level supplies the fluid above and accepts the requested
 * Bukkit state change. Bucket events return their unmodified stacks. */
public final class CauldronTrace {
    private static final BlockPos POS = new BlockPos(-17, 65, 47);
    private static final BlockHitResult HIT = new BlockHitResult(Vec3.atCenterOf(POS), Direction.UP, POS, false);
    private final ServerLevel level = mock(ServerLevel.class);
    private final Player player = mock(Player.class);
    private final Inventory inventory = new Inventory(player, new EntityEquipment());
    private final DataOutputStream out;
    private final RegistryFriendlyByteBuf patch;
    private boolean creative;
    private BlockState block, above;
    private ChangeReason reason;
    private int sound;
    private ItemStack drop;

    private int slot(InteractionHand hand) {
        return hand == InteractionHand.MAIN_HAND ? inventory.getSelectedSlot() : Inventory.SLOT_OFFHAND;
    }

    private CauldronTrace(DataOutputStream out, RegistryFriendlyByteBuf patch) {
        this.out = out;
        this.patch = patch;
        inventory.setSelectedSlot(4);
        when(level.getFluidState(POS.above())).thenAnswer(c -> above.getFluidState());
        doAnswer(c -> {
            if (sound != -1) throw new AssertionError("multiple sounds");
            sound = BuiltInRegistries.SOUND_EVENT.getId(c.<SoundEvent>getArgument(2));
            return null;
        }).when(level).playSound(isNull(), eq(POS), any(SoundEvent.class), eq(SoundSource.BLOCKS), eq(1.0F), eq(1.0F));
        when(player.hasInfiniteMaterials()).thenAnswer(c -> creative);
        when(player.getInventory()).thenReturn(inventory);
        doAnswer(c -> {
            inventory.setItem(slot(c.getArgument(0)), c.getArgument(1));
            return null;
        }).when(player).setItemInHand(any(), any());
        doAnswer(c -> {
            if (!drop.isEmpty()) throw new AssertionError("multiple drops");
            drop = c.<ItemStack>getArgument(0).copy();
            return null;
        }).when(player).drop(any(), eq(false), eq(Prediction.PREDICTED));
    }

    private void stack(ItemStack item) throws IOException {
        if (item.isEmpty()) {
            out.writeInt(-1);
            return;
        }
        out.writeInt(BuiltInRegistries.ITEM.getId(item.getItem()));
        out.writeInt(item.getCount());
        DataComponentPatch.DELIMITED_STREAM_CODEC.encode(patch, item.getComponentsPatch());
        out.writeInt(patch.readableBytes());
        patch.readBytes(out, patch.readableBytes());
        patch.clear();
    }

    private void inventory() throws IOException {
        for (int i = 0; i <= Inventory.SLOT_OFFHAND; ++i) stack(inventory.getItem(i));
    }

    private void trace(BlockState initial, BlockState cover, ItemStack input, int mode) throws IOException {
        block = initial;
        above = cover;
        reason = null;
        sound = -1;
        drop = ItemStack.EMPTY;
        creative = mode >= 3;
        var hand = mode % 2 == 0 ? InteractionHand.MAIN_HAND : InteractionHand.OFF_HAND;
        inventory.clearContent();
        if (mode == 2 || mode == 5) {
            for (int i = 0; i < 36; ++i) inventory.setItem(i, new ItemStack(Items.STONE, 64));
        } else if (mode == 4) {
            int slot = 9;
            for (var item : List.of(Items.BUCKET, Items.WATER_BUCKET, Items.LAVA_BUCKET,
                    Items.POWDER_SNOW_BUCKET, Items.GLASS_BOTTLE)) inventory.setItem(slot++, new ItemStack(item));
            inventory.setItem(slot, PotionContents.createItemStack(Items.POTION, Potions.WATER));
            // Washing a box bypasses ItemUtils' normal creative duplicate limit.
            if (input.getItem() instanceof BlockItem block && block.getBlock() instanceof ShulkerBoxBlock) {
                inventory.setItem(slot + 1, input.transmuteCopy(Blocks.SHULKER_BOX, 1));
            }
        }
        var layers = input.getOrDefault(DataComponents.BANNER_PATTERNS, BannerPatternLayers.EMPTY);
        boolean patterned = !layers.layers().isEmpty();
        if (patterned && (mode == 1 || mode == 4)) {
            // Mix the unwashed design with a nearly full stack of the
            // matching result, including in creative with a duplicate.
            var washed = input.copyWithCount(15);
            washed.set(DataComponents.BANNER_PATTERNS, layers.removeLast());
            inventory.setItem(0, input.copyWithCount(5));
            inventory.setItem(15, washed);
        }
        boolean single = mode == 0 || (mode == 3 && patterned);
        ItemStack held = input.copyWithCount(single ? 1 : Math.min(input.getMaxStackSize(), 3));
        inventory.setItem(slot(hand), held);
        out.writeInt(Block.BLOCK_STATE_REGISTRY.getId(initial));
        out.writeInt(Block.BLOCK_STATE_REGISTRY.getId(cover));
        out.writeBoolean(creative);
        out.writeInt(inventory.getSelectedSlot());
        out.writeInt(slot(hand));
        inventory();
        InteractionResult result = initial.useItemOn(held, level, player, hand, HIT);
        if (result == InteractionResult.TRY_WITH_EMPTY_HAND) out.writeUTF("PASS");
        else if (result == InteractionResult.CONSUME) out.writeUTF("CONSUME");
        else if (result == InteractionResult.SUCCESS && reason != null) out.writeUTF(reason.name());
        else throw new AssertionError(result);
        out.writeInt(sound);
        out.writeInt(Block.BLOCK_STATE_REGISTRY.getId(block));
        inventory();
        stack(drop);
        clearInvocations(level, player);
    }

    private void run() throws IOException {
        var states = List.of(Blocks.CAULDRON, Blocks.WATER_CAULDRON, Blocks.LAVA_CAULDRON, Blocks.POWDER_SNOW_CAULDRON)
            .stream().flatMap(b -> b.getStateDefinition().getPossibleStates().stream()).toList();
        var covers = List.of(
            Blocks.AIR.defaultBlockState(), Blocks.WATER.defaultBlockState(),
            Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, 5),
            Blocks.OAK_SLAB.defaultBlockState().setValue(BlockStateProperties.WATERLOGGED, true),
            Blocks.LAVA.defaultBlockState());
        var items = List.of(new ItemStack(Items.BUCKET), new ItemStack(Items.WATER_BUCKET),
            new ItemStack(Items.LAVA_BUCKET), new ItemStack(Items.POWDER_SNOW_BUCKET),
            new ItemStack(Items.GLASS_BOTTLE), PotionContents.createItemStack(Items.POTION, Potions.WATER),
            PotionContents.createItemStack(Items.POTION, Potions.AWKWARD),
            PotionContents.createItemStack(Items.SPLASH_POTION, Potions.WATER), new ItemStack(Items.POTION));
        var washes = new ArrayList<ItemStack>();
        for (var item : List.of(Items.LEATHER_HELMET, Items.LEATHER_CHESTPLATE, Items.LEATHER_LEGGINGS,
                Items.LEATHER_BOOTS, Items.LEATHER_HORSE_ARMOR, Items.WOLF_ARMOR, Items.DIAMOND_BOOTS)) {
            var armor = new ItemStack(item);
            armor.set(DataComponents.CUSTOM_NAME, Component.literal("Walker"));
            armor.set(DataComponents.DYED_COLOR, new DyedItemColor(0x124578));
            if (armor.isDamageableItem()) armor.setDamageValue(3);
            washes.add(armor);
        }
        Items.DYED_SHULKER_BOX.forEach(item -> {
            var box = new ItemStack(item);
            box.set(DataComponents.CUSTOM_NAME, Component.literal("Parcel"));
            washes.add(box);
        });
        washes.add(new ItemStack(Items.SHULKER_BOX));
        washes.add(new ItemStack(Items.LEATHER_HELMET));
        var patterns = patch.registryAccess().lookupOrThrow(Registries.BANNER_PATTERN);
        var design = new BannerPatternLayers.Builder()
            .add(patterns.getOrThrow(BannerPatterns.STRIPE_CENTER), DyeColor.LIGHT_BLUE);
        var single = design.build();
        var triple = design.add(patterns.getOrThrow(BannerPatterns.CROSS), DyeColor.BLACK)
            .add(patterns.getOrThrow(BannerPatterns.BORDER), DyeColor.ORANGE).build();
        Items.BANNER.forEach(item -> {
            for (var layers : List.of(single, triple)) {
                var banner = new ItemStack(item);
                banner.set(DataComponents.CUSTOM_NAME, Component.literal("Signal"));
                banner.set(DataComponents.BANNER_PATTERNS, layers);
                washes.add(banner);
            }
        });
        washes.add(new ItemStack(Items.BANNER.pick(DyeColor.WHITE)));
        try (var events = mockStatic(CraftEventFactory.class)) {
            events.when(() -> CraftEventFactory.handleCauldronLevelChangeEvent(
                eq(level), eq(POS), any(), eq(player), any())).thenAnswer(c -> {
                    if (reason != null) throw new AssertionError("multiple state changes");
                    block = c.getArgument(2);
                    reason = c.getArgument(4);
                    return true;
                });
            events.when(() -> CraftEventFactory.callPlayerBucketFillEvent(
                eq(level), eq(player), eq(POS), eq(POS), eq(Direction.UP), any(), any(), any())).thenAnswer(c -> {
                    var event = mock(PlayerBucketFillEvent.class);
                    var output = new ItemStack(c.<Item>getArgument(6));
                    when(event.getItemStack()).thenReturn(CraftItemStack.asBukkitMirror(output));
                    return event;
                });
            events.when(() -> CraftEventFactory.callPlayerBucketEmptyEvent(
                eq(level), eq(player), eq(POS), eq(POS), eq(Direction.UP), any(), any())).thenAnswer(c -> {
                    var event = mock(PlayerBucketEmptyEvent.class);
                    when(event.getItemStack()).thenReturn(CraftItemStack.asBukkitMirror(new ItemStack(Items.BUCKET)));
                    return event;
                });
            out.writeInt(states.size() * (covers.size() * items.size() + washes.size()) * 6);
            for (var state : states) for (var cover : covers) for (var input : items)
                for (int mode = 0; mode < 6; ++mode) trace(state, cover, input, mode);
            // Washing does not consult the fluid overhead.
            for (var state : states) for (var input : washes)
                for (int mode = 0; mode < 6; ++mode) trace(state, Blocks.AIR.defaultBlockState(), input, mode);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        var patch = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        try (var server = mockStatic(MinecraftServer.class);
             var out = new DataOutputStream(new BufferedOutputStream(Files.newOutputStream(Path.of(args[0]))))) {
            server.when(MinecraftServer::getServer).thenReturn(instance);
            new CauldronTrace(out, patch).run();
        } finally {
            patch.release();
        }
    }
}
