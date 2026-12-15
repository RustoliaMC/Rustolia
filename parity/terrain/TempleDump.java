import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.io.*;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.*;
import net.minecraft.resources.*;
import net.minecraft.server.*;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.RandomSource;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.densityfunction.SamplerContext;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.pieces.*;
import net.minecraft.world.level.levelgen.structure.structures.*;
import net.minecraft.world.level.storage.loot.LootTable;

public final class TempleDump {
    // Export only the local geometry. Keep dynamic material choices and
    // terrain-dependent operations symbolic, including overwritten writes
    // that still advance the piece RNG. No snapshot contains world chunks.
    private record Cell(String op, int x, int y, int z, BlockState state) {}
    private static final class Geometry {
        final List<Cell> cells = new ArrayList<>();
        final List<BlockPos> sand = new ArrayList<>();
        void add(String op,int x,int y,int z,BlockState state) {
            cells.add(new Cell(op,x,y,z,state));
        }
    }

    private static final BoundingBox ALL = new BoundingBox(-64,-64,-64,64,319,64);
    private static final class CaptureJungle extends JungleTemplePiece {
        private final Geometry data = new Geometry();
        CaptureJungle() { super(new LegacyRandomSource(0),0,0); }
        @Override protected boolean updateAverageGroundHeight(LevelAccessor l,BoundingBox b,int offset) {
            return true;
        }
        @Override protected void generateBox(WorldGenLevel l, BoundingBox b, int x0,int y0,int z0,
                int x1,int y1,int z1,boolean skip,RandomSource rng, StructurePiece.BlockSelector selector) {
            if (skip || !selector.getClass().getSimpleName().equals("MossStoneSelector")) throw new AssertionError();
            for (int y=y0;y<=y1;y++) for (int x=x0;x<=x1;x++) for (int z=z0;z<=z1;z++)
                data.add("moss",x,y,z,Blocks.COBBLESTONE.defaultBlockState());
        }
        @Override protected void placeBlock(WorldGenLevel l,BlockState state,int x,int y,int z,BoundingBox b) {
            data.add("state",x,y,z,state);
        }
        @Override protected boolean createChest(WorldGenLevel l,BoundingBox b,RandomSource rng,
                int x,int y,int z,ResourceKey<LootTable> loot) {
            data.add("chest",x,y,z,Blocks.CHEST.defaultBlockState());
            return true;
        }
        @Override protected boolean createDispenser(WorldGenLevel l,BoundingBox b,RandomSource rng,
                int x,int y,int z,Direction facing,ResourceKey<LootTable> loot) {
            data.add("dispenser",x,y,z,Blocks.DISPENSER.defaultBlockState().setValue(DispenserBlock.FACING,facing));
            return true;
        }
    }

    private static final class CaptureDesert extends DesertPyramidPiece {
        private final Geometry data = new Geometry();
        private boolean skipAir;
        CaptureDesert() {
            super(new LegacyRandomSource(0),0,0);
            setOrientation(Direction.SOUTH);
        }
        @Override protected boolean updateHeightPositionToLowestGroundHeight(LevelAccessor l,int offset) {
            return true;
        }
        @Override protected void generateBox(WorldGenLevel l,BoundingBox b,int x0,int y0,int z0,
                int x1,int y1,int z1,BlockState edge,BlockState inner,boolean skip) {
            skipAir = skip;
            super.generateBox(l,b,x0,y0,z0,x1,y1,z1,edge,inner,false);
            skipAir = false;
        }
        @Override protected void placeBlock(WorldGenLevel l,BlockState state,int x,int y,int z,BoundingBox b) {
            data.add(skipAir ? "solid" : "state",x,y,z,state);
        }
        @Override protected void fillColumnDown(WorldGenLevel l,BlockState state,int x,int y,int z,BoundingBox b) {
            data.add("column",x,y,z,state);
        }
        @Override protected boolean createChest(WorldGenLevel l,BoundingBox b,RandomSource rng,
                int x,int y,int z,ResourceKey<LootTable> loot) {
            data.add("chest",x,y,z,Blocks.CHEST.defaultBlockState());
            return true;
        }
        Geometry capture(boolean high) {
            var rng = new LegacyRandomSource(0) {
                @Override public boolean nextBoolean() {return high;}
                @Override public float nextFloat() {return high ? 0.99f : 0f;}
            };
            var level=(WorldGenLevel)Proxy.newProxyInstance(WorldGenLevel.class.getClassLoader(),
                new Class<?>[]{WorldGenLevel.class},(proxy,method,args) -> switch(method.getName()) {
                    case "getSeed" -> 0L;
                    case "getRandom" -> rng;
                    default -> throw new AssertionError(method);
                });
            postProcess(level,null,null,rng,ALL,new ChunkPos(0,0),BlockPos.ZERO);
            for (var p:getPotentialSuspiciousSandWorldPositions()) data.sand.add(p.offset(0,-64,0));
            return data;
        }
    }

    private static JsonArray point(BlockPos p) {
        var result = new JsonArray();
        result.add(p.getX()); result.add(p.getY()); result.add(p.getZ());
        return result;
    }

    private static JsonObject encode(Geometry low, Geometry high) {
        if (low.cells.size()!=high.cells.size() || !low.sand.equals(high.sand)) throw new AssertionError();
        var palette = new LinkedHashMap<BlockState,Integer>();
        var cells = new JsonArray();
        int variants = 0;
        for (int i=0;i<low.cells.size();i++) {
            Cell a=low.cells.get(i), b=high.cells.get(i);
            String op=a.op;
            if (!a.equals(b)) {
                if (a.x!=b.x || a.y!=b.y || a.z!=b.z || !op.equals("state")
                        || !b.op.equals(op) || !Set.of(a.state.getBlock(),b.state.getBlock()).equals(Set.of(Blocks.SAND,Blocks.SANDSTONE))) {
                    throw new AssertionError("unexpected variant "+a+" "+b);
                }
                op = switch (variants++) {case 0,1 -> "variant"; default -> "roof";};
            }
            var row = new JsonArray();
            row.add(op); row.add(a.x); row.add(a.y); row.add(a.z);
            row.add(palette.computeIfAbsent(a.state,s->palette.size()));
            if (a.state!=b.state) row.add(palette.computeIfAbsent(b.state,s->palette.size()));
            cells.add(row);
        }
        if (variants!=0 && variants!=27) throw new AssertionError("unexpected dynamic material count");
        var states = new JsonArray();
        for (BlockState state:palette.keySet()) {
            var row=new JsonArray();
            var mirrored=state.mirror(Mirror.LEFT_RIGHT);
            for (BlockState s:List.of(state,state.rotate(Rotation.CLOCKWISE_90),mirrored,mirrored.rotate(Rotation.CLOCKWISE_90)))
                row.add(Block.getId(s));
            row.add(StructurePiece.SHAPE_CHECK_BLOCKS.contains(state.getBlock()));
            states.add(row);
        }
        var sand=new JsonArray();
        low.sand.forEach(p->sand.add(point(p)));
        var data=new JsonObject();
        data.add("states",states); data.add("cells",cells); data.add("sand",sand);
        return data;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var jungle = new CaptureJungle();
        jungle.postProcess(null,null,null,new LegacyRandomSource(0),ALL,new ChunkPos(0,0),BlockPos.ZERO);
        var root = new JsonObject();
        root.add("jungle",encode(jungle.data,jungle.data));
        root.add("desert",encode(new CaptureDesert().capture(false),new CaptureDesert().capture(true)));
        if (args.length>1) trace();
        Path target = Path.of(args[0]);
        Files.createDirectories(target.getParent());
        Path temp = Files.createTempFile(target.getParent(), "temples-", ".tmp");
        try {
            var checksum = new CRC32();
            try (var out = new DataOutputStream(new CheckedOutputStream(new BufferedOutputStream(
                    Files.newOutputStream(temp)), checksum))) {
                out.writeBytes("RTMP");
                out.writeInt(1);
                var version = SharedConstants.getCurrentVersion();
                out.writeInt(version.protocolVersion());
                out.writeInt(version.dataVersion().version());
                out.write(root.toString().getBytes(StandardCharsets.UTF_8));
                out.writeInt((int)checksum.getValue());
            }
            Files.move(temp, target, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
    }

    private static String nbt(CompoundTag tag) throws IOException {
        var out=new ByteArrayOutputStream();
        NbtIo.writeAnyTag(tag,new DataOutputStream(out));
        return HexFormat.of().formatHex(out.toByteArray());
    }

    private static void trace() throws Exception {
        var layers=RegistryLayer.createRegistryAccess();
        try (var resources=new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var tags=TagLoader.loadTagsForExistingRegistries(resources,layers.getLayer(RegistryLayer.STATIC),Cause.INITIAL);
            var lookups=TagLoader.buildUpdatedLookups(layers.getAccessForLoading(RegistryLayer.WORLD),tags);
            var world=RegistryDataLoader.load(resources,lookups,RegistryDataLoader.WORLD_REGISTRIES,
                Runnable::run,Cause.INITIAL).join();
            tags.forEach(Registry.PendingTags::apply);
            layers=layers.replaceFrom(RegistryLayer.WORLD,world);
        }
        var lookup=layers.compositeAccess();
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.OVERWORLD);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        for (long seed:new long[]{0L,-123456789L,Long.MAX_VALUE}) {
            var random=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
            var sampler=random.createClimateSampler(SamplerContext.EMPTY_UNCACHED);
            int[] coords = seed==0L ? new int[]{-731,-4078,-3866,-4046,2502,-4055,1556,-4010,
                    562,-4091,2630,-4091,2697,-4076,822,-4061}
                : seed<0 ? new int[]{-467,-4079,-2826,-4064,1354,-4010,1365,-3993,
                    1539,-4073,1651,-4084,2583,-4093,2666,-4060}
                : new int[]{-3454,-4081,-3416,-4090,-2801,-4083,-2711,-4088,
                    -2473,-4073,3636,-4089,-3828,-4058,-3736,-4049};
            for (int i=0;i<coords.length;i+=2) {
                boolean desert=i>=8;
                var holder=structures.getOrThrow(desert ? BuiltinStructures.DESERT_PYRAMID : BuiltinStructures.JUNGLE_TEMPLE);
                var origin=new ChunkPos(coords[i],coords[i+1]);
                var structure=holder.value();
                int step=structure.step().ordinal();
                int index=0;
                for (var s:structures) {
                    if (s==structure) break;
                    if (s.step()==structure.step()) index++;
                }
                var start=structure.generate(holder,Level.OVERWORLD,lookup,generator,source,sampler,random,
                    null,seed,origin,0,LevelHeightAccessor.create(-64,384),structure.biomes()::contains);
                if (!start.isValid()) throw new AssertionError("invalid "+origin);
                Bootstrap.realStdoutPrintln("TEMPLE "+(desert?"desert":"jungle")+" "+seed+" "+origin.x()+" "
                    +origin.z()+" "+nbt(start.createTag(ctx,origin)));
                var tag=start.getPieces().getFirst().createTag(ctx);
                for (int variant=0;variant<3;variant++) {
                    var level=new Patch(origin,seed,variant);
                    StructurePiece piece=desert ? new Desert(tag,level) : new Jungle(tag,level);
                    var pieces=new PiecesContainer(List.of(piece));
                    var result=new StructureStart(structure,origin,0,pieces);
                    for (int j=0;j<(desert?4:1);j++) {
                        var chunk=new ChunkPos(origin.x()+(j&1),origin.z()+(j>>1));
                        var area=new BoundingBox(chunk.getMinBlockX(),-63,chunk.getMinBlockZ(),
                            chunk.getMaxBlockX(),319,chunk.getMaxBlockZ());
                        var view=level.access(random,chunk);
                        var draws=new WorldgenRandom(new XoroshiroRandomSource(0L));
                        long decoration=draws.setDecorationSeed(seed,chunk.getMinBlockX(),chunk.getMinBlockZ());
                        draws.setFeatureSeed(decoration,index,step);
                        piece.postProcess(view,null,generator,draws,area,chunk,BlockPos.ZERO);
                        structure.afterPlace(view,null,generator,draws,area,chunk,pieces);
                        var entities=new StringJoiner(" ");
                        for (var e:level.entities.entrySet()) {
                            if (area.isInside(e.getKey())) entities.add(nbt(e.getValue().saveWithFullMetadata(lookup)));
                        }
                        Bootstrap.realStdoutPrintln("SLICE "+variant+" "+j+" "+level.checksum(j)+" "
                            +draws.getCount()+" "+nbt(result.createTag(ctx,origin))+" "+entities);
                    }
                }
            }
        }
    }

    // These independent reference pieces only replace the live Bukkit
    // container adapters. All geometric operations run in the compiled game.
    private static final class Jungle extends JungleTemplePiece {
        final Patch patch;
        Jungle(CompoundTag tag,Patch p) {super(tag);patch=p;}
        @Override protected boolean createChest(ServerLevelAccessor l,BoundingBox b,RandomSource rng,
                BlockPos p,ResourceKey<LootTable> loot,BlockState state) {
            return patch.chest(l,b,rng,p,loot);
        }
        @Override protected boolean createDispenser(WorldGenLevel l,BoundingBox b,RandomSource rng,
                int x,int y,int z,Direction facing,ResourceKey<LootTable> loot) {
            BlockPos pos=getWorldPos(x,y,z).immutable();
            if (!b.isInside(pos) || l.getBlockState(pos).is(Blocks.DISPENSER)) return false;
            var state=Blocks.DISPENSER.defaultBlockState().setValue(DispenserBlock.FACING,facing)
                .mirror(getMirror()).rotate(getRotation());
            l.setBlock(pos,state,Block.UPDATE_CLIENTS);
            var entity=new DispenserBlockEntity(pos,state);
            entity.setLootTable(loot,rng.nextLong());
            patch.entities.put(pos,entity);
            return true;
        }
    }

    private static final class Desert extends DesertPyramidPiece {
        final Patch patch;
        Desert(CompoundTag tag,Patch p) {super(tag);patch=p;}
        @Override protected boolean createChest(ServerLevelAccessor l,BoundingBox b,RandomSource rng,
                BlockPos p,ResourceKey<LootTable> loot,BlockState state) {
            return patch.chest(l,b,rng,p,loot);
        }
    }

    private static final class Patch {
        final BlockState[] cells=new BlockState[32*32*384];
        final Map<BlockPos,BlockEntity> entities=new TreeMap<>();
        final int x0,z0;
        final long seed;
        Patch(ChunkPos origin,long seed,int variant) {
            this.seed=seed;
            x0=origin.getMinBlockX();
            z0=origin.getMinBlockZ();
            Arrays.fill(cells,Blocks.AIR.defaultBlockState());
            for (int z=0;z<32;z++) for (int x=0;x<32;x++) {
                int top=switch(variant) {
                    case 0 -> 65;
                    case 1 -> 68+(x+3*z)%11;
                    default -> 316;
                };
                for (int y=top-17;y<=top;y++) {
                    if (variant==1 && y<68 && (x+y+z)%5==1) continue;
                    cells[(x+32*z)*384+y+64]=Blocks.DIRT.defaultBlockState();
                }
                if (variant==1) cells[(x+32*z)*384+64+81]=Blocks.OAK_LEAVES.defaultBlockState();
            }
        }
        int index(BlockPos p) {
            int x=p.getX()-x0, z=p.getZ()-z0;
            if (x<0||x>=32||z<0||z>=32) throw new AssertionError("outside patch "+p);
            return (x+32*z)*384+64+p.getY();
        }
        BlockState get(BlockPos p) {
            return cells[index(p)];
        }
        boolean set(BlockPos p,BlockState state) {
            cells[index(p)]=state;
            entities.remove(p);
            return true;
        }
        boolean chest(ServerLevelAccessor l,BoundingBox b,RandomSource rng,BlockPos p,ResourceKey<LootTable> loot) {
            if (!b.isInside(p) || get(p).is(Blocks.CHEST)) return false;
            var state=StructurePiece.reorient(l,p,Blocks.CHEST.defaultBlockState());
            set(p,state);
            var entity=new ChestBlockEntity(p.immutable(),state);
            entity.setLootTable(loot,rng.nextLong());
            entities.put(p.immutable(),entity);
            return true;
        }
        long checksum(int j) {
            CRC32 crc=new CRC32();
            for (int z=0;z<16;z++) for (int x=0;x<16;x++) {
                int start=(x+16*(j&1)+32*(z+16*(j>>1)))*384;
                for (int y=0;y<384;y++) {
                    int id=Block.getId(cells[start+y]);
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
                    case "getMinY" -> -64;
                    case "getMaxY" -> 319;
                    case "getSeed" -> seed;
                    case "getRandom" -> random;
                    case "getBlockState" -> get((BlockPos)args[0]);
                    case "getFluidState" -> get((BlockPos)args[0]).getFluidState();
                    case "setBlock" -> set((BlockPos)args[0],(BlockState)args[1]);
                    case "getBlockEntity" -> {
                        var pos=((BlockPos)args[0]).immutable();
                        if (!get(pos).is(Blocks.SUSPICIOUS_SAND)) throw new AssertionError(pos);
                        yield Optional.of(entities.computeIfAbsent(pos,p->new BrushableBlockEntity(p,get(p))));
                    }
                    case "getHeightmapPos" -> {
                        var type=(Heightmap.Types)args[0];
                        var p=(BlockPos)args[1];
                        int y=319;
                        while (y>=-64&&!type.isOpaque().test(get(p.atY(y)))) y--;
                        yield p.atY(y+1);
                    }
                    default -> throw new AssertionError(method);
                });
        }
    }
}
