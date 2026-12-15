import java.util.*;
import java.nio.file.Files;
import java.nio.file.Path;
import ca.spottedleaf.moonrise.patches.chunk_system.level.entity.ChunkEntitySlices;
import io.papermc.paper.configuration.WorldConfiguration;
import io.papermc.paper.world.saveddata.PaperWorldMetadata;
import net.minecraft.core.*;
import net.minecraft.core.registries.*;
import net.minecraft.nbt.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.ProblemReporter;
import net.minecraft.util.Mth;
import net.minecraft.world.*;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.monster.piglin.PiglinBrute;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.chunk.storage.*;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.pools.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;
import org.spigotmc.SpigotWorldConfig;
import static org.mockito.Mockito.*;

// Compare actual creation with the existing deferred template request.
// Only the supplied temporary Rust regions are opened, without a listener.
public final class BastionBrutes {
    // The level and shared entity RNGs are distinct. Restart them at a known
    // state for each destination, keeping template iteration order within it.
    private static final class Batch {
        final XoroshiroRandomSource level;
        final XoroshiroRandomSource identities;
        final List<Entity> entities = new ArrayList<>();
        Batch(ChunkPos pos) {
            level = new XoroshiroRandomSource(pos.pack());
            identities = new XoroshiroRandomSource(~pos.pack());
        }
    }

    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap(BastionBrutes::trace);
    }
    static void trace(StructureTemplateManager manager, RegistryAccess lookup) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.NETHER);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.NETHER,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var set=lookup.lookupOrThrow(Registries.STRUCTURE_SET)
            .getOrThrow(BuiltinStructureSets.NETHER_COMPLEXES).value();
        var state=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),0L,settings.value());
        var select=FortressDump.selector(lookup,generator,manager,state,0L,set);
        var level=mock(ServerLevel.class,withSettings().stubOnly());
        var config=mock(WorldConfiguration.class);
        config.chunks=config.new Chunks();
        config.entities=config.new Entities();
        config.entities.spawning=mock(WorldConfiguration.Entities.Spawning.class);
        config.entities.spawning.despawnTime=new it.unimi.dsi.fastutil.objects.Reference2ObjectOpenHashMap<>();
        config.entities.behavior=config.entities.new Behavior();
        var spigot=Level.class.getDeclaredField("spigotConfig");
        spigot.setAccessible(true);
        spigot.set(level,mock(SpigotWorldConfig.class));
        when(level.paperConfig()).thenReturn(config);
        when(level.registryAccess()).thenReturn(lookup);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.VANILLA_SET);
        when(level.dimension()).thenReturn(Level.NETHER);
        when(level.getDifficulty()).thenReturn(Difficulty.NORMAL);
        var world=mock(org.bukkit.craftbukkit.CraftWorld.class);
        when(world.getUID()).thenReturn(new UUID(17,31));
        when(level.getWorld()).thenReturn(world);
        var metadata=NbtUtils.addCurrentDataVersion(new CompoundTag());
        metadata.put("data",PaperWorldMetadata.CODEC.encodeStart(
            NbtOps.INSTANCE,new PaperWorldMetadata(world.getUID())).getOrThrow());
        Bootstrap.realStdoutPrintln("METADATA "+TemplateDump.nbt(metadata));
        var view=mock(ServerLevelAccessor.class,withSettings().stubOnly());
        when(view.registryAccess()).thenReturn(lookup);
        when(view.getLevel()).thenReturn(level);
        when(view.getCurrentDifficultyAt(any())).thenReturn(new DifficultyInstance(Difficulty.NORMAL,0,0,0));
        var place=StructureTemplate.class.getDeclaredMethod("placeEntities", ServerLevelAccessor.class,BlockPos.class,
            Mirror.class,Rotation.class,BlockPos.class,BoundingBox.class,boolean.class,ProblemReporter.class);
        place.setAccessible(true);
        var spawned=new ArrayList<PiglinBrute>();
        var batches=new LinkedHashMap<ChunkPos,Batch>();
        doAnswer(call -> {spawned.add((PiglinBrute)call.getArgument(0));return null;})
            .when(view).addFreshEntityWithPassengers(any(Entity.class));
        int total=0;
        for(int[] pair : new int[][]{{-432,-257},{-373,-253},{-395,-259},{-290,-269}}){
            var origin=new ChunkPos(pair[0],pair[1]);
            var start=select.apply(origin).start();
            for(var item:start.getPieces()){
                var piece=(PoolElementStructurePiece)item;
                var name=((SinglePoolElement)piece.getElement()).getTemplateLocation();
                var template=manager.get(name).orElseThrow();
                for (var info:template.entityInfoList) {
                    if(!info.nbt.getStringOr("id","").equals("minecraft:piglin_brute")) continue;
                    var one=new StructureTemplate();
                    one.entityInfoList.add(info);
                    var pos=StructureTemplate.transform(info.blockPos,Mirror.NONE,piece.getRotation(),BlockPos.ZERO).offset(piece.getPosition());
                    var area=new BoundingBox(pos);
                    var patch=new TemplateDump.Patch(origin,0L,0,lookup);
                    patch.captureSpawns(one,piece.getRotation(),BlockPos.ZERO,piece.getPosition(),area);
                    var request=patch.spawns.get(pos);
                    var random=new XoroshiroRandomSource(123L+total);
                    when(level.getRandom()).thenReturn(random);
                    when(view.getRandom()).thenReturn(random);
                    spawned.clear();
                    place.invoke(one,view,piece.getPosition(),Mirror.NONE,piece.getRotation(),BlockPos.ZERO,area,true,ProblemReporter.DISCARDING);
                    if (spawned.size()!=1) throw new AssertionError(spawned.size());
                    var mob=spawned.getFirst();
                    mob.setUUID(new UUID(123,456+total));
                    var errors=new ProblemReporter.Collector();
                    var output=net.minecraft.world.level.storage.TagValueOutput.createWithContext(errors,lookup);
                    if(!mob.save(output) || !errors.isEmpty()) throw new AssertionError(errors.getReport());
                    var saved=output.buildResult();
                    Bootstrap.realStdoutPrintln("BRUTE "+pair[0]+" "+pair[1]+" "+total+" "+TemplateDump.nbt(request)+" "+TemplateDump.nbt(saved)+" "+random.nextLong());
                    var batch=batches.computeIfAbsent(ChunkPos.containing(pos),Batch::new);
                    when(level.getRandom()).thenReturn(batch.level);
                    when(view.getRandom()).thenReturn(batch.level);
                    spawned.clear();
                    place.invoke(one,view,piece.getPosition(),Mirror.NONE,piece.getRotation(),BlockPos.ZERO,area,true,ProblemReporter.DISCARDING);
                    if (spawned.size()!=1) throw new AssertionError(spawned.size());
                    var member=spawned.getFirst();
                    member.setUUID(Mth.createInsecureUUID(batch.identities));
                    batch.entities.add(member);
                    total++;
                }
            }
        }
        for (var entry:batches.entrySet()) {
            var pos=entry.getKey();
            var batch=entry.getValue();
            var tag=ChunkEntitySlices.saveEntityChunk(batch.entities,pos,level);
            if(tag==null || tag.getListOrEmpty("Entities").size()!=batch.entities.size())
                throw new AssertionError(pos);
            var verify=System.getenv("RUSTOLIA_BRUTES_VERIFY");
            if (verify!=null) {
                var dir=Path.of(verify);
                var file=dir.resolve("r."+(pos.x()>>5)+"."+(pos.z()>>5)+".mca");
                if (!Files.isRegularFile(file)) throw new AssertionError(file);
                var info=new RegionStorageInfo("fixture",Level.NETHER,"entities");
                try (var region=new RegionFile(info,file,dir,RegionFileVersion.fromId(2),false);
                     var input=region.getChunkDataInputStream(pos)) {
                    var root=NbtIo.read(input);
                    var loaded=ChunkEntitySlices.readEntities(level,pos,root);
                    if (loaded.size()!=batch.entities.size()) throw new AssertionError(pos);
                    for (int i=0;i<loaded.size();++i) {
                        Entity mob=loaded.get(i);
                        if (!(mob instanceof PiglinBrute) || !mob.getUUID().equals(batch.entities.get(i).getUUID())
                            || !mob.chunkPosition().equals(pos)) throw new AssertionError(mob);
                    }
                    root.remove("rustolia:bastion_brutes");
                    if (!tag.equals(root)) throw new AssertionError(root);
                }
                Bootstrap.realStdoutPrintln("RELOADED "+pos.x()+" "+pos.z());
            }
            Bootstrap.realStdoutPrintln("BATCH "+pos.x()+" "+pos.z()+" "+TemplateDump.nbt(tag)
                +" "+batch.level.nextLong()+" "+batch.identities.nextLong());
        }
        Bootstrap.realStdoutPrintln("TOTAL "+total);
    }
}
