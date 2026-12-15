import com.google.gson.JsonObject;
import com.google.gson.JsonArray;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.zip.CheckedOutputStream;
import java.util.*;
import java.lang.reflect.Proxy;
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
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.*;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.placement.*;
import net.minecraft.world.level.levelgen.structure.pieces.*;
import net.minecraft.world.level.levelgen.structure.structures.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;
import net.minecraft.world.level.storage.loot.LootTable;

public final class FortressDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup)->{
            export(Path.of(args[0]),manager,lookup);
            if(args.length>1) trace(manager,lookup);
        });
    }

    record Selection(StructureStart start, String attempts) {}

    static int featureIndex(RegistryAccess lookup,Structure structure) {
        int index=0;
        for (var s:lookup.lookupOrThrow(Registries.STRUCTURE)) {
            if (s==structure) break;
            if (s.step()==structure.step()) index++;
        }
        return index;
    }

    static java.util.function.Function<ChunkPos,Selection> selector(RegistryAccess lookup,
            NoiseBasedChunkGenerator generator,StructureTemplateManager manager,RandomState state,
            long seed,StructureSet set) {
        var heights=LevelHeightAccessor.create(0,256);
        var source=generator.getBiomeSource();
        var sampler=state.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
        return origin->{
            // Weighted selection with removal on generation failure, from ChunkGenerator.
            var random=new WorldgenRandom(new LegacyRandomSource(0));
            random.setLargeFeatureSeed(seed,origin.x(),origin.z());
            var options=new ArrayList<>(set.structures());
            var total=options.stream().mapToInt(StructureSet.StructureSelectionEntry::weight).sum();
            var attempts=new StringJoiner(",");
            while (!options.isEmpty()) {
                int choice=random.nextInt(total);
                int selected=0;
                while ((choice-=options.get(selected).weight())>=0) selected++;
                var option=options.remove(selected);
                total-=option.weight();
                var entry=option.structure();
                var type=entry.value();
                attempts.add(entry.unwrapKey().orElseThrow().identifier().getPath());
                var start=type.generate(entry,Level.NETHER,lookup,generator,source,sampler,state,manager,
                    seed,origin,0,heights,type.biomes()::contains);
                if (!start.isValid()) continue;
                return new Selection(start,attempts.toString());
            }
            throw new AssertionError("no valid Nether complex at "+origin);
        };
    }

    private static void trace(StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.NETHER);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.NETHER,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        var holder=structures.getOrThrow(BuiltinStructures.FORTRESS);
        var structure=holder.value();
        var set=lookup.lookupOrThrow(Registries.STRUCTURE_SET)
            .getOrThrow(BuiltinStructureSets.NETHER_COMPLEXES).value();
        var placement=(RandomSpreadStructurePlacement)set.placement();
        int index=featureIndex(lookup,structure);
        Bootstrap.realStdoutPrintln("SET "+structure.step().ordinal()+" "+index+" "+structure.terrainAdaptation());
        for (long seed:new long[]{0,-123456789,Long.MAX_VALUE}) {
            var state=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
            var select=selector(lookup,generator,manager,state,seed,set);
            for (int i=-16;i<16;i++) {
                var origin=placement.getPotentialStructureChunk(seed,i*placement.spacing(),-256);
                var selected=select.apply(origin);
                var start=selected.start();
                boolean fortress=start.getStructure()==structure;
                var box=start.getBoundingBox();
                Bootstrap.realStdoutPrintln("SITE "+seed+" "+origin.x()+" "+origin.z()+" "+selected.attempts()+" "+
                    start.getPieces().size()+" "+(box.minX()>>4)+" "+(box.minZ()>>4)+" "+(box.maxX()>>4)+" "+
                    (box.maxZ()>>4)+" "+(fortress?TemplateDump.nbt(start.createTag(ctx,origin)):"-"));
                if (fortress && ((seed==0 && origin.x()==-126) || (seed<0 && origin.x()==-383) || (seed==Long.MAX_VALUE && origin.x()==-64)))
                    place(lookup,settings.value(),state,generator,ctx,start,seed,origin,structure.step().ordinal(),index);
            }
            if (seed==0) overlap(lookup,settings.value(),state,generator,placement,select,index);
        }
    }

    // Exercise the same reference traversal and the shared feature RNG used
    // by ChunkGenerator for multiple starts of one structure in one chunk.
    private static void overlap(RegistryAccess lookup, NoiseGeneratorSettings settings, RandomState state,
            NoiseBasedChunkGenerator generator, RandomSpreadStructurePlacement placement,
            java.util.function.Function<ChunkPos,Selection> select, int index) throws Exception {
        for (var chunk:List.of(new ChunkPos(-372,-1056),new ChunkPos(-372,-1055),new ChunkPos(-371,-1059),new ChunkPos(1293,-1855))) {
            var refs=new it.unimi.dsi.fastutil.longs.LongOpenHashSet();
            var starts=new HashMap<Long,StructureStart>();
            var area=new BoundingBox(chunk.getMinBlockX(),1,chunk.getMinBlockZ(),chunk.getMaxBlockX(),255,chunk.getMaxBlockZ());
            for (int x=chunk.x()-8;x<=chunk.x()+8;x++) for (int z=chunk.z()-8;z<=chunk.z()+8;z++) {
                var origin=new ChunkPos(x,z);
                if (!origin.equals(placement.getPotentialStructureChunk(0L,x,z))) continue;
                var start=select.apply(origin).start();
                if (!(start.getStructure() instanceof NetherFortressStructure) || !start.getBoundingBox().intersects(area)) continue;
                refs.add(ChunkPos.pack(x,z));
                starts.put(ChunkPos.pack(x,z),start);
            }
            if (refs.size()!=2) throw new AssertionError(refs);
            var level=new Patch(chunk,0L,lookup,settings,state);
            var view=level.access(state,chunk);
            var draws=new WorldgenRandom(new XoroshiroRandomSource(0));
            long seed=draws.setDecorationSeed(0L,chunk.getMinBlockX(),chunk.getMinBlockZ());
            var keys=new StringJoiner(",");
            for (long key:refs) {
                var start=starts.get(key);
                if (keys.length()==0) draws.setFeatureSeed(seed,index,start.getStructure().step().ordinal());
                keys.add(Long.toString(key));
                var first=start.getPieces().getFirst().getBoundingBox();
                var center=first.getCenter().atY(first.minY());
                for (var piece:start.getPieces()) if (piece.getBoundingBox().intersects(area))
                    piece.postProcess(view,null,generator,draws,area,chunk,center);
            }
            if (!level.entities.isEmpty() || !level.lava.isEmpty()) throw new AssertionError("unexpected marker");
            Bootstrap.realStdoutPrintln("OVERLAP "+chunk.x()+" "+chunk.z()+" "+keys+" "+draws.getCount()+" "+
                level.packed(chunk)+" "+positions(level.posts));
        }
    }

    // Replace the CraftBukkit server-facing block adapters only.
    private static boolean chest(ServerLevelAccessor level,BoundingBox box,RandomSource rng,
            BlockPos pos,ResourceKey<LootTable> loot) {
        if (!box.isInside(pos) || level.getBlockState(pos).is(Blocks.CHEST)) return false;
        var state=StructurePiece.reorient(level,pos,Blocks.CHEST.defaultBlockState());
        level.setBlock(pos,state,Block.UPDATE_CLIENTS);
        ((ChestBlockEntity)level.getBlockEntity(pos)).setLootTable(loot,rng.nextLong());
        return true;
    }
    private static final class Left extends NetherFortressPieces.CastleSmallCorridorLeftTurnPiece {
        Left(CompoundTag tag){super(tag);}
        @Override protected boolean createChest(ServerLevelAccessor level,BoundingBox box,RandomSource rng,
                BlockPos pos,ResourceKey<LootTable> loot,BlockState state){return chest(level,box,rng,pos,loot);}
    }
    private static final class Right extends NetherFortressPieces.CastleSmallCorridorRightTurnPiece {
        Right(CompoundTag tag){super(tag);}
        @Override protected boolean createChest(ServerLevelAccessor level,BoundingBox box,RandomSource rng,
                BlockPos pos,ResourceKey<LootTable> loot,BlockState state){return chest(level,box,rng,pos,loot);}
    }
    private static final class Throne extends NetherFortressPieces.MonsterThrone {
        Throne(CompoundTag tag){super(tag);}
        @Override protected void placeCraftSpawner(ServerLevelAccessor level,BlockPos pos,org.bukkit.entity.EntityType type,int flags) {
            if (type!=org.bukkit.entity.EntityType.BLAZE) throw new AssertionError(type);
            level.setBlock(pos,Blocks.SPAWNER.defaultBlockState(),flags);
            ((SpawnerBlockEntity)level.getBlockEntity(pos)).setEntityId(net.minecraft.world.entity.EntityTypes.BLAZE,new LegacyRandomSource(0));
        }
    }

    static final class Patch extends TemplateDump.Patch {
        final LevelHeightAccessor heights=LevelHeightAccessor.create(0,256);
        final PalettedContainerFactory palettes;
        final List<BlockPos> posts=new ArrayList<>();
        final List<BlockPos> lava=new ArrayList<>();
        final RandomState random;
        final NoiseGeneratorSettings settings;
        final Aquifer.FluidPicker picker;
        final Map<ChunkPos,BlockState[]> terrain=new HashMap<>();
        Patch(ChunkPos origin,long seed,RegistryAccess lookup,NoiseGeneratorSettings settings,RandomState random) throws Exception {
            super(origin,seed,0,lookup);
            this.settings=settings;
            this.random=random;
            var method=NoiseBasedChunkGenerator.class.getDeclaredMethod("createFluidPicker",NoiseGeneratorSettings.class);
            method.setAccessible(true);
            picker=(Aquifer.FluidPicker)method.invoke(null,settings);
            var biomes=lookup.lookupOrThrow(Registries.BIOME);
            var ids=new IdMapper<Holder<Biome>>();
            biomes.listElements().forEach(ids::add);
            palettes=new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
                Blocks.AIR.defaultBlockState(),null,Strategy.createForBiomes(ids),biomes.getOrThrow(Biomes.PLAINS),null,null);
        }
        BlockState[] base(ChunkPos chunk) {
            int x=chunk.getMinBlockX(), z=chunk.getMinBlockZ();
            var volume=new DensityVolume(16,128,16,x,0,z);
            var result=new BlockState[16*16*128];
            try (var noise=new NoiseChunk(random,null,settings,picker,net.minecraft.world.level.levelgen.blending.Blender.empty(),volume);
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
        String packed(ChunkPos chunk) throws IOException {
            var bytes=new ByteArrayOutputStream();
            try (var out=new DataOutputStream(new java.util.zip.DeflaterOutputStream(bytes))) {
                var p=new BlockPos.MutableBlockPos();
                for(int z=0;z<16;z++) for(int x=0;x<16;x++) for(int y=0;y<256;y++)
                    out.writeInt(Block.getId(get(p.set(chunk.getMinBlockX()+x,y,chunk.getMinBlockZ()+z))));
            }
            return HexFormat.of().formatHex(bytes.toByteArray());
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
        @Override WorldGenLevel access(RandomState state,ChunkPos chunk) {
            var proto=new ProtoChunk(chunk,UpgradeData.EMPTY,heights,palettes,null) {
                @Override public void markPosForPostProcessing(BlockPos pos) {
                    posts.add(pos.immutable());
                    super.markPosForPostProcessing(pos);
                }
            };
            return (WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class},(proxy,method,args)->switch(method.getName()) {
                    case "getMinY" -> 0;
                    case "getMaxY" -> 255;
                    case "getChunk" -> proto;
                    case "registryAccess" -> lookup;
                    case "holderLookup" -> {
                        if (args[0]!=Registries.BLOCK) throw new AssertionError(args[0]);
                        yield lookup.lookupOrThrow(Registries.BLOCK);
                    }
                    case "getBlockEntity" -> entities.get((BlockPos)args[0]);
                    case "getBlockState" -> get((BlockPos)args[0]);
                    case "getFluidState" -> get((BlockPos)args[0]).getFluidState();
                    case "setBlock" -> set((BlockPos)args[0],(BlockState)args[1]);
                    case "scheduleTick" -> {
                        if (args[1]!=net.minecraft.world.level.material.Fluids.LAVA || (int)args[2]!=0) throw new AssertionError(args[1]);
                        lava.add(((BlockPos)args[0]).immutable());
                        yield null;
                    }
                    default -> throw new AssertionError(method);
                });
        }
    }
    static String positions(List<BlockPos> points) {
        var row=new StringJoiner(" ");
        for(var p:points) row.add(p.getX()+","+p.getY()+","+p.getZ());
        points.clear();
        return row.toString();
    }

    static List<StructurePiece> pieces(StructureStart start,StructurePieceSerializationContext ctx) {
        var pieces=new ArrayList<StructurePiece>();
        for(var p:start.getPieces()) pieces.add(switch(p) {
            case NetherFortressPieces.CastleSmallCorridorLeftTurnPiece l -> new Left(p.createTag(ctx));
            case NetherFortressPieces.CastleSmallCorridorRightTurnPiece r -> new Right(p.createTag(ctx));
            case NetherFortressPieces.MonsterThrone m -> new Throne(p.createTag(ctx));
            default -> p;
        });
        return pieces;
    }

    private static void place(RegistryAccess lookup,NoiseGeneratorSettings settings,RandomState state,
            NoiseBasedChunkGenerator generator,StructurePieceSerializationContext ctx,StructureStart start,
            long seed,ChunkPos origin,int step,int index) throws Exception {
        var level=new Patch(origin,seed,lookup,settings,state);
        var pieces=pieces(start,ctx);
        var result=new StructureStart(start.getStructure(),origin,0,new PiecesContainer(pieces));
        var box=start.getBoundingBox();
        for (int z=box.minZ()>>4;z<=box.maxZ()>>4;z++) for(int x=box.minX()>>4;x<=box.maxX()>>4;x++){
            if(Math.abs(x-origin.x())>8 || Math.abs(z-origin.z())>8) continue;
            var chunk=new ChunkPos(x,z);
            var area=new BoundingBox(chunk.getMinBlockX(),1,chunk.getMinBlockZ(),chunk.getMaxBlockX(),255,chunk.getMaxBlockZ());
            var view=level.access(state,chunk);
            var rng=new WorldgenRandom(new XoroshiroRandomSource(0));
            var decoration=rng.setDecorationSeed(seed,x<<4,z<<4);
            rng.setFeatureSeed(decoration,index,step);
            for(var p:pieces) if(p.getBoundingBox().intersects(area))
                p.postProcess(view,null,generator,rng,area,chunk,BlockPos.ZERO);
            var entities=new StringJoiner(" ");
            for(var e:level.entities.entrySet()) if (area.isInside(e.getKey()))
                entities.add(TemplateDump.nbt(e.getValue().saveWithFullMetadata(lookup)));
            Bootstrap.realStdoutPrintln("SLICE "+x+" "+z+" "+rng.getCount()+" "+level.checksum(chunk));
            Bootstrap.realStdoutPrintln("POSTS "+positions(level.posts));
            Bootstrap.realStdoutPrintln("LAVA "+positions(level.lava));
            Bootstrap.realStdoutPrintln("ENTITIES "+entities);
        }
        Bootstrap.realStdoutPrintln("FINAL "+TemplateDump.nbt(result.createTag(ctx,origin)));
    }
    // Capture only the fixed geometry, leaving support depth, random end
    // fillers, loot, spawners and neighboring chest checks for the runtime.
    private static JsonArray cell(BlockPos pos, int state) {
        var r=new JsonArray();
        r.add(pos.getX()); r.add(pos.getY()); r.add(pos.getZ()); r.add(state);
        return r;
    }

    private static void export(Path target,StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var root=new JsonObject();
        var pool=lookup.lookupOrThrow(Registries.TEMPLATE_POOL)
            .getOrThrow(net.minecraft.data.worldgen.BastionPieces.START).value();
        var centers=new JsonArray();
        for(var entry:pool.getTemplates()) {
            if(entry.getSecond()!=1) throw new AssertionError("unexpected bastion pool weight");
            var element=entry.getFirst();
            var offsets=new JsonArray();
            for(var rotation:Rotation.values()) {
                var box=element.getBoundingBox(manager,new BlockPos(0,33,0),rotation);
                // Divide by two only after adding the real (possibly negative)
                // origin. The jigsaw start uses Java integer division.
                offsets.add(box.minX()+box.maxX());
                offsets.add(box.minZ()+box.maxZ());
            }
            centers.add(offsets);
        }
        root.add("bastions",centers);
        var ids=new IdMapper<Holder<Biome>>();
        var biomes=lookup.lookupOrThrow(Registries.BIOME);
        biomes.listElements().forEach(ids::add);
        var palettes=new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
            Blocks.AIR.defaultBlockState(),null,Strategy.createForBiomes(ids),biomes.getOrThrow(Biomes.PLAINS),null,null);
        var chunk=new ProtoChunk(new ChunkPos(0,0),UpgradeData.EMPTY,LevelHeightAccessor.create(-64,384),palettes,null);
        var data=new JsonObject();
        var palette=new LinkedHashMap<BlockState,Integer>();
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var area=new BoundingBox(-32,-32,-32,32,32,32);
        for(var type:List.of(
                StructurePieceType.NETHER_FORTRESS_BRIDGE_CROSSING,
                StructurePieceType.NETHER_FORTRESS_BRIDGE_STRAIGHT,
                StructurePieceType.NETHER_FORTRESS_ROOM_CROSSING,
                StructurePieceType.NETHER_FORTRESS_STAIRS_ROOM,
                StructurePieceType.NETHER_FORTRESS_MONSTER_THRONE,
                StructurePieceType.NETHER_FORTRESS_CASTLE_ENTRANCE,
                StructurePieceType.NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR,
                StructurePieceType.NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR_CROSSING,
                StructurePieceType.NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR_RIGHT_TURN,
                StructurePieceType.NETHER_FORTRESS_CASTLE_SMALL_CORRIDOR_LEFT_TURN,
                StructurePieceType.NETHER_FORTRESS_CASTLE_CORRIDOR_STAIRS,
                StructurePieceType.NETHER_FORTRESS_CASTLE_CORRIDOR_T_BALCONY,
                StructurePieceType.NETHER_FORTRESS_CASTLE_STALK_ROOM)) {
            var tag=new CompoundTag();
            tag.putIntArray("BB",new int[]{0,0,0,18,18,18});
            tag.putInt("O",-1);
            tag.putBoolean("Chest",false);
            tag.putBoolean("Mob",true);
            var piece=type.load(ctx,tag);
            var cells=new JsonArray();
            var level=(WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class},(proxy,method,args)->switch(method.getName()) {
                    case "setBlock" -> {
                        var state=(BlockState)args[1];
                        cells.add(cell((BlockPos)args[0],palette.computeIfAbsent(state,k->palette.size())));
                        yield true;
                    }
                    case "getBlockState" -> {
                        // fillColumnDown stops immediately above solid ground.
                        var p=(BlockPos)args[0];
                        if(p.getY()!=-1) throw new AssertionError(p);
                        cells.add(cell(p,-1));
                        yield Blocks.BEDROCK.defaultBlockState();
                    }
                    case "getFluidState" -> net.minecraft.world.level.material.Fluids.EMPTY.defaultFluidState();
                    case "getChunk" -> chunk;
                    case "scheduleTick" -> null;
                    default -> throw new AssertionError(method);
                });
            piece.postProcess(level,null,null,new LegacyRandomSource(0L),area,new ChunkPos(0,0),BlockPos.ZERO);
            data.add(piece.createTag(ctx).getStringOr("id",""),cells);
        }
        root.add("pieces",data);
        var states=new JsonArray();
        for(var state:palette.keySet()) {
            var row=new JsonArray();
            var mirrored=state.mirror(Mirror.LEFT_RIGHT);
            for(var s:List.of(mirrored,mirrored.rotate(Rotation.CLOCKWISE_90),state,state.rotate(Rotation.CLOCKWISE_90)))
                row.add(Block.getId(s));
            states.add(row);
        }
        root.add("states",states);
        Files.createDirectories(target.toAbsolutePath().getParent());
        Path temp=Files.createTempFile(target.toAbsolutePath().getParent(),"fortresses-",".tmp");
        try {
            var checksum=new CRC32();
            try (var out=new DataOutputStream(new CheckedOutputStream(new BufferedOutputStream(Files.newOutputStream(temp)),checksum))) {
                out.writeBytes("RFRT");
                out.writeInt(1);
                var version=net.minecraft.SharedConstants.getCurrentVersion();
                out.writeInt(version.protocolVersion());
                out.writeInt(version.dataVersion().version());
                out.write(root.toString().getBytes(StandardCharsets.UTF_8));
                out.writeInt((int)checksum.getValue());
            }
            Files.move(temp,target,StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
    }
}
