import io.papermc.paper.configuration.WorldConfiguration;
import java.util.*;
import java.io.*;
import java.lang.reflect.Proxy;
import java.util.function.Predicate;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.ticks.TickPriority;
import net.minecraft.nbt.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.*;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.blending.Blender;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.placement.RandomSpreadStructurePlacement;
import net.minecraft.world.level.levelgen.structure.pools.SinglePoolElement;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;
import net.minecraft.world.level.levelgen.structure.pieces.StructurePieceSerializationContext;
import static org.mockito.Mockito.*;

// Exercise the pinned ChunkGenerator's actual references, biome filling,
// terrain and feature passes against a fresh in-memory 5x5 terrain window.
// The mocks provide configuration and isolated accessors, never a running level.
public final class NetherPopulation {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((templates,lookup)->{
            var job=new NetherPopulation(templates,lookup);
            // Mixed bastion and fortress writes, single structures, multiple
            // fortresses, bare terrain and fossils crossing earlier pieces.
            for(var p:new int[][]{
                {-2160,1240},{-2161,1240},{-2160,1241},{-2160,1242},{-2160,1243},
                {-372,-255},{-125,-253},{-128,-251},{-124,-256},{-42,-256},
                {-433,-258},{-395,-261},{-290,-269},{-917,-1478},{-109,795},
                {1109,-247},{-372,-1056},{1293,-1855},{0,0},
                {-260,-210},{-240,-294},{-238,-294},{-238,-62},{-236,-62},
                {-234,-16},{-226,22},{-196,-156},{-180,-100},{-176,215},
                {-156,96},{-80,-204},{-61,88},{-8,-258}
            }) job.generate(0L,new ChunkPos(p[0],p[1]));
            job.generate(-123456789L,new ChunkPos(-166,-256));
            job.generate(Long.MAX_VALUE,new ChunkPos(-48,-256));
            Bootstrap.realStdoutPrintln("FEATURES "+String.join(" ",job.features));
        });
    }
    private final StructureTemplateManager templates;
    private final RegistryAccess lookup;
    private final NoiseBasedChunkGenerator generator;
    private final ServerLevel server=mock(ServerLevel.class,withSettings().stubOnly());
    private final WorldGenRegion region=mock(WorldGenRegion.class,withSettings().stubOnly());
    private final Map<ChunkPos,ProtoChunk> chunks=new HashMap<>();
    private final Map<BlockPos,BlockEntity> entities=new TreeMap<>();
    private final LevelHeightAccessor heights=LevelHeightAccessor.create(0,256);
    private final PalettedContainerFactory palettes;
    private final WorldGenLevel view;
    private final StructureManager manager;
    private final Set<String> features=new TreeSet<>();
    private final Map<String,String> featureNames=new HashMap<>();
    private final Map<String,CompoundTag> blockTicks=new LinkedHashMap<>();
    private final Map<String,CompoundTag> fluidTicks=new LinkedHashMap<>();
    private TemplateDump.Patch requests;
    private ChunkPos destination;
    private final Map<StructureStart,List<StructurePiece>> pieces=new IdentityHashMap<>();
    private BiomeManager biomes;
    private long seed;
    private RandomSource shapeRandom;
    private NetherPopulation(StructureTemplateManager templates,RegistryAccess lookup){
        this.templates=templates;
        this.lookup=lookup;
        lookup.lookupOrThrow(Registries.PLACED_FEATURE).listElements().forEach(e ->
            featureNames.put(e.key().toString(),e.key().identifier().toString()));
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.NETHER);
        var registry=lookup.lookupOrThrow(Registries.BIOME);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.NETHER,registry).parameters());
        generator=new NoiseBasedChunkGenerator(source,settings);
        var ids=new IdMapper<Holder<Biome>>();
        registry.listElements().forEach(ids::add);
        palettes=new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
            Blocks.AIR.defaultBlockState(),null,Strategy.createForBiomes(ids),registry.getOrThrow(Biomes.PLAINS),null,null);
        var config=mock(WorldConfiguration.class);
        config.environment=config.new Environment();
        config.featureSeeds=config.new FeatureSeeds();
        config.featureSeeds.features.defaultReturnValue(-1);
        when(server.paperConfig()).thenReturn(config);
        var cache=mock(ServerChunkCache.class);
        when(server.getChunkSource()).thenReturn(cache);
        when(cache.getGenerator()).thenReturn(generator);
        when(region.getMinecraftWorld()).thenReturn(server);
        when(region.getChunk(anyInt(),anyInt())).thenAnswer(c -> chunk(c.getArgument(0),c.getArgument(1)));
        view=level();
        manager=new StructureManager(view,new WorldOptions(0L,true,false),null) {
            @Override public List<StructureStart> startsForStructure(int x,int z,Structure type){
                return super.startsForStructure(x,z,type).stream().map(NetherPopulation.this::adapter).toList();
            }
        };
    }
    private ProtoChunk chunk(int x,int z){
        return chunks.computeIfAbsent(new ChunkPos(x,z),p->new ProtoChunk(p,UpgradeData.EMPTY,heights,palettes,null));
    }
    private ProtoChunk chunk(BlockPos p){return chunk(p.getX()>>4,p.getZ()>>4);}
    @SuppressWarnings("unchecked")
    private WorldGenLevel level(){
        return (WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),new Class<?>[]{WorldGenLevel.class},(proxy,method,args)->switch(method.getName()) {
            case "getMinY","getMinSectionY" -> 0;
            case "getMaxY" -> 255;
            case "getSeaLevel" -> generator.getSeaLevel();
            case "getLevel","getMinecraftWorld" -> server;
            case "registryAccess" -> lookup;
            case "getSeed" -> seed;
            case "getRandom" -> shapeRandom;
            case "getBrightness","getRawBrightness" -> 0;
            case "getSectionsCount" -> 16;
            case "getSectionIndex" -> heights.getSectionIndex((int)args[0]);
            case "setCurrentlyGenerating" -> {
                if(args[0]!=null){
                    String key=String.valueOf(((java.util.function.Supplier<?>)args[0]).get());
                    if(featureNames.containsKey(key)) features.add(featureNames.get(key));
                }
                yield null;
            }
            case "getChunk" -> args[0] instanceof BlockPos p ? chunk(p) : chunk((int)args[0],(int)args[1]);
            case "getHeight" -> args==null ? 256 : chunk(((int)args[1])>>4,((int)args[2])>>4)
                .getHeight((Heightmap.Types)args[0],(int)args[1]&15,(int)args[2]&15)+1;
            case "getBiome" -> biomes.getBiome((BlockPos)args[0]);
            case "getBlockState" -> chunk((BlockPos)args[0]).getBlockState((BlockPos)args[0]);
            case "getBlockEntity" -> entities.get((BlockPos)args[0]);
            case "isEmptyBlock" -> chunk((BlockPos)args[0]).getBlockState((BlockPos)args[0]).isAir();
            case "getFluidState" -> chunk((BlockPos)args[0]).getFluidState((BlockPos)args[0]);
            case "isInsideBuildHeight" -> args[0] instanceof BlockPos p ? heights.isInsideBuildHeight(p) : heights.isInsideBuildHeight((int)args[0]);
            case "isOutsideBuildHeight" -> args[0] instanceof BlockPos p ? heights.isOutsideBuildHeight(p) : heights.isOutsideBuildHeight((int)args[0]);
            case "isStateAtPosition" -> ((Predicate<BlockState>)args[1]).test(chunk((BlockPos)args[0]).getBlockState((BlockPos)args[0]));
            case "holderLookup" -> {
                if(args[0]!=Registries.BLOCK) throw new AssertionError(args[0]);
                yield lookup.lookupOrThrow(Registries.BLOCK);
            }
            case "ensureCanWrite" -> true;
            case "updateNeighborsAt" -> null;
            case "scheduleTick" -> {
                var pos=(BlockPos)args[0];
                if(destination.equals(new ChunkPos(pos.getX()>>4,pos.getZ()>>4))){
                    String key=args[1] instanceof Block block ? BuiltInRegistries.BLOCK.getKey(block).toString()
                        : BuiltInRegistries.FLUID.getKey((Fluid)args[1]).toString();
                    var ticks=args[1] instanceof Block ? blockTicks : fluidTicks;
                    var tick=new CompoundTag();
                    tick.putString("i",key);
                    tick.putInt("x",pos.getX());
                    tick.putInt("y",pos.getY());
                    tick.putInt("z",pos.getZ());
                    tick.putInt("t",(int)args[2]);
                    tick.putInt("p",args.length>3 ? ((TickPriority)args[3]).getValue() : 0);
                    ticks.putIfAbsent(key+"/"+pos.asLong(),tick);
                }
                yield null;
            }
            case "setBlock","setBlockAndUpdate" -> {
                var pos=(BlockPos)args[0];
                if(!heights.isInsideBuildHeight(pos)) yield false;
                var state=(BlockState)args[1];
                var old=chunk(pos).setBlockState(pos,state,args.length>2?(int)args[2]:3);
                if(old==null || old.getBlock()!=state.getBlock()) {
                    entities.remove(pos);
                    if(state.getBlock() instanceof EntityBlock e)
                        entities.put(pos.immutable(),e.newBlockEntity(pos.immutable(),state));
                }
                yield true;
            }
            default -> throw new AssertionError(method);
        });
    }
    // Bypass the CraftBukkit plugin event wrapper. Use the generated pieces
    // and the exact writable bounds, destination and RNG from ChunkGenerator.
    // Record template mobs before suppressing the live entity creation call.
    private StructureStart adapter(StructureStart start){
        var proxy=mock(StructureStart.class,withSettings().stubOnly());
        doAnswer(call->{
            RandomSource random=call.getArgument(3);
            BoundingBox area=call.getArgument(4);
            ChunkPos dest=call.getArgument(5);
            var first=start.getPieces().getFirst().getBoundingBox();
            var center=first.getCenter().atY(first.minY());
            var adapted=pieces.computeIfAbsent(start,s->FortressDump.pieces(s,new StructurePieceSerializationContext(null,lookup,null)));
            for(var p:adapted) if(p.getBoundingBox().intersects(area)) {
                if(p instanceof PoolElementStructurePiece piece) {
                    var template=templates.get(((SinglePoolElement)piece.getElement()).getTemplateLocation()).orElseThrow();
                    if(!template.entityInfoList.isEmpty()) {
                        if (dest.equals(destination))
                            requests.captureSpawns(template,piece.getRotation(),BlockPos.ZERO,piece.getPosition(),area);
                        var saved=new ArrayList<>(template.entityInfoList);
                        template.entityInfoList.clear();
                        try {
                            p.postProcess(view,manager,generator,random,area,dest,center);
                        }finally{template.entityInfoList.addAll(saved);}
                        continue;
                    }
                }
                p.postProcess(view,manager,generator,random,area,dest,center);
            }
            return null;
        }).when(proxy).placeInChunk(any(),any(),any(),any(),any(),any());
        return proxy;
    }
    private void generate(long seed,ChunkPos target) throws Exception {
        this.seed=seed;
        destination=target;
        requests=new TemplateDump.Patch(target,seed,0,lookup);
        blockTicks.clear();
        fluidTicks.clear();
        chunks.clear();
        entities.clear();
        pieces.clear();
        var state=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,generator.generatorSettings().value());
        var sampler=state.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
        var source=generator.getBiomeSource();
        biomes=new BiomeManager(source.createResolver(sampler),BiomeManager.obfuscateSeed(seed));
        var sets=lookup.lookupOrThrow(Registries.STRUCTURE_SET);
        var set=sets.getOrThrow(BuiltinStructureSets.NETHER_COMPLEXES).value();
        var placement=(RandomSpreadStructurePlacement)set.placement();
        var select=FortressDump.selector(lookup,generator,templates,state,seed,set);
        var holder=lookup.lookupOrThrow(Registries.STRUCTURE).getOrThrow(BuiltinStructures.NETHER_FOSSIL);
        var fossil=holder.value();
        var fossilPlacement=(RandomSpreadStructurePlacement)sets.getOrThrow(BuiltinStructureSets.NETHER_FOSSILS).value().placement();
        int cx=target.x(),cz=target.z();
        // Nine feature sources can reference a complex eight chunks away.
        // Fossil references extend two chunks beyond any density sample.
        for(int x=cx-9;x<=cx+9;x++) for(int z=cz-9;z<=cz+9;z++){
            var pos=new ChunkPos(x,z);
            if(pos.equals(placement.getPotentialStructureChunk(seed,x,z))) {
                var start=select.apply(pos).start();
                chunk(x,z).setStartForStructure(start.getStructure(),start);
            }
            if (Math.abs(x-cx)<=4 && Math.abs(z-cz)<=4 && pos.equals(fossilPlacement.getPotentialStructureChunk(seed,x,z))){
                var start=fossil.generate(holder,Level.NETHER,lookup,generator,source,sampler,state,templates,seed,pos,0,heights,fossil.biomes()::contains);
                if(start.isValid()) chunk(x,z).setStartForStructure(fossil,start);
            }
        }
        for(int x=cx-2;x<=cx+2;x++) for(int z=cz-2;z<=cz+2;z++) {
            var chunk=chunk(x,z);
            generator.createReferences(view,manager,chunk);
            generator.createBiomes(state,Blender.empty(),manager,chunk).join();
            chunk.setPersistedStatus(ChunkStatus.BIOMES);
            generator.buildTerrain(chunk,Blender.empty(),state,manager,biomes,region,source.possibleBiomes()).join();
            chunk.setPersistedStatus(ChunkStatus.TERRAIN);
        }
        var factory=state.getOrCreateRandomFactory(net.minecraft.resources.Identifier.withDefaultNamespace("worldgen_region_random"));
        for(int z=cz-1;z<=cz+1;z++) for(int x=cx-1;x<=cx+1;x++) {
            shapeRandom=factory.at(chunk(x,z).getPos().getWorldPosition());
            generator.addVanillaDecorations(view,chunk(x,z),manager);
        }
        report(cx,cz);
    }

    private void report(int cx,int cz) throws IOException {
        var target=destination;
        var bytes=new ByteArrayOutputStream();
        var p=new BlockPos.MutableBlockPos();
        try(var out=new DataOutputStream(new java.util.zip.DeflaterOutputStream(bytes))) {
            for(int z=0;z<16;z++) for(int x=0;x<16;x++) for(int y=0;y<256;y++)
                out.writeInt(Block.getId(chunk(cx,cz).getBlockState(p.set((cx<<4)+x,y,(cz<<4)+z))));
        }
        var data=new CompoundTag();
        var refs=new CompoundTag();
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        chunk(cx,cz).getAllReferences().forEach((type,refsForType)->{
            if(!refsForType.isEmpty()) refs.putLongArray(structures.getKey(type).toString(),refsForType.toLongArray());
        });
        data.put("refs",refs);
        var blocks=new ListTag();
        for(var entry:entities.entrySet()) if(target.equals(new ChunkPos(entry.getKey().getX()>>4,entry.getKey().getZ()>>4)))
            blocks.add(entry.getValue().saveWithFullMetadata(lookup));
        data.put("block_entities",blocks);
        var mobs=new ListTag();
        mobs.addAll(requests.spawns.values());
        data.put("spawns",mobs);
        var ticks=new ListTag();
        ticks.addAll(blockTicks.values());
        data.put("block_ticks",ticks);
        var fluids=new ListTag();
        fluids.addAll(fluidTicks.values());
        data.put("fluid_ticks",fluids);
        var posts=new ListTag();
        for(var section:chunk(cx,cz).getPostProcessing()){
            var offsets=new ListTag();
            if(section!=null) for(short offset:section)offsets.add(ShortTag.valueOf(offset));
            posts.add(offsets);
        }
        data.put("PostProcessing",posts);
        Bootstrap.realStdoutPrintln("POPULATION "+seed+" "+cx+" "+cz+" "+
            HexFormat.of().formatHex(bytes.toByteArray())+" "+TemplateDump.nbt(data));
    }
}
