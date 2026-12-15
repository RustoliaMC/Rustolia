import java.nio.file.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.nbt.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.DirectoryLock;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.storage.*;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.storage.*;

public final class SaveFixture {
    static final ChunkPos POS = new ChunkPos(2,2);

    static void create(Path root) throws Exception {
        var data = NbtUtils.addCurrentDataVersion(new CompoundTag());
        PrimaryLevelData.writeVersionTag(data);
        data.putInt("version", WorldData.ANVIL_VERSION_ID);
        data.putString("LevelName", "Copied save fixture");
        data.putInt("GameType", 1);
        data.putBoolean("initialized", true);
        data.store("spawn", LevelData.RespawnData.CODEC,
            LevelData.RespawnData.of(Level.OVERWORLD,new BlockPos(40,64,40),0,0));
        var level=new CompoundTag();
        level.put("Data",data);
        NbtIo.writeCompressed(level,root.resolve("level.dat"));
        var sections=new ListTag();
        var strategy=Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY);
        var air=Blocks.AIR.defaultBlockState();
        var codec=PalettedContainer.codecRW(BlockState.CODEC,strategy,air,null);
        for(int y=-4;y<20;y++) {
            var blocks=new PalettedContainer<>(y<=3?Blocks.STONE.defaultBlockState():air,strategy,null);
            if(y==3) {
                for(int z=0;z<16;z++) for(int x=0;x<16;x++) blocks.set(x,15,z,Blocks.GRASS_BLOCK.defaultBlockState());
            }
            if(y==4) blocks.set(13,0,13,Blocks.CHEST.defaultBlockState());
            var section=new CompoundTag();
            section.putByte("Y",(byte)y);
            section.put("block_states",codec.encodeStart(NbtOps.INSTANCE,blocks).getOrThrow());
            var biomes=new CompoundTag();
            var palette=new ListTag();
            palette.add(StringTag.valueOf("minecraft:plains"));
            biomes.put("palette",palette);
            section.put("biomes",biomes);
            sections.add(section);
        }
        var tag=NbtUtils.addCurrentDataVersion(new CompoundTag());
        tag.putInt("xPos",2);
        tag.putInt("zPos",2);
        tag.putInt("yPos",-4);
        tag.putString("Status","minecraft:full");
        tag.put("sections",sections);
        var chest=new CompoundTag();
        chest.putString("id","minecraft:chest");
        chest.putInt("x",45); chest.putInt("y",64); chest.putInt("z",45);
        chest.putString("test:private","retained");
        var blockEntities=new ListTag();
        blockEntities.add(chest);
        tag.put("block_entities",blockEntities);
        tag.putString("custom:chunk","preserved");
        try(var region=region(root); var output=region.getChunkDataOutputStream(POS)) {
            NbtIo.write(tag,output);
        }
    }

    static RegionFile region(Path root) throws Exception {
        Path dir=DimensionType.getStorageFolder(Level.OVERWORLD,root).resolve("region");
        Files.createDirectories(dir);
        return new RegionFile(new RegionStorageInfo("copy",Level.OVERWORLD,"chunk"),
            dir.resolve("r.0.0.mca"),dir,RegionFileVersion.fromId(1),false);
    }

    static void verify(Path root) throws Exception {
        try(var region=region(root); var input=region.getChunkDataInputStream(POS)) {
            var tag=NbtIo.read(input);
            var codec=PalettedContainer.codecRW(BlockState.CODEC,Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),Blocks.AIR.defaultBlockState(),null);
            if(!tag.getStringOr("custom:chunk","").equals("preserved")) throw new AssertionError("custom field");
            var chest=(CompoundTag)tag.getListOrEmpty("block_entities").get(0);
            if(!chest.getStringOr("test:private","").equals("retained")) throw new AssertionError("chest field");
            int checked=0;
            for(var raw:tag.getListOrEmpty("sections")) {
                var section=(CompoundTag)raw;
                int y=section.getByteOr("Y",(byte)0);
                if(y!=3 && y!=4) continue;
                var blocks=codec.parse(NbtOps.INSTANCE,section.get("block_states")).getOrThrow();
                if(y==3 && !blocks.get(10,15,8).isAir()) throw new AssertionError("break");
                if(y==4 && (!blocks.get(10,0,9).is(Blocks.STONE) || !blocks.get(13,0,13).is(Blocks.CHEST))) throw new AssertionError("placement");
                ++checked;
            }
            if(checked!=2) throw new AssertionError("section count");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path root=Path.of(args[0]);
        try(var lock=DirectoryLock.create(root)) {
            if(args[1].equals("create")) create(root);
            else verify(root);
        }
        Bootstrap.realStdoutPrintln("TRACE save " + args[1]);
    }
}
