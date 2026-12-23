import java.nio.ByteBuffer;
import java.util.List;
import java.util.Set;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.MappedRegistry;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentMap;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.PalettedContainerFactory;

import static org.mockito.Mockito.*;

final class LoadedChunkProbe {
    private LoadedChunkProbe() {}

    public static void main(String[] args) {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var vanilla = VanillaRegistries.createWorldLookup().lookupOrThrow(Registries.BIOME);
        var biomes = new MappedRegistry<Biome>(Registries.BIOME, com.mojang.serialization.Lifecycle.stable());
        Registry.register(biomes, Biomes.PLAINS, vanilla.getOrThrow(Biomes.PLAINS).value());
        Registry.register(biomes, Biomes.DESERT, vanilla.getOrThrow(Biomes.DESERT).value());
        var registries = new RegistryAccess.ImmutableRegistryAccess(List.of(biomes, BuiltInRegistries.ITEM)).freeze();
        var desert = biomes.getOrThrow(Biomes.DESERT);
        var level = mock(ServerLevel.class);
        when(level.getMinY()).thenReturn(-16);
        when(level.getMaxY()).thenReturn(15);
        when(level.getMinSectionY()).thenReturn(-1);
        when(level.getSectionsCount()).thenReturn(2);
        when(level.getHeight()).thenReturn(32);
        when(level.hasChunk(-2, 3)).thenReturn(true);
        when(level.registryAccess()).thenReturn(registries);
        when(level.palettedContainerFactory()).thenReturn(PalettedContainerFactory.create(registries));
        when(level.getNoiseBiome(-7, -4, 14)).thenReturn(desert);

        int blockBytes = 32 * 256 * Integer.BYTES;
        var data = ByteBuffer.allocate(blockBytes + 2 * 64 * Integer.BYTES);
        int chestIndex = ((-11 + 16) << 8) | (8 << 4) | 4;
        var state = Blocks.CHEST.defaultBlockState();
        data.putInt(chestIndex * Integer.BYTES, Block.getId(state));
        data.putInt(blockBytes + ((1 << 4) | (2 << 2) | 1) * Integer.BYTES, biomes.getId(desert.value()));
        var pos = new BlockPos(-28, -11, 56);
        var real = new ChestBlockEntity(pos, state);
        // The standalone bootstrap has no world reload to bind item defaults.
        Items.DIAMOND.builtInRegistryHolder().bindComponents(
            DataComponentMap.builder().set(DataComponents.MAX_STACK_SIZE, 64).build());
        real.setItem(2, new ItemStack(Items.DIAMOND, 7));
        var nbt = real.saveWithFullMetadata(registries);
        when(level.getBlockEntity(pos)).thenAnswer(call -> CraftHandles.blockEntity(level, pos, state, (at, block) -> nbt));
        var chunk = CraftHandles.loadedChunk(level, -2, 3, includeBiomes -> {
            var copy = data.duplicate();
            if (!includeBiomes) copy.limit(blockBytes);
            return copy;
        });
        var sections = chunk.getSections();
        check(sections.length == 2 && sections[1].hasOnlyAir(), "section count and emptiness");
        check(chunk.getSectionIndex(-11) == 0 && chunk.getSection(0).getBlockState(4, 5, 8) == state,
            "section block coordinates");
        check(sections[0].getNoiseBiome(1, 1, 2) == desert && chunk.getNoiseBiome(1, -20, 2) == desert,
            "section and chunk noise biomes");
        check(chunk.getBlockEntitiesPos().equals(Set.of(pos)), "block entity positions");
        var tile = (ChestBlockEntity) chunk.getBlockEntity(pos, LevelChunk.EntityCreationType.CHECK);
        check(tile.getLevel() == level && tile.getItem(2).is(Items.DIAMOND) && tile.getItem(2).getCount() == 7,
            "block entity inventory and level");
        check(chunk.blockEntities.get(pos) instanceof ChestBlockEntity && chunk.getBlockEntitiesCount() == 1,
            "Canvas block entity map");
        var saved = chunk.getBlockEntityNbtForSaving(pos, registries);
        saved.remove("keepPacked");
        check(nbt.equals(saved), "block entity save data");
        data.putInt(chestIndex * Integer.BYTES, Block.getId(Blocks.AIR.defaultBlockState()));
        doReturn(null).when(level).getBlockEntity(pos);
        check(chunk.getSection(0).hasOnlyAir() && chunk.getBlockEntities().isEmpty(), "live view after removal");
        check(CraftHandles.loadedChunk(level, -1, 3, ignored -> data) == null, "unloaded column");
        Bootstrap.realStdoutPrintln("LoadedChunkProbe passed");
    }

    private static void check(boolean result, String message) {
        if (!result) throw new AssertionError(message);
    }
}
