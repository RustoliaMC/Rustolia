import java.nio.file.Path;
import java.util.*;
import java.util.zip.CRC32;
import it.unimi.dsi.fastutil.longs.LongOpenHashSet;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.*;
import net.minecraft.resources.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.*;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.pieces.*;
import net.minecraft.world.level.levelgen.structure.structures.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;

public final class FossilDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup)->{
            var ids=new LinkedHashSet<Identifier>();
            var root=new CompoundTag();
            var list=new ListTag();
            for (var id:(Identifier[])TemplateDump.field(NetherFossilPieces.class,"FOSSILS")) {
                list.add(StringTag.valueOf(id.toString()));
                ids.add(id);
            }
            root.put("fossils",list);
            int[] ghasts=new int[4];
            for (var rotation:Rotation.values())
                ghasts[rotation.ordinal()]=Block.getId(Blocks.DRIED_GHAST.defaultBlockState().rotate(rotation));
            root.putIntArray("ghasts",ghasts);
            TemplateDump.write(Path.of(args[0]),"RFOS",manager,lookup,root,ids);
            if (args.length>1) trace(manager,lookup);
        });
    }

    private record Sample(long seed,int x,int z) {}

    private static void trace(StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.NETHER);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.NETHER,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        var holder=structures.getOrThrow(BuiltinStructures.NETHER_FOSSIL);
        var structure=holder.value();
        int index=0;
        for (var s:structures){
            if (s==structure) break;
            if (s.step()==structure.step()) index++;
        }
        var samples=new Sample[]{
            new Sample(0L,-136,-256),
            new Sample(0L,-124,-256),
            new Sample(0L,-42,-256),
            new Sample(0L,-8,-256),
            new Sample(0L,-112,-252),
            new Sample(-123456789L,-166,-256),
            new Sample(-123456789L,-164,-256),
            new Sample(-123456789L,-54,-256),
            new Sample(-123456789L,158,-256),
            new Sample(-123456789L,-154,-254),
            new Sample(Long.MAX_VALUE,-126,-256),
            new Sample(Long.MAX_VALUE,-90,-256),
            new Sample(Long.MAX_VALUE,-48,-256),
            new Sample(Long.MAX_VALUE,-24,-256),
        };
        long seed=1;
        RandomState random=null;
        for (var sample:samples){
            if (sample.seed!=seed){
                seed=sample.seed;
                random=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
                var sampler=random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
                // Grid candidates, including sites rejected by the noise floor and biome.
                for (int x=-256;x<0;x+=2) {
                    var pos=new ChunkPos(x,-256);
                    var probe=structure.generate(holder,Level.NETHER,lookup,generator,source,sampler,random,
                        manager,seed,pos,0,LevelHeightAccessor.create(0,256),structure.biomes()::contains);
                    Bootstrap.realStdoutPrintln("FLOOR "+seed+" "+x+" -256 "+
                        (probe.isValid()?TemplateDump.nbt(probe.createTag(ctx,pos)):"-"));
                }
            }
            var origin=new ChunkPos(sample.x,sample.z);
            var sampler=random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
            var start=structure.generate(holder,Level.NETHER,lookup,generator,source,sampler,random,
                manager,seed,origin,0,LevelHeightAccessor.create(0,256),structure.biomes()::contains);
            if (!start.isValid()) throw new AssertionError("invalid "+origin);
            var box=start.getPieces().getFirst().getBoundingBox();
            var beard=new Beardifier(List.of(new Beardifier.Rigid(box,structure.terrainAdaptation(),0)),List.of(),box.inflatedBy(24));
            compareNoise("BEARD",settings.value(),random,origin,beard,seed);

            // Match createReferences and StructureManager's LongSet traversal.
            for (var chunk:List.of(origin,new ChunkPos(origin.x()-1,origin.z()),new ChunkPos(origin.x()+1,origin.z()+1))) {
                var references = new LongOpenHashSet();
                var pieces = new HashMap<Long,Beardifier.Rigid>();
                for (int x=chunk.x()-2;x<=chunk.x()+2;x++) for (int z=chunk.z()-2;z<=chunk.z()+2;z++) {
                    // The Nether fossil spread is 2 with separation 1.
                    if ((x&1)!=0 || (z&1)!=0) continue;
                    var pos=new ChunkPos(x,z);
                    var candidate=structure.generate(holder,Level.NETHER,lookup,generator,source,sampler,random,
                        manager,seed,pos,0,LevelHeightAccessor.create(0,256),structure.biomes()::contains);
                    if (!candidate.isValid() || !candidate.getBoundingBox().intersects(chunk.getMinBlockX(),chunk.getMinBlockZ(),
                            chunk.getMaxBlockX(),chunk.getMaxBlockZ())) continue;
                    var piece=candidate.getPieces().getFirst();
                    references.add(ChunkPos.pack(x,z));
                    pieces.put(ChunkPos.pack(x,z),new Beardifier.Rigid(piece.getBoundingBox(),structure.terrainAdaptation(),0));
                }
                var row=new StringBuilder("NEAR "+seed+" "+chunk.x()+" "+chunk.z());
                var rigids=new ArrayList<Beardifier.Rigid>();
                for (long key:references){
                    row.append(" ").append(key);
                    rigids.add(pieces.get(key));
                }
                Bootstrap.realStdoutPrintln(row.toString());
                var bounds=new BoundingBox(chunk.getMinBlockX(),0,chunk.getMinBlockZ(),chunk.getMaxBlockX(),127,chunk.getMaxBlockZ());
                compareNoise("COMBINED",settings.value(),random,chunk,new Beardifier(rigids,List.of(),bounds),seed);
            }
            for (int variant=3;variant<=4;variant++){
                var level=new FossilPatch(origin,seed,variant,lookup);
                Bootstrap.realStdoutPrintln("TEMPLATE 5 "+seed+" "+origin.x()+" "+origin.z()+" "
                    +variant+" "+TemplateDump.nbt(start.createTag(ctx,origin)));
                TemplateDump.place(start,origin,level,random,generator,ctx,structure.step().ordinal(),index);
            }
        }
    }

    private static void compareNoise(String key,NoiseGeneratorSettings settings,RandomState random,ChunkPos chunk,Beardifier beard,long seed) throws Exception {
        var picker=NoiseBasedChunkGenerator.class.getDeclaredMethod("createFluidPicker",NoiseGeneratorSettings.class);
        picker.setAccessible(true);
        var volume=new DensityVolume(16,128,16,chunk.getMinBlockX(),0,chunk.getMinBlockZ());
        var density=new CRC32();
        var adjustment=new CRC32();
        var blocks=new CRC32();
        try (var noise=new NoiseChunk(random,beard,settings,(Aquifer.FluidPicker)picker.invoke(null,settings),Blender.empty(),volume);
             var buffer=noise.cachingSamplers().get(settings.noiseRouter().finalDensity()).sampleVolume(volume)){
            for (int z=0;z<16;z++) for (int x=0;x<16;x++) for (int y=0;y<128;y++){
                int a=Float.floatToRawIntBits(beard.sampleValue(SamplerContext.EMPTY_UNCACHED,chunk.getMinBlockX()+x,y,chunk.getMinBlockZ()+z));
                int b=Float.floatToRawIntBits(buffer.get(volume.indexUnchecked(x,y,z)));
                var material=noise.aquifer().computeSubstance(chunk.getMinBlockX()+x,y,chunk.getMinBlockZ()+z,Float.intBitsToFloat(b));
                if (material==null) material=settings.defaultBlock();
                int c=Block.getId(material);
                for (int j=0;j<32;j+=8){adjustment.update(a>>>j);density.update(b>>>j);blocks.update(c>>>j);}
            }
        }
        Bootstrap.realStdoutPrintln(key+" "+seed+" "+chunk.x()+" "+chunk.z()+" "+adjustment.getValue()+" "+density.getValue()+" "+blocks.getValue());
    }

    private static final class FossilPatch extends TemplateDump.Patch {
        FossilPatch(ChunkPos origin,long seed,int variant,RegistryAccess lookup){super(origin,seed,variant,lookup);}
        @Override BlockState get(BlockPos p){
            return cells.getOrDefault(p,(variant==3?Blocks.AIR:Blocks.NETHERRACK).defaultBlockState());
        }
        @Override void extra(BoundingBox area){
            for (var e:cells.entrySet()) if (area.isInside(e.getKey()) && e.getValue().is(Blocks.DRIED_GHAST))
                Bootstrap.realStdoutPrintln("DRIED "+e.getKey()+" "+Block.getId(e.getValue()));
        }
    }
}
