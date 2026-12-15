import java.io.*;
import java.lang.reflect.Proxy;
import java.nio.file.*;
import java.util.*;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.world.level.levelgen.presets.WorldPresets;
import net.minecraft.nbt.*;
import net.minecraft.resources.*;
import net.minecraft.server.*;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.RandomSource;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.pieces.*;
import net.minecraft.world.level.levelgen.structure.structures.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;
import net.minecraft.world.level.storage.LevelStorageSource;

public final class TemplateDump {
    static Object field(Class<?> owner,String name) throws Exception {
        var f=owner.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(null);
    }

    public static void main(String[] args) throws Exception {
        bootstrap((manager,lookup)->{
            export(Path.of(args[0]),manager,lookup);
            if (args.length>1) trace(manager,lookup);
        });
    }

    interface Run { void execute(StructureTemplateManager manager,RegistryAccess lookup) throws Exception; }

    static void bootstrap(Run run) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var config = new GlobalConfiguration();
        config.blockUpdates = config.new BlockUpdates();
        var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
        setter.setAccessible(true);
        setter.invoke(null, config);
        Path dir=Files.createTempDirectory(Path.of("."),"templates-");
        try (var resources=new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()));
             var storage=LevelStorageSource.createDefault(dir).createAccess("test")) {
            var layers=RegistryLayer.createRegistryAccess();
            var tags=TagLoader.loadTagsForExistingRegistries(resources,layers.getLayer(RegistryLayer.STATIC),Cause.INITIAL);
            var lookups=TagLoader.buildUpdatedLookups(layers.getAccessForLoading(RegistryLayer.WORLD),tags);
            var world=RegistryDataLoader.load(resources,lookups,RegistryDataLoader.WORLD_REGISTRIES,
                Runnable::run,Cause.INITIAL).join();
            var contexts=java.util.stream.Stream.concat(lookups.stream(),world.listRegistries()).toList();
            var dimensions=RegistryDataLoader.load(resources,contexts,
                RegistryDataLoader.DIMENSION_REGISTRIES,Runnable::run,Cause.INITIAL).join();
            var normal=WorldPresets.createNormalWorldDimensions(HolderLookup.Provider.create(contexts.stream()))
                .bake(dimensions.lookupOrThrow(Registries.LEVEL_STEM));
            var initial=layers.replaceFrom(RegistryLayer.WORLD,world,normal.dimensionsRegistryAccess());
            var loaded=ReloadableServerRegistries.reload(initial,tags,resources,Runnable::run,Cause.INITIAL).join();
            var components=BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(loaded.lookupWithUpdatedTags());
            tags.forEach(Registry.PendingTags::apply);
            components.forEach(entry -> entry.apply());
            var lookup=loaded.layers().compositeAccess();
            var manager=new StructureTemplateManager(resources,storage,DataFixers.getDataFixer(),
                lookup.lookupOrThrow(Registries.BLOCK));
            run.execute(manager,lookup);
        } finally {
            try (var paths=Files.walk(dir)) {
                for (var p:paths.sorted(Comparator.reverseOrder()).toList()) Files.deleteIfExists(p);
            }
        }
    }

    private static void export(Path target,StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var root=new CompoundTag();
        var ids=new TreeSet<Identifier>();
        for (var key:List.of("BEACHED","OCEAN")) {
            var list=new ListTag();
            for (var id:(Identifier[])field(ShipwreckPieces.class,"STRUCTURE_LOCATION_"+key)) {
                list.add(StringTag.valueOf(id.toString()));
                ids.add(id);
            }
            root.put(key,list);
        }
        for (String name:List.of("igloo/top","igloo/middle","igloo/bottom")) ids.add(Identifier.withDefaultNamespace(name));
        for (String size:List.of("PORTALS","GIANT_PORTALS")) {
            for (String name:(String[])field(RuinedPortalStructure.class,"STRUCTURE_LOCATION_"+size))
                ids.add(Identifier.withDefaultNamespace(name));
        }
        write(target,"RTPL",manager,lookup,root,ids);
    }

    static void write(Path target,String magic,StructureTemplateManager manager,RegistryAccess lookup,
            CompoundTag root,Set<Identifier> ids) throws Exception {
        var templates=new CompoundTag();
        var states=new TreeMap<Integer,BlockState>();
        for (var id:ids) {
            var template=manager.get(id).orElseThrow();
            var tag=template.save(new CompoundTag());
            templates.put(id.toString(),tag);
            var blocks=tag.getListOrEmpty("blocks");
            int index=0;
            for (var b:template.palettes.getFirst().blocks()) {
                var data=blocks.getCompoundOrEmpty(index++);
                if (!b.state().hasBlockEntity() || b.state().is(Blocks.STRUCTURE_BLOCK)) continue;
                BlockEntity entity=b.nbt()==null
                    ? ((EntityBlock)b.state().getBlock()).newBlockEntity(b.pos(),b.state())
                    : BlockEntity.loadStatic(b.pos(),b.state(),b.nbt(),lookup);
                data.put("normalized",Objects.requireNonNull(entity).saveWithFullMetadata(lookup));
            }
            for (var palette:template.palettes) for (var b:palette.blocks())
                states.put(Block.getId(b.state()),b.state());
        }
        root.put("templates",templates);
        var transforms=new CompoundTag();
        for (var e:states.entrySet()) {
            int[] idsByRotation=new int[8];
            for (Rotation rotation:Rotation.values()) {
                BlockState state=e.getValue().rotate(rotation);
                idsByRotation[rotation.ordinal()]=Block.getId(state);
                if (state.hasProperty(BlockStateProperties.WATERLOGGED))
                    state=state.setValue(BlockStateProperties.WATERLOGGED,true);
                idsByRotation[rotation.ordinal()+4]=Block.getId(state);
            }
            transforms.putIntArray(Integer.toString(e.getKey()),idsByRotation);
        }
        root.put("rotations",transforms);
        if (magic.equals("RTPL")) {
            // Aged stairs, slabs and walls can occur even when absent from a template palette.
            var inputs=new TreeMap<>(states);
            for (Block block:List.of(Blocks.STONE_BRICK_STAIRS, Blocks.MOSSY_STONE_BRICK_STAIRS,
                    Blocks.STONE_SLAB, Blocks.STONE_BRICK_SLAB, Blocks.MOSSY_STONE_BRICK_SLAB,
                    Blocks.MOSSY_STONE_BRICK_WALL, Blocks.AIR, Blocks.NETHERRACK, Blocks.LAVA,
                    Blocks.MAGMA_BLOCK, Blocks.MOSSY_STONE_BRICKS, Blocks.CRACKED_STONE_BRICKS,
                    Blocks.CRYING_OBSIDIAN))
                for (var state:block.getStateDefinition().getPossibleStates()) inputs.put(Block.getId(state),state);
            var portals=new CompoundTag();
            var settings=new StructurePlaceSettings();
            for (var entry:inputs.entrySet()) {
                var original=entry.getValue();
                var info=new StructureTemplate.StructureBlockInfo(BlockPos.ZERO,original,null);
                var black=BlackstoneReplaceProcessor.INSTANCE.processBlock(null,BlockPos.ZERO,
                    BlockPos.ZERO,BlockPos.ZERO,info,settings).state();
                int[] transformed=new int[32];
                for (int i=0;i<4;i++) {
                    var input=(i<2?original:black).mirror(i%2==0?Mirror.NONE:Mirror.FRONT_BACK);
                    for (var rotation:Rotation.values()) {
                        int index=i*8+rotation.ordinal();
                        var state=input.rotate(rotation);
                        transformed[index]=Block.getId(state);
                        if (state.hasProperty(BlockStateProperties.WATERLOGGED))
                            state=state.setValue(BlockStateProperties.WATERLOGGED,true);
                        transformed[index+4]=Block.getId(state);
                    }
                }
                portals.putIntArray(Integer.toString(entry.getKey()),transformed);
            }
            root.put("portal_states",portals);
            root.putIntArray("full_shapes",inputs.entrySet().stream()
                .filter(e->Block.isShapeFullBlock(e.getValue().getShape(EmptyBlockGetter.INSTANCE,BlockPos.ZERO)))
                .mapToInt(Map.Entry::getKey).toArray());
            root.putIntArray("protected",java.util.stream.StreamSupport.stream(Block.BLOCK_STATE_REGISTRY.spliterator(),false)
                .filter(s->s.is(net.minecraft.tags.BlockTags.FEATURES_CANNOT_REPLACE)).mapToInt(Block::getId).toArray());
            var climate=new CompoundTag();
            for (var biome:lookup.lookupOrThrow(Registries.BIOME).listElements().toList()) {
                var data=biome.value().climateSettings;
                climate.putIntArray(biome.key().identifier().toString(),
                    new int[]{Float.floatToIntBits(data.temperature()),
                              data.temperatureModifier()==Biome.TemperatureModifier.FROZEN?1:0});
            }
            root.put("portal_climate",climate);
        }
        if (magic.equals("RMAN")) {
            var mirrors = new CompoundTag();
            for (var entry:states.entrySet()) {
                var converted = new int[16];
                for (var mirror:List.of(Mirror.LEFT_RIGHT, Mirror.FRONT_BACK)) {
                    for (var rotation:Rotation.values()) {
                        int index = (mirror == Mirror.LEFT_RIGHT ? 0 : 8) + rotation.ordinal();
                        var state = entry.getValue().mirror(mirror).rotate(rotation);
                        converted[index] = Block.getId(state);
                        if (state.hasProperty(BlockStateProperties.WATERLOGGED))
                            state = state.setValue(BlockStateProperties.WATERLOGGED,true);
                        converted[index+4] = Block.getId(state);
                    }
                }
                mirrors.putIntArray(Integer.toString(entry.getKey()),converted);
            }
            root.put("mirrors",mirrors);
        }
        writeSnapshot(target,magic,root);
    }

    static void writeSnapshot(Path target,String magic,CompoundTag root) throws IOException {
        Files.createDirectories(target.getParent());
        Path temp=Files.createTempFile(target.getParent(),"templates-",".tmp");
        try {
            var checksum=new CRC32();
            try (var out=new DataOutputStream(new CheckedOutputStream(new BufferedOutputStream(
                    Files.newOutputStream(temp)),checksum))) {
                out.writeBytes(magic);
                out.writeInt(magic.equals("RTPL")?2:1);
                var version=SharedConstants.getCurrentVersion();
                out.writeInt(version.protocolVersion());
                out.writeInt(version.dataVersion().version());
                NbtIo.writeAnyTag(root,out);
                out.writeInt((int) checksum.getValue());
            }
            Files.move(temp,target,StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
    }

    static String nbt(CompoundTag tag) throws IOException {
        var out=new ByteArrayOutputStream();
        NbtIo.writeAnyTag(tag,new DataOutputStream(out));
        return HexFormat.of().formatHex(out.toByteArray());
    }

    private record Sample(long seed,int kind,int x,int z) {}
    private static void trace(StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.OVERWORLD);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        var keys=List.of(BuiltinStructures.IGLOO,BuiltinStructures.SHIPWRECK,BuiltinStructures.SHIPWRECK_BEACHED);
        var samples=new Sample[]{
            new Sample(0L,0,-3344,-4089),
            new Sample(0L,0,-2739,-4085),
            new Sample(0L,0,-1773,-4084),
            new Sample(0L,0,-1694,-4091),
            new Sample(0L,0,-1487,-4074),
            new Sample(0L,0,3981,-4088),
            new Sample(0L,0,-3256,-4059),
            new Sample(0L,0,-2783,-4061),
            new Sample(0L,1,-4073,-4102),
            new Sample(0L,1,-3909,-4095),
            new Sample(0L,1,-3806,-4086),
            new Sample(0L,1,-2338,-4092),
            new Sample(0L,1,-1332,-4085),
            new Sample(0L,2,-1301,-4090),
            new Sample(0L,2,31,-4089),
            new Sample(0L,1,835,-4100),
            new Sample(0L,1,1061,-4101),
            new Sample(0L,2,1382,-4028),
            new Sample(0L,2,2633,-4024),
            new Sample(-123456789L,0,-3151,-4095),
            new Sample(-123456789L,0,-1308,-4075),
            new Sample(-123456789L,0,177,-4077),
            new Sample(-123456789L,0,235,-4085),
            new Sample(-123456789L,1,-2878,-4091),
            new Sample(-123456789L,1,-2849,-4085),
            new Sample(-123456789L,1,-2532,-4103),
            new Sample(-123456789L,1,-1956,-4091),
            new Sample(-123456789L,1,1113,-4101),
            new Sample(-123456789L,1,1475,-4094),
            new Sample(-123456789L,1,1934,-4099),
            new Sample(-123456789L,2,2070,-4097),
            new Sample(-123456789L,2,-3357,-4080),
            new Sample(-123456789L,2,-923,-4019),
            new Sample(-123456789L,2,-2869,-4006),
            new Sample(Long.MAX_VALUE,0,-4063,-4089),
            new Sample(Long.MAX_VALUE,0,-1169,-4079),
            new Sample(Long.MAX_VALUE,0,2887,-4079),
            new Sample(Long.MAX_VALUE,0,4079,-4073),
            new Sample(Long.MAX_VALUE,1,-4025,-4088),
            new Sample(Long.MAX_VALUE,1,-3900,-4096),
            new Sample(Long.MAX_VALUE,1,-3310,-4095),
            new Sample(Long.MAX_VALUE,1,-3201,-4092),
            new Sample(Long.MAX_VALUE,2,-2472,-4091),
            new Sample(Long.MAX_VALUE,1,-2062,-4093),
            new Sample(Long.MAX_VALUE,1,137,-4096),
            new Sample(Long.MAX_VALUE,2,-902,-4069),
            new Sample(Long.MAX_VALUE,2,2841,-4020),
        };
        long seed=1L;
        RandomState random=null;
        for (var sample:samples) {
            if (sample.seed!=seed) {
                seed=sample.seed;
                random=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
            }
            var sampler=random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
            var holder=structures.getOrThrow(keys.get(sample.kind));
            var origin=new ChunkPos(sample.x,sample.z);
            var structure=holder.value();
            int step=structure.step().ordinal();
            int index=0;
            for (var s:structures) {
                if (s==structure) break;
                if (s.step()==structure.step()) index++;
            }
            for (int variant=0;variant<3;variant++) {
                var start=structure.generate(holder,Level.OVERWORLD,lookup,generator,source,sampler,random,
                    manager,seed,origin,0,LevelHeightAccessor.create(-64,384),structure.biomes()::contains);
                if (!start.isValid()) throw new AssertionError("invalid "+origin);
                var level=new Patch(origin,seed,variant,lookup);
                Bootstrap.realStdoutPrintln("TEMPLATE "+sample.kind+" "+seed+" "+origin.x()+" "
                    +origin.z()+" "+variant+" "+nbt(start.createTag(ctx,origin)));
                place(start,origin,level,random,generator,ctx,step,index);
            }
        }
    }

    static void place(StructureStart start,ChunkPos origin,Patch level,RandomState random,
            NoiseBasedChunkGenerator generator,StructurePieceSerializationContext ctx,int step,int index) throws Exception {
        long seed=level.seed;
        var lookup=level.lookup;
        var counts=new LinkedHashMap<ChunkPos,Integer>();
        var box=start.getBoundingBox();
        for (int z=box.minZ()>>4;z<=box.maxZ()>>4;z++) for (int x=box.minX()>>4;x<=box.maxX()>>4;x++) {
            var chunk=new ChunkPos(x,z);
            var area=new BoundingBox(chunk.getMinBlockX(),-63,chunk.getMinBlockZ(),
                chunk.getMaxBlockX(),319,chunk.getMaxBlockZ());
            var view=level.access(random,chunk);
            var draws=new WorldgenRandom(new XoroshiroRandomSource(0L));
            long decoration=draws.setDecorationSeed(seed,chunk.getMinBlockX(),chunk.getMinBlockZ());
            draws.setFeatureSeed(decoration,index,step);
            for (var piece:start.getPieces()) {
                if (!piece.getBoundingBox().intersects(area)) continue;
                var settingsForPiece=((TemplateStructurePiece)piece).placeSettings();
                // No live ServerLevel in this fixture. Entity transforms
                // are compared independently of mob construction.
                settingsForPiece.setIgnoreEntities(true);
                piece.postProcess(view,null,generator,draws,area,chunk,BlockPos.ZERO);
                level.captureSpawns((TemplateStructurePiece)piece,area);
            }
            counts.put(chunk,draws.getCount());
        }
        for (var chunk:counts.keySet()) {
            int x=chunk.x(), z=chunk.z();
            var area=new BoundingBox(chunk.getMinBlockX(),-63,chunk.getMinBlockZ(),
                chunk.getMaxBlockX(),319,chunk.getMaxBlockZ());
            var entities=new StringJoiner(" ");
            for (var e:level.entities.entrySet()) {
                if (area.isInside(e.getKey())) entities.add(nbt(e.getValue().saveWithFullMetadata(lookup)));
            }
            Bootstrap.realStdoutPrintln("HULL "+x+" "+z+" "+level.checksum(chunk)+" "
                +counts.get(chunk)+" "+nbt(start.createTag(ctx,origin))+" "+entities);
            var water=new StringJoiner(" ");
            for (var pos:level.water) if (area.isInside(pos))
                water.add(pos.getX()+","+pos.getY()+","+pos.getZ());
            Bootstrap.realStdoutPrintln("WATER "+water);
            var requests=new StringJoiner(" ");
            for (var e:level.spawns.entrySet()) if (area.isInside(e.getKey()))
                requests.add(nbt(e.getValue()));
            Bootstrap.realStdoutPrintln("MOBS "+requests);
            level.extra(area);
        }
    }

    static class Patch {
        net.minecraft.server.level.ServerLevel server;
        void extra(BoundingBox area) {}
        void scheduled(BlockPos pos,Block block,int delay) {}
        final Map<BlockPos,CompoundTag> spawns=new LinkedHashMap<>();
        final Set<BlockPos> water=new LinkedHashSet<>();
        final Map<BlockPos,BlockState> cells=new HashMap<>();
        final Map<BlockPos,BlockEntity> entities=new TreeMap<>();
        final int x0,z0,variant;
        final long seed;
        final RegistryAccess lookup;
        Patch(ChunkPos origin,long seed,int variant,RegistryAccess lookup) {
            this.seed=seed;
            this.variant=variant;
            this.lookup=lookup;
            x0=origin.getMinBlockX();
            z0=origin.getMinBlockZ();
        }
        void captureSpawns(TemplateStructurePiece piece,BoundingBox area) {
            var settings=piece.placeSettings();
            var rotation=settings.getRotation();
            var pivot=settings.getRotationPivot();
            var offset=piece.templatePosition().atY(piece.getBoundingBox().minY());
            captureSpawns(piece.template(),rotation,pivot,offset,area);
        }
        void captureSpawns(StructureTemplate template,Rotation rotation,BlockPos pivot,BlockPos offset,BoundingBox area) {
            for (var e:template.entityInfoList) {
                var block=StructureTemplate.transform(e.blockPos,Mirror.NONE,rotation,pivot).offset(offset);
                if (!area.isInside(block)) continue;
                var pos=StructureTemplate.transform(e.pos,Mirror.NONE,rotation,pivot)
                    .add(offset.getX(),offset.getY(),offset.getZ());
                var coords=new ListTag();
                for (double d:new double[]{pos.x,pos.y,pos.z}) coords.add(DoubleTag.valueOf(d));
                var data=e.nbt.copy();
                data.put("Pos",coords);
                data.remove("UUID");
                var request=new CompoundTag();
                request.putString("id",data.getStringOr("id",""));
                request.putIntArray("block",new int[]{block.getX(),block.getY(),block.getZ()});
                request.putString("rotation",rotation.name());
                request.put("entity",data);
                spawns.put(block,request);
            }
        }
        BlockState get(BlockPos p) {
            var placed=cells.get(p);
            if (placed!=null) return placed;
            int x=p.getX()-x0,z=p.getZ()-z0,y=p.getY();
            int top=switch(variant) {
                case 0 -> 65;
                case 1 -> 68+Math.floorMod(x+3*z,11);
                default -> 44+Math.floorMod(x-z,5);
            };
            return (y<=top ? Blocks.DIRT : variant==2 && y<63 ? Blocks.WATER : Blocks.AIR).defaultBlockState();
        }
        boolean set(BlockPos p,BlockState state) {
            if (p.getY()<-64||p.getY()>319) return false;
            p=p.immutable();
            var old=cells.put(p,state);
            if (old==null || old.getBlock()!=state.getBlock()) {
                entities.remove(p);
                if (state.getBlock() instanceof EntityBlock b) entities.put(p,b.newBlockEntity(p,state));
            }
            return true;
        }
        long checksum(ChunkPos chunk) {
            CRC32 crc=new CRC32();
            for (int z=0;z<16;z++) for (int x=0;x<16;x++) {
                for (int y=-64;y<320;y++) {
                    int id=Block.getId(get(new BlockPos(chunk.getMinBlockX()+x,y,chunk.getMinBlockZ()+z)));
                    for (int shift=0;shift<32;shift+=8) crc.update(id>>>shift);
                }
            }
            return crc.getValue();
        }
        WorldGenLevel access(RandomState state,ChunkPos chunk) {
            var random=state.getOrCreateRandomFactory(Identifier.withDefaultNamespace("worldgen_region_random"))
                .at(chunk.getWorldPosition());
            return (WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class},(proxy,method,args)->switch(method.getName()) {
                    case "isEmptyBlock" -> get((BlockPos)args[0]).isAir();
                    case "getMinY" -> -64;
                    case "getMaxY" -> 319;
                    case "getSeed" -> seed;
                    case "getLevel" -> Objects.requireNonNull(server);
                    case "getSeaLevel" -> 63;
                    case "registryAccess" -> lookup;
                    case "getRandom" -> random;
                    case "getBlockState" -> get((BlockPos)args[0]);
                    case "getFluidState" -> get((BlockPos)args[0]).getFluidState();
                    case "setBlock", "setBlockAndUpdate" -> set((BlockPos)args[0],(BlockState)args[1]);
                    case "getBlockEntity" -> entities.get((BlockPos)args[0]);
                    case "getHeight" -> {
                        var type=(Heightmap.Types)args[0];
                        var p=new BlockPos((int)args[1],0,(int)args[2]);
                        int y=319;
                        while (y>=-64&&!type.isOpaque().test(get(p.atY(y)))) y--;
                        yield y+1;
                    }
                    case "isClientSide" -> false;
                    case "scheduleTick" -> {
                        if (args[1]==net.minecraft.world.level.material.Fluids.WATER) {
                            if ((int)args[2]!=5) throw new AssertionError("water tick delay");
                            water.add(((BlockPos)args[0]).immutable());
                        }
                        if (args[1] instanceof Block block)
                            scheduled(((BlockPos)args[0]).immutable(),block,(int)args[2]);
                        yield null;
                    }
                    case "updateNeighborsAt" -> null;
                    default -> throw new AssertionError(method);
                });
        }
    }
}
