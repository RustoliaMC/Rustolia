import java.nio.file.Path;
import java.util.*;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.*;
import net.minecraft.resources.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.pieces.*;
import net.minecraft.world.level.levelgen.structure.structures.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;
import net.minecraft.world.level.storage.loot.BuiltInLootTables;
import static org.mockito.Mockito.*;

public final class RuinDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup)->{
            export(Path.of(args[0]),manager,lookup);
            if (args.length>1) trace(manager,lookup);
        });
    }

    private static void export(Path path,StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var root=new CompoundTag();
        var ids=new TreeSet<Identifier>();
        for (var key:List.of("WARM_RUINS","RUINS_BRICK","RUINS_MOSSY","RUINS_CRACKED")) {
            for (var prefix:List.of("","BIG_")) {
                var list=new ListTag();
                for (var id:(Identifier[])TemplateDump.field(OceanRuinPieces.class,prefix+key)) {
                    list.add(StringTag.valueOf(id.toString()));
                    ids.add(id);
                }
                root.put(prefix+key,list);
            }
        }
        for (var key:List.of(BuiltinStructures.OCEAN_RUIN_COLD,BuiltinStructures.OCEAN_RUIN_WARM)){
            var structure=(OceanRuinStructure)lookup.lookupOrThrow(Registries.STRUCTURE).getOrThrow(key).value();
            root.putFloat(structure.biomeTemp.name()+"_large",structure.largeProbability);
            root.putFloat(structure.biomeTemp.name()+"_cluster",structure.clusterProbability);
        }
        TemplateDump.write(path,"RRUI",manager,lookup,root,ids);
    }

    private record Sample(long seed,int kind,int x,int z) {}
    private static void trace(StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.OVERWORLD);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        var samples=new Sample[]{
            new Sample(0L,3,-3834,-4094),
            new Sample(0L,4,-3813,-4092),
            new Sample(0L,4,-2532,-4089),
            new Sample(0L,3,-2432,-4097),
            new Sample(0L,3,-1317,-4097),
            new Sample(0L,3,-894,-4091),
            new Sample(0L,4,-772,-4097),
            new Sample(0L,3,391,-4100),
            new Sample(0L,4,443,-4098),
            new Sample(0L,4,823,-4096),
            new Sample(0L,4,1028,-4092),
            new Sample(0L,3,3963,-4078),
            new Sample(-123456789L,3,-3837,-4092),
            new Sample(-123456789L,3,-2489,-4093),
            new Sample(-123456789L,3,-1412,-4093),
            new Sample(-123456789L,3,-1200,-4100),
            new Sample(-123456789L,4,1302,-4095),
            new Sample(-123456789L,4,2464,-4097),
            new Sample(-123456789L,4,2800,-4100),
            new Sample(-123456789L,4,1444,-4071),
            new Sample(-123456789L,3,-2711,-3993),
            new Sample(-123456789L,4,-3818,-3189),
            new Sample(Long.MAX_VALUE,3,-3910,-4100),
            new Sample(Long.MAX_VALUE,3,-2877,-4090),
            new Sample(Long.MAX_VALUE,4,-2597,-4096),
            new Sample(Long.MAX_VALUE,3,-1055,-4099),
            new Sample(Long.MAX_VALUE,4,-389,-4098),
            new Sample(Long.MAX_VALUE,4,122,-4091),
            new Sample(Long.MAX_VALUE,3,1250,-4074),
            new Sample(Long.MAX_VALUE,4,1451,-4072),
            new Sample(Long.MAX_VALUE,3,3209,-3879),
            new Sample(Long.MAX_VALUE,4,1211,-3810),
        };
        var server=mock(ServerLevel.class);
        long seed=1;
        RandomState random=null;
        for (var sample:samples) {
            if (sample.seed!=seed) {
                seed=sample.seed;
                when(server.getSeed()).thenReturn(seed);
                random=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
            }
            var holder=structures.getOrThrow(sample.kind==3 ? BuiltinStructures.OCEAN_RUIN_COLD : BuiltinStructures.OCEAN_RUIN_WARM);
            var structure=(OceanRuinStructure)holder.value();
            int index=0;
            for (var s:structures) {
                if (s==structure) break;
                if (s.step()==structure.step()) index++;
            }
            var origin=new ChunkPos(sample.x,sample.z);
            var sampler=random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
            var initial=structure.generate(holder,Level.OVERWORLD,lookup,generator,source,sampler,random,
                manager,seed,origin,0,LevelHeightAccessor.create(-64,384),structure.biomes()::contains);
            if (!initial.isValid()) throw new AssertionError("invalid "+origin);
            for (int variant=0;variant<3;variant++) {
                var level=new RuinPatch(origin,seed,variant,lookup);
                level.server=server;
                var pieces=new ArrayList<StructurePiece>();
                for (var p:initial.getPieces()) pieces.add(new RuinPiece(
                    manager,(TemplateStructurePiece)p,p.createTag(ctx),structure.biomeTemp,level));
                var start=new StructureStart(structure,origin,0,new PiecesContainer(pieces));
                Bootstrap.realStdoutPrintln("TEMPLATE "+sample.kind+" "+seed+" "+origin.x()+" "
                    +origin.z()+" "+variant+" "+TemplateDump.nbt(initial.createTag(ctx,origin)));
                TemplateDump.place(start,origin,level,random,generator,ctx,structure.step().ordinal(),index);
            }
        }
    }

    // Only the live CraftChest and mob construction adapters are replaced.
    // Height, processors, terrain writes and shape updates run in Canvas.
    private static final class RuinPiece extends OceanRuinPieces.OceanRuinPiece {
        final RuinPatch patch;
        final boolean large;
        RuinPiece(StructureTemplateManager manager,TemplateStructurePiece p,CompoundTag t,OceanRuinStructure.Type type,RuinPatch patch){
            super(manager,Identifier.parse(t.getStringOr("Template","")),p.templatePosition(),p.getRotation(),
                t.getFloatOr("Integrity",0),type,t.getBooleanOr("IsLarge",false));
            this.large=t.getBooleanOr("IsLarge",false);
            this.patch=patch;
        }
        @Override protected void handleDataMarker(String marker,BlockPos pos,ServerLevelAccessor level,
                RandomSource random,BoundingBox box) {
            if (marker.equals("chest")) {
                var state=Blocks.CHEST.defaultBlockState().setValue(ChestBlock.WATERLOGGED,
                    level.getFluidState(pos).is(net.minecraft.tags.FluidTags.WATER));
                level.setBlock(pos,state,Block.UPDATE_CLIENTS);
                ((ChestBlockEntity)level.getBlockEntity(pos)).setLootTable(
                    large ? BuiltInLootTables.UNDERWATER_RUIN_BIG : BuiltInLootTables.UNDERWATER_RUIN_SMALL,random.nextLong());
            } else if (marker.equals("drowned")) {
                var request=new CompoundTag();
                request.putString("id","minecraft:drowned");
                request.putIntArray("block",new int[]{pos.getX(),pos.getY(),pos.getZ()});
                patch.spawns.put(pos.immutable(),request);
                level.setBlock(pos,(pos.getY()>level.getSeaLevel() ? Blocks.AIR : Blocks.WATER).defaultBlockState(),Block.UPDATE_CLIENTS);
            } else throw new AssertionError(marker);
        }
    }

    private static final class RuinPatch extends TemplateDump.Patch {
        record Tick(BlockPos pos,Block block,int delay) {}
        final Set<Tick> ticks=new LinkedHashSet<>();
        RuinPatch(ChunkPos origin,long seed,int variant,RegistryAccess lookup){
            super(origin,seed,variant,lookup);
        }
        @Override void scheduled(BlockPos p,Block b,int delay) {
            ticks.add(new Tick(p,b,delay));
        }
        @Override void extra(BoundingBox area) {
            var updates=new StringJoiner(" ");
            for (var t:ticks) if (area.isInside(t.pos)) {
                var p=t.pos;
                updates.add(p.getX()+","+p.getY()+","+p.getZ()+","+BuiltInRegistries.BLOCK.getKey(t.block)+","+t.delay);
            }
            Bootstrap.realStdoutPrintln("FALL "+updates);
        }
    }
}
