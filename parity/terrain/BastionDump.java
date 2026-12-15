import java.nio.file.Path;
import java.util.*;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.serialization.JsonOps;
import net.minecraft.commands.arguments.blocks.BlockStateParser;
import net.minecraft.core.*;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.*;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.level.*;
import net.minecraft.world.level.biome.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.*;
import net.minecraft.world.level.levelgen.feature.Feature;
import net.minecraft.world.level.levelgen.placement.PlacedFeature;
import net.minecraft.world.level.levelgen.structure.*;
import net.minecraft.world.level.levelgen.structure.placement.RandomSpreadStructurePlacement;
import net.minecraft.world.level.levelgen.structure.pieces.StructurePieceSerializationContext;
import net.minecraft.world.level.levelgen.structure.pools.*;
import net.minecraft.world.level.levelgen.structure.templatesystem.*;

public final class BastionDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager,lookup)->{
            export(Path.of(args[0]),manager,lookup,"bastion");
            if(args.length>1) trace(manager,lookup);
        });
    }

    // Export the same connector and block data for rigid bastions and
    // terrain-matching village pools. Placement is decided by Rust.
    static void export(Path target,StructureTemplateManager manager,RegistryAccess lookup,String family) throws Exception {
        boolean village=family.equals("village");
        boolean trial=family.equals("trial_chambers");
        boolean outpost=family.equals("pillager_outpost");
        boolean ancient=family.equals("ancient_city");
        boolean trail=family.equals("trail_ruins");
        boolean camp=family.equals("abandoned_camp");
        var campFeatures=new TreeSet<Identifier>();
        var root=new CompoundTag();
        var processors=new TreeSet<Identifier>();
        var templates=new TreeSet<Identifier>();
        var ops=lookup.createSerializationContext(NbtOps.INSTANCE);
        var pools=new CompoundTag();
        var registry=lookup.lookupOrThrow(Registries.TEMPLATE_POOL);
        for(var id:new TreeSet<>(registry.keySet())){
            if (!id.getPath().startsWith(family+"/") && !id.getPath().equals("empty")) continue;
            var pool=registry.getValue(id);
            var group=new CompoundTag();
            group.putString("fallback",pool.getFallback().unwrapKey().orElseThrow().identifier().toString());
            var elements=new ListTag();
            for(var pair:pool.getTemplates()) {
                var element=pair.getFirst();
                var data=(CompoundTag)StructurePoolElement.CODEC.encodeStart(ops,element).getOrThrow();
                var entry=new CompoundTag();
                entry.putInt("weight",pair.getSecond());
                entry.put("element",data);
                elements.add(entry);
                if (element instanceof SinglePoolElement single) {
                    templates.add(single.getTemplateLocation());
                    processors.add(Identifier.parse(data.getStringOr("processors","empty")));
                } else if ((outpost || ancient) && element instanceof ListPoolElement) {
                    // Keep the original list in the pool, including each
                    // layer's projection and independent processor list.
                    for (var entryTag : data.getListOrEmpty("elements")) {
                        var child = (CompoundTag)entryTag;
                        templates.add(Identifier.parse(child.getStringOr("location", "")));
                        processors.add(Identifier.parse(child.getStringOr("processors", "empty")));
                    }
                } else if (camp && element instanceof FeaturePoolElement) {
                    campFeatures.add(Identifier.parse(data.getStringOr("feature","")));
                } else if (element!=EmptyPoolElement.INSTANCE && !((village || ancient) && element instanceof FeaturePoolElement)) {
                    throw new AssertionError(element);
                }
            }
            group.put("entries",elements);
            pools.put(id.toString(),group);
        }
        root.put("pools",pools);
        if (camp) {
            // Keep each child placement, including its original survival
            // filter, separate from any biome-level tree placement.
            var json=lookup.createSerializationContext(JsonOps.INSTANCE);
            var config=new JsonObject();
            var features=new JsonObject();
            var placed=lookup.lookupOrThrow(Registries.PLACED_FEATURE);
            for (var id:campFeatures) {
                var feature=placed.getValue(id);
                var entry=new JsonObject();
                entry.add("placement",PlacedFeature.DIRECT_CODEC.encodeStart(json,feature).getOrThrow().getAsJsonObject().get("placement"));
                entry.add("definition",Feature.DIRECT_CODEC.encodeStart(json,feature.feature().value()).getOrThrow());
                features.add(id.toString(),entry);
            }
            config.add("features",features);
            var tags=new JsonObject();
            for (var tag: List.of(BlockTags.BENEATH_TREE_PODZOL_REPLACEABLE,BlockTags.MOSS_REPLACEABLE)) {
                var blocks=new JsonArray();
                lookup.lookupOrThrow(Registries.BLOCK).getOrThrow(tag).stream()
                    .forEach(b -> blocks.add(b.unwrapKey().orElseThrow().identifier().toString()));
                tags.add(tag.location().toString(),blocks);
            }
            config.add("tags",tags);
            root.putString("camp_features",config.toString());
        }
        var rules=new CompoundTag();
        for (var id:processors) {
            var list=lookup.lookupOrThrow(Registries.PROCESSOR_LIST).getValue(id);
            var config=StructureProcessorType.DIRECT_CODEC.encodeStart(ops,list).getOrThrow();
            if (village || trial || ancient || trail) VillageDump.resolve((CompoundTag)config,ops);
            rules.put(id.toString(),config);
        }
        root.put("rules",rules);
        if (ancient) {
            // Default block entity payloads for the city patch feature.
            var sculk = new CompoundTag();
            for (Block block : List.of(Blocks.SCULK_SENSOR, Blocks.SCULK_SHRIEKER, Blocks.SCULK_CATALYST)) {
                var entity = ((EntityBlock)block).newBlockEntity(BlockPos.ZERO, block.defaultBlockState());
                var tag = Objects.requireNonNull(entity).saveWithFullMetadata(lookup);
                sculk.put(tag.getStringOr("id", ""), tag);
            }
            // The decoration random source is indexed among all features,
            // not just those implemented by the native generator.
            var biomes = lookup.lookupOrThrow(Registries.BIOME);
            var source = MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
                MultiNoiseBiomeSourceParameterList.Preset.OVERWORLD, biomes).parameters());
            var steps = FeatureSorter.buildFeaturesPerStep(List.copyOf(source.possibleBiomes()),
                b -> b.value().getGenerationSettings().features(), true);
            int step = GenerationStep.Decoration.UNDERGROUND_DECORATION.ordinal();
            var placements = lookup.lookupOrThrow(Registries.PLACED_FEATURE);
            for (var key : List.of(net.minecraft.data.worldgen.placement.CavePlacements.SCULK_VEIN,
                                   net.minecraft.data.worldgen.placement.CavePlacements.SCULK_PATCH_DEEP_DARK)) {
                var placed = placements.getOrThrow(key).value();
                int index = steps.get(step).features().indexOf(placed);
                if (index < 0) throw new IllegalStateException("missing deep dark placement " + key);
                sculk.putIntArray(key.identifier().toString(), new int[] {step, index});
            }
            root.put("sculk", sculk);
        }
        var shapes=new CompoundTag();
        var states=new TreeMap<Integer,BlockState>();
        for (var id:templates) {
            // Canvas's single pool element resolves this missing wall to an empty template.
            boolean missingWall = ancient && id.toString().equals("minecraft:ancient_city/walls/intact_horizontal_wall_stairs_5")
                && manager.get(id).isEmpty();
            var template = missingWall ? manager.getOrCreate(id)
                : manager.get(id).orElseThrow(() -> new IllegalStateException("Missing template " + id));
            if (!missingWall && template.palettes.size() != 1) throw new AssertionError(id);
            var data=new CompoundTag();
            var size=template.getSize();
            data.putIntArray("size",new int[]{size.getX(),size.getY(),size.getZ()});
            var connectors=new ListTag();
            for (var j:template.getJigsaws(BlockPos.ZERO,Rotation.NONE)){
                var c=new CompoundTag();
                c.putIntArray("pos",new int[]{j.pos().getX(),j.pos().getY(),j.pos().getZ()});
                c.putString("front",JigsawBlock.getFrontFacing(j.state()).getSerializedName());
                c.putString("top",JigsawBlock.getTopFacing(j.state()).getSerializedName());
                c.putString("joint",j.jointType().name());
                c.putString("name",j.name().toString());
                c.putString("target",j.target().toString());
                c.putString("pool",j.pool().identifier().toString());
                c.putInt("place",j.placementPriority());
                c.putInt("select",j.selectionPriority());
                connectors.add(c);
            }
            data.put("jigsaws",connectors);
            var cells=new ArrayList<Integer>();
            var containers=new CompoundTag();
            var blocks = missingWall ? List.<StructureTemplate.StructureBlockInfo>of() : template.palettes.getFirst().blocks();
            for (var b:blocks) {
                var pos=b.pos();
                var state=b.state();
                if (state.is(Blocks.STRUCTURE_BLOCK)) continue;
                if (state.is(Blocks.JIGSAW)) {
                    String v=b.nbt().getStringOr("final_state","minecraft:air");
                    state=BlockStateParser.parseForBlock(lookup.lookupOrThrow(Registries.BLOCK),v,true).blockState();
                    if (state.is(Blocks.STRUCTURE_VOID)) continue;
                } else if (b.nbt()!=null) {
                    var entity=BlockEntity.loadStatic(pos,state,b.nbt(),lookup);
                    if(entity==null)throw new AssertionError(id);
                    containers.put(Integer.toString(cells.size()/2),entity.saveWithFullMetadata(lookup));
                } else if ((ancient || trail || camp) && state.getBlock() instanceof EntityBlock block) {
                    var entity=block.newBlockEntity(pos,state);
                    if (entity!=null) containers.put(Integer.toString(cells.size()/2),entity.saveWithFullMetadata(lookup));
                }
                if ((village || outpost || camp) && state.isAir()) continue; // LegacySinglePoolElement ignores air.
                cells.add((pos.getX()<<16)|(pos.getY()<<8)|pos.getZ());
                cells.add(Block.getId(state));
                states.put(Block.getId(state),state);
            }
            data.putIntArray("blocks",cells.stream().mapToInt(Integer::intValue).toArray());
            data.put("containers",containers);
            data.put("entities",template.save(new CompoundTag()).getListOrEmpty("entities"));
            shapes.put(id.toString(),data);
        }
        root.put("shapes",shapes);
        var transforms=new CompoundTag();
        for (var e:states.entrySet()){
            var values=new int[4];
            for (var r:Rotation.values()) values[r.ordinal()]=Block.getId(e.getValue().rotate(r));
            transforms.putIntArray(e.getKey().toString(),values);
        }
        root.put("transforms",transforms);
        TemplateDump.writeSnapshot(target,camp ? "RCMP" : trail ? "RTRU" : ancient ? "RANC" : outpost ? "ROUT" : trial ? "RTRI" : village ? "RVIL" : "RBST",root);
    }

    private static void trace(StructureTemplateManager manager,RegistryAccess lookup) throws Exception {
        var settings=lookup.lookupOrThrow(Registries.NOISE_SETTINGS).getOrThrow(NoiseGeneratorSettings.NETHER);
        var source=MultiNoiseBiomeSource.createFromList(new MultiNoiseBiomeSourceParameterList(
            MultiNoiseBiomeSourceParameterList.Preset.NETHER,lookup.lookupOrThrow(Registries.BIOME)).parameters());
        var generator=new NoiseBasedChunkGenerator(source,settings);
        var ctx=new StructurePieceSerializationContext(null,lookup,null);
        var structures=lookup.lookupOrThrow(Registries.STRUCTURE);
        var holder=structures.getOrThrow(BuiltinStructures.BASTION_REMNANT);
        var structure=holder.value();
        var set=lookup.lookupOrThrow(Registries.STRUCTURE_SET)
            .getOrThrow(BuiltinStructureSets.NETHER_COMPLEXES).value();
        var placement=(RandomSpreadStructurePlacement)set.placement();
        int index=FortressDump.featureIndex(lookup,structure);
        Bootstrap.realStdoutPrintln("SET "+structure.step().ordinal()+" "+index+" "+structure.terrainAdaptation());
        var variants=new HashSet<String>();
        for (long seed:new long[]{0,-123456789,Long.MAX_VALUE}) {
            var state=RandomState.create(lookup.lookupOrThrow(Registries.NOISE),seed,settings.value());
            var select=FortressDump.selector(lookup,generator,manager,state,seed,set);
            for (int i=-16;i<16;i++) {
                var origin=placement.getPotentialStructureChunk(seed,i*placement.spacing(),-256);
                var selected=select.apply(origin);
                if (!selected.attempts().startsWith("bastion_remnant")) continue;
                var start=selected.start();
                boolean accepted=start.getStructure()==structure;
                Bootstrap.realStdoutPrintln("BASTION "+seed+" "+origin.x()+" "+origin.z()+" "+
                    (accepted?TemplateDump.nbt(start.createTag(ctx,origin)):"-"));
                if (accepted) {
                    var piece=(PoolElementStructurePiece)start.getPieces().getFirst();
                    var variant=((SinglePoolElement)piece.getElement()).getTemplateLocation().getPath();
                    if(variants.add(variant))
                        place(manager,lookup,settings.value(),state,generator,start,seed,index,null);
                }
            }
            if (seed==0) {
                var a=placement.getPotentialStructureChunk(0L,-2159,1243);
                var b=placement.getPotentialStructureChunk(0L,-2157,1236);
                var bastion=select.apply(a).start();
                var fortress=select.apply(b).start();
                if (bastion.getStructure()!=structure ||
                    fortress.getStructure()!=structures.getOrThrow(BuiltinStructures.FORTRESS).value())
                    throw new AssertionError("expected overlapping bastion and fortress");
                place(manager,lookup,settings.value(),state,generator,bastion,seed,index,fortress);
            }
        }
        if(variants.size()!=4) throw new AssertionError(variants);
    }

    private static void place(StructureTemplateManager manager,RegistryAccess lookup,
            NoiseGeneratorSettings settings,RandomState state,NoiseBasedChunkGenerator generator,
            StructureStart start,long seed,int index,StructureStart fortress) throws Exception {
        int step=start.getStructure().step().ordinal();
        var box=start.getBoundingBox();
        var first=start.getPieces().getFirst().getBoundingBox();
        var reference=first.getCenter().atY(first.minY());
        for (int z=box.minZ()>>4;z<=box.maxZ()>>4;z++) for(int x=box.minX()>>4;x<=box.maxX()>>4;x++) {
            if (fortress!=null && !((x==-2161 && z==1240) || (x==-2160 && z>=1240 && z<=1243))) continue;
            var chunk=new ChunkPos(x,z);
            var level=new FortressDump.Patch(chunk,seed,lookup,settings,state);
            var area=new BoundingBox(chunk.getMinBlockX(),1,chunk.getMinBlockZ(),chunk.getMaxBlockX(),255,chunk.getMaxBlockZ());
            var view=level.access(state,chunk);
            var rng=new WorldgenRandom(new XoroshiroRandomSource(0));
            var decoration=rng.setDecorationSeed(seed,x<<4,z<<4);
            rng.setFeatureSeed(decoration,index,step);
            for (var p:start.getPieces()) if(p.getBoundingBox().intersects(area)) {
                var piece=(PoolElementStructurePiece)p;
                var template=manager.get(((SinglePoolElement)piece.getElement()).getTemplateLocation()).orElseThrow();
                // Capture template entity requests without loading a game world.
                level.captureSpawns(template,piece.getRotation(),BlockPos.ZERO,piece.getPosition(),area);
                var saved=new ArrayList<>(template.entityInfoList);
                template.entityInfoList.clear();
                try {
                    p.postProcess(view,null,generator,rng,area,chunk,reference);
                } finally {
                    template.entityInfoList.addAll(saved);
                }
            }
            if (fortress!=null) {
                int draws=rng.getCount();
                var type=fortress.getStructure();
                rng=new WorldgenRandom(new XoroshiroRandomSource(0));
                decoration=rng.setDecorationSeed(seed,x<<4,z<<4);
                rng.setFeatureSeed(decoration,FortressDump.featureIndex(lookup,type),type.step().ordinal());
                var initial=fortress.getPieces().getFirst().getBoundingBox();
                var center=initial.getCenter().atY(initial.minY());
                for (var p:fortress.getPieces()) if(p.getBoundingBox().intersects(area))
                    p.postProcess(view,null,generator,rng,area,chunk,center);
                var keys=start.getChunkPos().pack()+","+fortress.getChunkPos().pack();
                Bootstrap.realStdoutPrintln("MIXED "+x+" "+z+" "+keys+" "+draws+","+rng.getCount()
                    +" "+level.packed(chunk)+" "+FortressDump.positions(level.posts));
                continue;
            }
            var entities=new StringJoiner(" ");
            for(var e:level.entities.entrySet()) if (area.isInside(e.getKey()))
                entities.add(TemplateDump.nbt(e.getValue().saveWithFullMetadata(lookup)));
            var spawns=new StringJoiner(" ");
            for(var e:level.spawns.values()) spawns.add(TemplateDump.nbt(e));
            Bootstrap.realStdoutPrintln("SLICE "+x+" "+z+" "+rng.getCount()+" "+level.packed(chunk));
            Bootstrap.realStdoutPrintln("ENTITIES "+entities);
            Bootstrap.realStdoutPrintln("SPAWNS "+spawns);
        }
    }
}
