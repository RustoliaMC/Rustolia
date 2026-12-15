import java.lang.reflect.Proxy;
import java.nio.file.Path;
import java.util.*;
import java.util.zip.CRC32;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.*;
import net.minecraft.resources.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.*;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.placement.FeaturePlacer;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.placement.*;
import net.minecraft.world.level.levelgen.structure.pieces.*;
import net.minecraft.world.level.levelgen.structure.structures.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;

public final class CityDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup)->{
            var ids=new LinkedHashSet<Identifier>();
            for (String name:List.of("base_floor","base_roof","bridge_end","bridge_gentle_stairs",
                    "bridge_piece","bridge_steep_stairs","fat_tower_base","fat_tower_middle","fat_tower_top",
                    "second_floor_1","second_floor_2","second_roof","ship","third_floor_1","third_floor_2",
                    "third_roof","tower_base","tower_piece","tower_top"))
                ids.add(Identifier.withDefaultNamespace("end_city/"+name));
            var root=new CompoundTag();
            var solid=new ArrayList<Integer>();
            for (var state:Block.BLOCK_STATE_REGISTRY) if (state.isSolid()) solid.add(Block.getId(state));
            root.putIntArray("solid",solid.stream().mapToInt(Integer::intValue).toArray());
            TemplateDump.write(Path.of(args[0]),"RCIT",manager,lookup,root,ids);
            if (args.length>1) trace(manager,lookup,args[1].equals("populate"));
        });
    }

    private static void trace(StructureTemplateManager manager,RegistryAccess lookup,boolean populate) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.END);
        var source=TheEndBiomeSource.create(lookup.lookupOrThrow(Registries.BIOME));
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        var holder=structures.getOrThrow(BuiltinStructures.END_CITY);
        var structure=holder.value();
        var placement=(RandomSpreadStructurePlacement)lookup.lookupOrThrow(Registries.STRUCTURE_SET)
            .getOrThrow(BuiltinStructureSets.END_CITIES).value().placement();
        int index=0;
        for (var s:structures){
            if (s==structure) break;
            if (s.step()==structure.step()) index++;
        }
        for(long seed:new long[]{0,-123456789,Long.MAX_VALUE}){
            var random=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
            var sampler=random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
            if (populate) {
                var biomes=new BiomeManager(source.createResolver(sampler),BiomeManager.obfuscateSeed(seed));
                var steps=FeatureSorter.buildFeaturesPerStep(List.copyOf(source.possibleBiomes()),
                    b -> b.value().getGenerationSettings().features(), true);
                int[][] targets=seed==0 ? new int[][]{{288,-256},{288,-257},{287,-256},{287,-257},{-98,-256},{-92,-256}}
                    : seed<0 ? new int[][]{{-236,-257}} : new int[][]{{65,-195}};
                for (int[] target:targets) {
                    var destination=new ChunkPos(target[0],target[1]);
                    var world=new CityPatch(destination,seed,lookup,settings.value(),random);
                    var pieces=new ArrayList<CityPiece>();
                    // These windows each contain one start. Find it from the spread grid,
                    // independently of Rust's template selection and region references.
                    int starts=0;
                    for(int x=target[0]-9;x<=target[0]+9;x++) for(int z=target[1]-9;z<=target[1]+9;z++) {
                        var origin=new ChunkPos(x,z);
                        if (!origin.equals(placement.getPotentialStructureChunk(seed,x,z))) continue;
                        var start=structure.generate(holder,Level.END,lookup,generator,source,sampler,random,
                                manager,seed,origin,0,LevelHeightAccessor.create(0,256),structure.biomes()::contains);
                        if (!start.isValid() || !start.getBoundingBox().intersects(destination.getMinBlockX()-16,
                            destination.getMinBlockZ()-16,destination.getMaxBlockX()+16,destination.getMaxBlockZ()+16)) continue;
                        starts++;
                        for (var piece:start.getPieces()) pieces.add(new CityPiece(manager,piece.createTag(ctx),world));
                    }
                    if (starts!=1) throw new AssertionError(starts);
                    for (int z=target[1]-1;z<=target[1]+1;z++) for (int x=target[0]-1;x<=target[0]+1;x++) {
                        var chunk=new ChunkPos(x,z);
                        var area=new BoundingBox(chunk.getMinBlockX(),1,chunk.getMinBlockZ(),chunk.getMaxBlockX(),255,chunk.getMaxBlockZ());
                        var view=world.populatedAccess(biomes,chunk);
                        var placer=new FeaturePlacer(view,generator);
                        var draws=new WorldgenRandom(new XoroshiroRandomSource(0));
                        long decoration=draws.setDecorationSeed(seed,x<<4,z<<4);
                        for(int step=0;step<steps.size();step++) {
                            if(step==structure.step().ordinal()) {
                                draws.setFeatureSeed(decoration,index,step);
                                for(var piece:pieces) if (piece.getBoundingBox().intersects(area))
                                    piece.postProcess(view,null,generator,draws,area,chunk,BlockPos.ZERO);
                            }
                            var features=steps.get(step).features();
                            for(int i=0;i<features.size();i++) {
                                draws.setFeatureSeed(decoration,i,step);
                                placer.placeWithBiomeCheck(features.get(i),draws,chunk.getWorldPosition());
                            }
                        }
                    }
                    Bootstrap.realStdoutPrintln("POPULATED "+seed+" "+destination.x()+" "+destination.z()+" "+world.checksum(destination));
                }
                continue;
            }
            // The spread grid includes both terrain and biome rejections.
            for (int x=-14; x<=14; x++) {
                var origin=placement.getPotentialStructureChunk(seed,x*20,-280);
                var start=structure.generate(holder,Level.END,lookup,generator,source,sampler,random,
                        manager,seed,origin,0,LevelHeightAccessor.create(0,256),structure.biomes()::contains);
                Bootstrap.realStdoutPrintln("SITE "+seed+" "+origin.x()+" "+origin.z()+" "+
                    (start.isValid()?TemplateDump.nbt(start.createTag(ctx,origin)):"-"));
            }
            var samples=seed==0 ? new int[][]{{-96,-254},{287,-257},{-94,-276}}
                : seed<0 ? new int[][]{{81,-255},{-239,-256}} : new int[][]{{86,-259},{63,-195}};
            for (var row:samples) {
                var origin=new ChunkPos(row[0],row[1]);
                if (!origin.equals(placement.getPotentialStructureChunk(seed,row[0],row[1])))
                    throw new AssertionError("not a candidate");
                var start=structure.generate(holder,Level.END,lookup,generator,source,sampler,random,
                        manager,seed,origin,0,LevelHeightAccessor.create(0,256),structure.biomes()::contains);
                if (!start.isValid()) throw new AssertionError(origin);
                var level=new CityPatch(origin,seed,lookup,settings.value(),random);
                var pieces=new ArrayList<CityPiece>();
                for (var piece:start.getPieces()) pieces.add(new CityPiece(manager,piece.createTag(ctx),level));
                Bootstrap.realStdoutPrintln("CITY "+seed+" "+origin.x()+" "+origin.z()+" "+
                    TemplateDump.nbt(start.createTag(ctx,origin)));
                var box=start.getBoundingBox();
                var counts=new LinkedHashMap<ChunkPos,Integer>();
                for(int z=box.minZ()>>4;z<=box.maxZ()>>4;z++) for(int x=box.minX()>>4;x<=box.maxX()>>4;x++) {
                    if(Math.abs(x-origin.x())>8 || Math.abs(z-origin.z())>8) continue;
                    var chunk=new ChunkPos(x,z);
                    var area=new BoundingBox(chunk.getMinBlockX(),1,chunk.getMinBlockZ(),chunk.getMaxBlockX(),255,chunk.getMaxBlockZ());
                    var view=level.access(random,chunk);
                    var draws=new WorldgenRandom(new XoroshiroRandomSource(0));
                    long decoration=draws.setDecorationSeed(seed,x<<4,z<<4);
                    draws.setFeatureSeed(decoration,index,structure.step().ordinal());
                    for (var piece:pieces) {
                        if (piece.getBoundingBox().intersects(area)) piece.postProcess(view,null,generator,draws,area,chunk,BlockPos.ZERO);
                    }
                    counts.put(chunk,draws.getCount());
                }
                for (var chunk:counts.keySet()) {
                    var entities=new StringJoiner(" ");
                    for (var e:level.entities.entrySet()) if (new ChunkPos(e.getKey().getX()>>4,e.getKey().getZ()>>4).equals(chunk))
                        entities.add(TemplateDump.nbt(e.getValue().saveWithFullMetadata(lookup)));
                    var spawns=new StringJoiner(" ");
                    for (var e:level.spawns.entrySet()) if (new ChunkPos(e.getKey().getX()>>4,e.getKey().getZ()>>4).equals(chunk))
                        spawns.add(TemplateDump.nbt(e.getValue()));
                    Bootstrap.realStdoutPrintln("SLICE "+chunk.x()+" "+chunk.z()+" "+counts.get(chunk)+" "+level.checksum(chunk));
                    Bootstrap.realStdoutPrintln("ENTITIES "+entities);
                    Bootstrap.realStdoutPrintln("SPAWNS "+spawns);
                }
            }
        }
    }

    // Keep the original template processors, shape updates and chest code.
    // Record entity requests where placement would need a live level.
    private static final class CityPiece extends EndCityPieces.EndCityPiece {
        final CityPatch patch;
        CityPiece(StructureTemplateManager manager,CompoundTag tag,CityPatch patch){
            super(manager,tag);
            this.patch=patch;
        }
        @Override protected void handleDataMarker(String marker,BlockPos pos,ServerLevelAccessor level,
                RandomSource random,BoundingBox box) {
            if (marker.startsWith("Chest")) {
                super.handleDataMarker(marker,pos,level,random,box);
            } else if (box.isInside(pos) && Level.isInSpawnableBounds(pos)) {
                var request=new CompoundTag();
                if (marker.startsWith("Sentry")) request.putString("id","minecraft:shulker");
                else if (marker.startsWith("Elytra")) {
                    request.putString("id","minecraft:item_frame");
                    request.putString("facing",placeSettings().getRotation().rotate(Direction.SOUTH).getSerializedName());
                    request.putString("item","minecraft:elytra");
                } else throw new AssertionError(marker);
                request.putIntArray("block",new int[]{pos.getX(),pos.getY(),pos.getZ()});
                patch.spawns.put(pos.immutable(),request);
            }
        }
    }

    private static final class CityPatch extends TemplateDump.Patch {
        final RandomState random;
        final NoiseGeneratorSettings settings;
        final Aquifer.FluidPicker picker;
        final Map<ChunkPos,BlockState[]> terrain=new HashMap<>();
        CityPatch(ChunkPos origin,long seed,RegistryAccess lookup,NoiseGeneratorSettings settings,RandomState random) throws Exception {
            super(origin,seed,0,lookup);
            this.settings=settings;
            this.random=random;
            var method=NoiseBasedChunkGenerator.class.getDeclaredMethod("createFluidPicker",NoiseGeneratorSettings.class);
            method.setAccessible(true);
            picker=(Aquifer.FluidPicker)method.invoke(null,settings);
        }
        BlockState[] base(ChunkPos chunk) {
            int x=chunk.getMinBlockX(), z=chunk.getMinBlockZ();
            var volume=new DensityVolume(16,128,16,x,0,z);
            var result=new BlockState[16*16*128];
            try (var noise=new NoiseChunk(random,null,settings,picker,Blender.empty(),volume);
                 var data=noise.cachingSamplers().get(settings.noiseRouter().finalDensity()).sampleVolume(volume)) {
                var aquifer=noise.aquifer();
                for(int dz=0;dz<16;dz++) for(int dx=0;dx<16;dx++) for(int y=127;y>=0;y--){
                    var state=aquifer.computeSubstance(x+dx,y,z+dz,data.get(volume.indexUnchecked(dx,y,dz)));
                    result[(dz*16+dx)*128+y]=state==null?settings.defaultBlock():state;
                }
            }
            return result;
        }
        @Override BlockState get(BlockPos p){
            var placed=cells.get(p);
            if(placed!=null) return placed;
            if(p.getY()<0 || p.getY()>=128) return Blocks.AIR.defaultBlockState();
            var column=terrain.computeIfAbsent(new ChunkPos(p.getX()>>4,p.getZ()>>4),this::base);
            return column[((p.getZ()&15)*16+(p.getX()&15))*128+p.getY()];
        }
        WorldGenLevel populatedAccess(BiomeManager biomes,ChunkPos chunk) {
            var view=access(random,chunk);
            return (WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class},(proxy,method,args)->switch(method.getName()) {
                    case "getBiome" -> biomes.getBiome((BlockPos)args[0]);
                    // WorldGenerationContext accepts a null level for placements
                    // that do not need Paper's flat bedrock configuration.
                    case "getLevel" -> null;
                    case "getMinY" -> 0;
                    case "getMaxY" -> 255;
                    case "getSeaLevel" -> 0;
                    case "getHeight" -> args==null?256:Math.max(0,(int)method.invoke(view,args));
                    case "ensureCanWrite" -> true;
                    default -> method.invoke(view,args);
                });
        }
        @Override long checksum(ChunkPos chunk) {
            var crc=new CRC32();
            var pos=new BlockPos.MutableBlockPos();
            for(int z=0;z<16;z++) for(int x=0;x<16;x++) for(int y=0;y<256;y++) {
                int id=Block.getId(get(pos.set(chunk.getMinBlockX()+x,y,chunk.getMinBlockZ()+z)));
                for(int shift=0;shift<32;shift+=8) crc.update(id>>>shift);
            }
            return crc.getValue();
        }
    }
}
