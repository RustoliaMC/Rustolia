import io.canvasmc.canvas.threadedregions.CanvasRegionizedWorldData;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import it.unimi.dsi.fastutil.longs.LongOpenHashSet;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.attribute.EnvironmentAttributes;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.level.block.*;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityFluidInteraction;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.status.ChunkStatus;
import net.minecraft.world.phys.Vec3;
import net.minecraft.tags.FluidTags;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.level.material.*;
import net.minecraft.world.level.redstone.NeighborUpdater;
import net.minecraft.world.ticks.*;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.block.FluidLevelChangeEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Run FlowingFluid.tick on the real compiled block states and real
 * LevelChunkTicks. An isolated Level supplies a sparse block view. */
public class FluidTrace {
    static final BlockPos ORIGIN = new BlockPos(-17,65,47);
    static final BlockState AIR = Blocks.AIR.defaultBlockState();
    static final BlockState STONE = Blocks.STONE.defaultBlockState();
    static final BlockState WATER = Blocks.WATER.defaultBlockState();
    static final BlockState LAVA = Blocks.LAVA.defaultBlockState();
    static final List<Fluid> TYPES = List.of(Fluids.WATER, Fluids.FLOWING_WATER, Fluids.LAVA, Fluids.FLOWING_LAVA);
    static int id(BlockState state) { return Block.BLOCK_STATE_REGISTRY.getId(state); }
    static void write(DataOutputStream out, BlockPos pos) throws IOException {
        out.writeInt(pos.getX()); out.writeInt(pos.getY()); out.writeInt(pos.getZ());
    }
    record Change(BlockPos pos, BlockState old, BlockState value) {}
    final HashMap<BlockPos, BlockState> blocks = new HashMap<>();
    final ArrayList<Change> changes = new ArrayList<>();
    final ArrayList<BlockPos> fizz = new ArrayList<>();
    final ServerLevel level = mock(ServerLevel.class);
    final LegacyRandomSource random = new LegacyRandomSource(900);
    LevelChunkTicks<Fluid> ticks;
    int ceiling;
    int order;
    boolean fastLava;
    boolean waterSource;
    boolean lavaSource;

    FluidTrace() {
        var server = mock(CraftServer.class);
        var plugins = mock(PluginManager.class);
        when(server.getPluginManager()).thenReturn(plugins);
        when(level.getCraftServer()).thenReturn(server);
        when(level.getMinecraftWorld()).thenReturn(level);
        var rules = mock(GameRules.class);
        when(rules.get(GameRules.WATER_SOURCE_CONVERSION)).thenAnswer(c -> waterSource);
        when(rules.get(GameRules.LAVA_SOURCE_CONVERSION)).thenAnswer(c -> lavaSource);
        when(level.getGameRules()).thenReturn(rules);
        var environment = mock(EnvironmentAttributeSystem.class);
        when(environment.getDimensionValue(EnvironmentAttributes.FAST_LAVA)).thenAnswer(c -> fastLava);
        when(level.environmentAttributes()).thenReturn(environment);
        var region = mock(RegionizedWorldData.class);
        var canvas = mock(CanvasRegionizedWorldData.class);
        canvas.slopeDistanceCacheVisited = new LongOpenHashSet();
        canvas.slopeDistanceCacheQueue = new FlowingFluid.SlopeDistanceNodeDeque();
        when(region.getCanvasWorldData()).thenReturn(canvas);
        when(level.getCurrentWorldData()).thenReturn(region);
        var config = mock(WorldConfiguration.class);
        config.environment = config.new Environment();
        when(level.paperConfig()).thenReturn(config);
        when(level.getRandom()).thenReturn(random);
        when(level.getBlockState(any())).thenAnswer(c -> get(c.getArgument(0)));
        when(level.getBlockStateIfLoaded(any())).thenAnswer(c -> loaded(c.getArgument(0)));
        when(level.getFluidState(any())).thenAnswer(c -> get(c.getArgument(0)).getFluidState());
        when(level.getFluidIfLoaded(any())).thenAnswer(c -> {
            var state = loaded(c.getArgument(0));
            return state == null ? null : state.getFluidState();
        });
        when(level.setBlockAndUpdate(any(),any())).thenAnswer(c -> set(c.getArgument(0), c.getArgument(1)));
        doAnswer(c -> {
            ticks.schedule(new ScheduledTick<>(c.<Fluid>getArgument(1),c.getArgument(0),c.<Integer>getArgument(2),order++));
            return null;
        }).when(level).scheduleTick(any(), any(Fluid.class), anyInt());
        doAnswer(c -> {
            fizz.add(c.<BlockPos>getArgument(1).immutable());
            return null;
        }).when(level).levelEvent(eq(LevelEvent.LAVA_FIZZ),any(),anyInt());
    }

    BlockState get(BlockPos pos) {
        // Ordinary BlockGetter calls see no fluid beyond this view.
        if (pos.getX()>ceiling) return AIR;
        return blocks.getOrDefault(pos, pos.getY()<65 ? STONE : AIR);
    }
    BlockState loaded(BlockPos pos) {return pos.getX()<=ceiling ? get(pos) : null;}
    boolean set(BlockPos pos, BlockState state) {
        BlockState old = get(pos);
        if (state == old) return false;
        blocks.put(pos.immutable(),state);
        changes.add(new Change(pos.immutable(),old,state));
        if (state.getBlock() != old.getBlock() && state.getBlock() instanceof LiquidBlock) {
            state.onPlace(level,pos,old,false);
        }
        for (var direction : NeighborUpdater.UPDATE_ORDER) {
            BlockPos next = pos.relative(direction);
            var neighbor = loaded(next);
            if (neighbor!=null && neighbor.getBlock() instanceof LiquidBlock) {
                neighbor.handleNeighborChanged(level,next,old.getBlock(),null,false);
            }
        }
        for (var direction : new Direction[]{Direction.WEST,Direction.EAST,Direction.NORTH,Direction.SOUTH,Direction.DOWN,Direction.UP}) {
            BlockPos next = pos.relative(direction);
            var neighbor = loaded(next);
            if (neighbor!=null && !neighbor.getFluidState().isEmpty()) {
                neighbor.updateShape(level,level,next,direction.getOpposite(),pos,state,random);
            }
        }
        return true;
    }

    void setup(int index) {
        blocks.clear(); changes.clear(); fizz.clear();
        order = 0;
        ticks = new LevelChunkTicks<>();
        random.setSeed(900+index);
        ceiling = index%11==0 && index>=20 ? ORIGIN.getX() : Integer.MAX_VALUE;
        fastLava = index%4==1;
        waterSource = index%8!=4;
        lavaSource = index%8==5;
        blocks.put(ORIGIN,WATER);
        var p=ORIGIN;
        switch (index) {
            case 0 -> {}
            case 1 -> blocks.put(p.below(),AIR);
            case 2 -> blocks.put(p,WATER.setValue(LiquidBlock.LEVEL,4));
            case 3,4 -> {
                blocks.put(p,WATER.setValue(LiquidBlock.LEVEL,5));
                blocks.put(p.north(),WATER);
                blocks.put(p.east(),WATER);
            }
            case 5,6 -> {
                blocks.put(p,LAVA.setValue(LiquidBlock.LEVEL,6));
                blocks.put(p.north(),LAVA);
                blocks.put(p.east(),LAVA);
            }
            case 7 -> { blocks.put(p,LAVA); blocks.put(p.below(),WATER); }
            case 8 -> {
                blocks.put(p,WATER.setValue(LiquidBlock.LEVEL,8));
                blocks.put(p.above(),WATER);
                blocks.put(p.south(),STONE);
                blocks.put(p.north(),WATER.setValue(LiquidBlock.LEVEL,4));
                blocks.put(p.east().below(),WATER);
            }
            case 9,10 -> blocks.put(p,LAVA);
            case 11 -> {
                blocks.put(p.below(),AIR);
                blocks.put(p.north(),WATER);
                blocks.put(p.south(),WATER);
                blocks.put(p.west(),WATER);
            }
            case 12 -> {
                blocks.put(p,WATER.setValue(LiquidBlock.LEVEL,1));
                blocks.put(p.above(),WATER);
                blocks.put(p.below(),AIR);
            }
            case 13 -> {
                blocks.put(p,Blocks.OAK_SLAB.defaultBlockState().setValue(BlockStateProperties.WATERLOGGED,true));
                blocks.put(p.below(),AIR);
            }
            case 14 -> {
                blocks.put(p.north(),Blocks.OAK_SLAB.defaultBlockState());
                blocks.put(p.north().east(),WATER);
            }
            case 15 -> {blocks.put(p,LAVA); blocks.put(p.north(2),WATER);}
            case 16 -> {
                blocks.put(p,LAVA);
                blocks.put(p.north().below(),Blocks.SOUL_SOIL.defaultBlockState());
                blocks.put(p.north(2),Blocks.BLUE_ICE.defaultBlockState());
            }
            case 17 -> blocks.put(p.east(2).below(),AIR);
            case 18 -> {
                blocks.put(p.west(2).below(),AIR);
                blocks.put(p.east(2).below(),AIR);
                blocks.put(p.north(3).below(),AIR);
            }
            case 19 -> {
                blocks.put(p,WATER.setValue(LiquidBlock.LEVEL,7));
                blocks.put(p.north(),WATER.setValue(LiquidBlock.LEVEL,6));
            }
            default -> {
                var gen = new java.util.Random(index*1891);
                var base = gen.nextBoolean() ? WATER : LAVA;
                for(int x=-5;x<=5;++x) for(int z=-5;z<=5;++z){
                    if ((x==0 && z==0) || Math.abs(x)+Math.abs(z)>5) continue;
                    var at=p.offset(x,0,z);
                    switch(gen.nextInt(15)){
                        case 0,1 -> blocks.put(at,STONE);
                        case 2,3 -> blocks.put(at.below(),AIR);
                        case 4 -> blocks.put(at,base);
                        case 5 -> blocks.put(at,base.setValue(LiquidBlock.LEVEL,4));
                        default -> {}
                    }
                }
                switch(index%5) {
                    case 0 -> {
                        blocks.put(p,base.setValue(LiquidBlock.LEVEL,gen.nextInt(7)+1));
                        blocks.put(p.west(),base);
                    }
                    case 1 -> {
                        blocks.put(p,base.setValue(LiquidBlock.LEVEL,8));
                        blocks.put(p.above(),base);
                    }
                    default -> blocks.put(p,base);
                }
            }
        }
    }

    void trace(DataOutputStream out,int index) throws Exception {
        setup(index);
        out.writeBoolean(fastLava); out.writeBoolean(waterSource); out.writeBoolean(lavaSource);
        out.writeInt(ceiling);
        out.writeInt(blocks.size());
        for(var entry:blocks.entrySet()){
            write(out,entry.getKey()); out.writeInt(id(entry.getValue()));
        }
        var state = get(ORIGIN);
        var fluid = state.getFluidState();
        var flow = fluid.getFlow(level,ORIGIN);
        out.writeDouble(flow.x);out.writeDouble(flow.y);out.writeDouble(flow.z);
        fluid.tick(level,ORIGIN,state);
        out.writeInt(changes.size());
        for(var c:changes){
            write(out,c.pos); out.writeInt(id(c.old));out.writeInt(id(c.value));
        }
        var requests = ticks.pack(0);
        out.writeInt(requests.size());
        for(var t:requests){
            write(out,t.pos());
            out.writeInt(TYPES.indexOf(t.type()));out.writeInt(t.delay());out.writeInt(t.priority().getValue());
        }
        out.writeInt(fizz.size());
        for(var at:fizz) write(out,at);
        clearInvocations(level);
    }

    static void queue(Path dir) throws Exception {
        var queue = new LevelChunkTicks<Fluid>();
        for (int i=0; i<140; ++i) {
            var pos = ORIGIN.offset(-(i%7),i%11,-((i/12)%5));
            var kind = TYPES.get(i%4);
            var priority = TickPriority.byValue((i%7)-3);
            queue.schedule(new ScheduledTick<>(kind,pos,100+i%13,priority,2*i));
            queue.schedule(new ScheduledTick<>(kind,pos,80,TickPriority.EXTREMELY_HIGH,2*i+1));
        }
        queue.offsetTicks(-9);
        var saved = queue.pack(101);
        var codec = SavedTick.codec(BuiltInRegistries.FLUID.byNameCodec()).listOf();
        var root = new CompoundTag();
        root.put("fluid_ticks",codec.encodeStart(NbtOps.INSTANCE,saved).getOrThrow());
        NbtIo.write(root,dir.resolve("java.nbt"));
        var rust = NbtIo.read(dir.resolve("rust.nbt"));
        var ticks = codec.parse(NbtOps.INSTANCE,rust.getListOrEmpty("fluid_ticks")).getOrThrow();
        if (!saved.equals(ticks)) throw new AssertionError("scheduled fluid save differs");
        var loaded = new LevelChunkTicks<Fluid>(ticks);
        loaded.unpack(415);
        loaded.schedule(new ScheduledTick<>(Fluids.WATER, ORIGIN.below(),415,TickPriority.NORMAL,0));
        try (var out = new DataOutputStream(Files.newOutputStream(dir.resolve("queue")))) {
            while(loaded.count()>0){
                var t=loaded.poll().toSavedTick(415);
                write(out,t.pos());
                out.writeInt(TYPES.indexOf(t.type())); out.writeInt(t.delay()); out.writeInt(t.priority().getValue());
            }
        }
    }

    static void walls(Path dir) throws Exception {
        var blocks = Block.BLOCK_STATE_REGISTRY;
        try (var out = new DataOutputStream(Files.newOutputStream(dir.resolve("walls")))) {
            for (int i=0;i<blocks.size();++i) {
                var state=blocks.byId(i);
                for (Direction face:Direction.values()) {
                    var end=BlockPos.ZERO.relative(face);
                    out.writeBoolean(FlowingFluid.canPassThroughWall(face,net.minecraft.world.level.EmptyBlockGetter.INSTANCE,
                        BlockPos.ZERO,WATER,end,state));
                }
            }
        }
    }

    static void vector(DataOutputStream out, Vec3 v) throws IOException {
        out.writeDouble(v.x); out.writeDouble(v.y); out.writeDouble(v.z);
    }

    // Exercise the real tracker, including the one-block loaded border,
    // normalization for non-players and distinct water and lava impulses.
    void currents(DataOutputStream out) throws Exception {
        var section = mock(LevelChunkSection.class);
        when(section.hasFluid()).thenReturn(true);
        var chunk = mock(ChunkAccess.class);
        when(chunk.getSections()).thenReturn(new LevelChunkSection[]{section});
        when(level.getChunk(anyInt(),anyInt(),eq(ChunkStatus.FULL),eq(false)))
            .thenAnswer(c -> c.<Integer>getArgument(0)*16 > ceiling ? null : chunk);
        var interaction = new EntityFluidInteraction(java.util.Set.of(FluidTags.WATER, FluidTags.LAVA));
        var types = List.of(EntityTypes.ITEM, EntityTypes.EXPERIENCE_ORB, EntityTypes.PLAYER);
        var mobs = new Entity[]{mock(Entity.class), mock(Entity.class), mock(Player.class)};
        Vec3[] velocity = {Vec3.ZERO};
        for (Entity entity : mobs) {
            when(entity.level()).thenReturn(level);
            when(entity.getDeltaMovement()).thenAnswer(c -> velocity[0]);
            doAnswer(c -> {
                velocity[0] = velocity[0].add(c.<Vec3>getArgument(0));
                return null;
            }).when(entity).addDeltaMovement(any(Vec3.class));
        }
        out.writeInt(180);
        for (int i=0; i<180; ++i) {
            setup(i);
            if (i%7 == 0) {
                var base = i%3 == 1 ? LAVA : WATER;
                blocks.put(ORIGIN, base);
                blocks.put(ORIGIN.west(),base.setValue(LiquidBlock.LEVEL, 6));
                blocks.put(ORIGIN.above(), STONE);
            }
            out.writeInt(ceiling);
            out.writeBoolean(fastLava);
            out.writeInt(blocks.size());
            for (var e : blocks.entrySet()) {
                write(out, e.getKey());
                out.writeInt(id(e.getValue()));
            }
            var pos = new Vec3(-16.03 - (i%4)*0.16, 65 + (i%9)*0.10, 47.06 + (i%3)*0.19);
            for (int k=0; k<mobs.length; ++k) {
                var entity = mobs[k];
                var dims = types.get(k).getDimensions();
                var body = dims.makeBoundingBox(pos);
                double eye = pos.y + dims.eyeHeight();
                doReturn(body).when(entity).getBoundingBox();
                doReturn(body.deflate(0.001)).when(entity).getFluidInteractionBox();
                doReturn(eye).when(entity).getEyeY();
                doReturn((int)Math.floor(pos.x)).when(entity).getBlockX();
                doReturn((int)Math.floor(pos.z)).when(entity).getBlockZ();
                out.writeDouble(body.minX);out.writeDouble(body.minY);out.writeDouble(body.minZ);
                out.writeDouble(body.maxX);out.writeDouble(body.maxY);out.writeDouble(body.maxZ);
                out.writeDouble(eye);
                velocity[0] = i%2 == 0 ? Vec3.ZERO : new Vec3(0.2, -0.07, 0.13);
                vector(out, velocity[0]);
                out.writeBoolean(interaction.update(entity,false));
                for (var tag : List.of(FluidTags.WATER, FluidTags.LAVA)) {
                    out.writeDouble(interaction.getFluidHeight(tag));
                    out.writeBoolean(interaction.isEyeInFluid(tag));
                    if (interaction.isInFluid(tag)) {
                        interaction.applyCurrentTo(tag,entity,tag == FluidTags.WATER ? 0.014
                            : fastLava ? 0.007 : 0.0023333333333333335);
                    }
                }
                vector(out, velocity[0]);
            }
        }
    }

    static void run(Path dir) throws Exception {
        queue(dir);
        walls(dir);
        var world = new FluidTrace();
        try(var factory = mockStatic(CraftEventFactory.class);
            var out = new DataOutputStream(Files.newOutputStream(dir.resolve("trace")))) {
            factory.when(() -> CraftEventFactory.callFluidLevelChangeEvent(any(),any(),any())).thenAnswer(c -> {
                var event = mock(FluidLevelChangeEvent.class);
                var data = mock(CraftBlockData.class);
                when(data.getState()).thenReturn(c.getArgument(2));
                when(event.getNewData()).thenReturn(data);
                return event;
            });
            factory.when(() -> CraftEventFactory.handleBlockFormEvent(any(),any(),any(),anyInt()))
                .thenAnswer(c -> world.set(c.getArgument(1),c.getArgument(2)));
            out.writeInt(180);
            for(int i=0;i<180;++i) world.trace(out,i);
            try (var current = new DataOutputStream(Files.newOutputStream(dir.resolve("current")))) {
                world.currents(current);
            }
        }
    }
}
