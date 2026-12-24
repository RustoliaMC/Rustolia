//! SinglePoolElement places fractional entity positions, then runs each
//! mob's structure finalization. The chunk's processed marker belongs to
//! the complete batch, even if a resident later moves to another chunk.
mod bastion;
mod igloo;
mod template;
use super::*;
use crate::level::BuiltinDimension;
use crate::mobs::{SpawnOrigin, Villager};
use crate::nbt::{Compound, Tag};
use crate::random::{
    LegacyRandomSource, PositionalRandomFactory, RandomSource, XoroshiroRandomSource,
};

const REGION_RANDOM: &str = "minecraft:worldgen_region_random";

fn region_random<R: RandomSource<Fork = R>>(mut source: R, cell: ChunkPos) -> R {
    source
        .fork_positional()
        .from_hash_of(REGION_RANDOM)
        .fork_positional()
        .at(cell.x << 4, 0, cell.z << 4)
}

pub(super) fn overworld_region_random(seed: i64, cell: ChunkPos) -> XoroshiroRandomSource {
    region_random(XoroshiroRandomSource::new(seed), cell)
}

fn string(data: &Compound, key: &str) -> io::Result<String> {
    match data.get(key) {
        Some(Tag::String(value)) => Ok(value.to_string_lossy()),
        _ => Err(invalid("missing village resident identifier")),
    }
}

fn position(data: &Compound) -> io::Result<EntityPose> {
    let (Some(Tag::List(pos)), Some(Tag::List(rotation))) = (data.get("Pos"), data.get("Rotation"))
    else {
        return Err(invalid("incomplete village resident position"));
    };
    let ([Tag::Double(x), Tag::Double(y), Tag::Double(z)], [Tag::Float(yaw), Tag::Float(pitch)]) =
        (pos.as_slice(), rotation.as_slice())
    else {
        return Err(invalid("invalid village resident position"));
    };
    let motion = match data.get("Motion") {
        None => [0.; 3],
        Some(Tag::List(values)) => match values.as_slice() {
            [Tag::Double(x), Tag::Double(y), Tag::Double(z)] => [*x, *y, *z].map(f64::from_bits),
            _ => return Err(invalid("invalid resident motion")),
        },
        _ => return Err(invalid("invalid resident motion")),
    };
    let mut pose = EntityPose {
        motion,
        pos: [*x, *y, *z].map(f64::from_bits),
        rotation: [*yaw, *pitch].map(f32::from_bits),
        ..Default::default()
    };
    pose.validate()?;
    pose.motion = pose.loaded_motion();
    if !game::allowed(pose.pos) {
        return Err(invalid("village resident outside play area"));
    }
    Ok(pose)
}

impl Simulation {
    pub(super) fn template_entities(
        &self,
        chunk: &ChunkData,
        save: &Save,
        requests: Vec<&Compound>,
        out: &mut Vec<Mob>,
        batch: &mut Population,
        random: &mut XoroshiroRandomSource,
    ) -> io::Result<()> {
        let generator = save
            .generator()
            .ok_or_else(|| invalid("template outside generated terrain"))?;
        let cell = chunk.pos();
        let mut legacy = matches!(
            generator.dimension(),
            BuiltinDimension::Nether | BuiltinDimension::End
        )
        .then(|| region_random(LegacyRandomSource::new(generator.seed()), cell));
        for request in requests {
            let (fields, placed_pose) = if request.get("entity").is_some() {
                let (fields, pose) = template::read(chunk, request)?;
                (fields, Some(pose))
            } else {
                if let Some(source) = template::source(chunk, request)?
                    && !crate::terrain::structure::VillageCatalog::structure_types()
                        .any(|id| id == source)
                {
                    return Err(invalid("invalid template source"));
                }
                (request, None)
            };
            let kind = match string(fields, "id")?.as_str() {
                armor_stands::ID => {
                    let pose = placed_pose
                        .filter(|pose| pose.chunk() == cell)
                        .ok_or_else(|| invalid("invalid structure armor stand"))?;
                    batch.stands.push(self.template_stand(pose, fields)?);
                    continue;
                }
                Boat::CHEST_CART => {
                    // MineshaftCorridor.createChest uses the center of the
                    // rail cell. The pending record stays in the generated
                    // terrain just like the other processed residents.
                    let pose = position(fields)?;
                    let block = pose.pos.map(|v| v.floor() as i32);
                    let valid_marker = match fields.get("block") {
                        Some(Tag::IntArray(coords)) => {
                            fields.len() == 6 && coords.as_slice() == block
                        }
                        None => fields.len() == 5,
                        _ => false,
                    };
                    if !valid_marker
                        || !matches!(fields.get("LootTableSeed"), Some(Tag::Long(_)))
                        || pose.chunk() != cell
                        || !(-64.0..320.0).contains(&pose.pos[1])
                        || pose.pos.iter().any(|p| p.fract().abs() != 0.5)
                        || pose.rotation != [0.; 2]
                        || batch.carts.iter().any(|cart| cart.pose.pos == pose.pos)
                        || (chunk.structure_references("minecraft:mineshaft").is_empty()
                            && chunk
                                .structure_references("minecraft:mineshaft_mesa")
                                .is_empty())
                    {
                        return Err(invalid("invalid mineshaft cart marker"));
                    }
                    let loot = Boat::cart_loot(fields)?;
                    let mut uuid = [0; 16];
                    getrandom::fill(&mut uuid).map_err(io::Error::other)?;
                    uuid[6] = (uuid[6] & 15) | 64;
                    uuid[8] = (uuid[8] & 63) | 128;
                    let mut cart = Boat::new(self.allocate()?, uuid, Boat::CHEST_CART, pose);
                    cart.loot = Some(loot);
                    batch.carts.push(cart);
                    continue;
                }
                "minecraft:piglin" if placed_pose.is_some() => Kind::Piglin,
                "minecraft:piglin_brute" if placed_pose.is_some() => Kind::PiglinBrute,
                "minecraft:hoglin" if placed_pose.is_some() => Kind::Hoglin,
                "minecraft:villager" => Kind::Villager,
                "minecraft:zombie_villager" => Kind::ZombieVillager,
                "minecraft:iron_golem" => Kind::IronGolem,
                "minecraft:allay" => Kind::Allay,
                "minecraft:cat" => Kind::Cat,
                "minecraft:camel" => Kind::Camel,
                "minecraft:horse" => Kind::Horse,
                "minecraft:sheep" => Kind::Sheep,
                "minecraft:cow" => Kind::Cow,
                "minecraft:pig" => Kind::Pig,
                "minecraft:chicken" => Kind::Chicken,
                _ => return Err(invalid("unknown structure resident")),
            };
            let nested = placed_pose.is_some();
            let pose = match placed_pose {
                Some(pose) => pose,
                None => position(fields)?,
            };
            if pose.chunk() != cell {
                return Err(invalid("foreign structure resident"));
            }
            let persistent = matches!(kind, Kind::IronGolem | Kind::PiglinBrute)
                || match fields.get("PersistenceRequired") {
                    None | Some(&Tag::Byte(0)) => false,
                    Some(&Tag::Byte(1)) => true,
                    _ => return Err(invalid("invalid village persistence flag")),
                };
            let mut mob = self.spawn_at(kind, pose, persistent)?;
            mob.spawn_origin = Some(SpawnOrigin::ChunkGen);
            template::load(&mut mob, fields)?;
            mob.age = match fields.get("Age") {
                None => 0,
                Some(&Tag::Int(age)) if (-24000..=6000).contains(&age) => age,
                _ => return Err(invalid("invalid village resident age")),
            };
            if nested && matches!(kind, Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin) {
                if let Some(legacy) = &mut legacy {
                    bastion::finalize(&mut mob, fields, legacy)?;
                } else {
                    bastion::finalize(&mut mob, fields, random)?;
                }
                out.push(mob);
                continue;
            }
            let point = pose.pos.map(|v| v.floor() as i32);
            let biome = || -> io::Result<String> {
                let quart @ [x, y, z] = self.biomes.zoomed_cell(point);
                if let Some(name) = chunk.biome(x, y, z) {
                    Ok(name.to_string_lossy())
                } else {
                    Ok(generator.generated_biome(quart)?.to_owned())
                }
            };
            match kind {
                Kind::Villager | Kind::ZombieVillager => match fields.get("VillagerData") {
                    Some(Tag::Compound(data)) => {
                        let kind = if data.get("type").is_some() {
                            string(data, "type")?
                        } else {
                            "minecraft:plains".to_owned()
                        };
                        let career = if data.get("profession").is_some() {
                            string(data, "profession")?
                        } else {
                            "minecraft:none".to_owned()
                        };
                        mob.villager.biome = Villager::biome(&kind)
                            .ok_or_else(|| invalid("unknown villager variant"))?;
                        mob.villager.profession = Villager::profession(&career)
                            .ok_or_else(|| invalid("unknown villager profession"))?;
                        mob.villager.level = match data.get("level") {
                            Some(&Tag::Int(level)) if (1..=5).contains(&level) => level,
                            None => 1,
                            _ => return Err(invalid("invalid villager level")),
                        };
                    }
                    None if nested => {}
                    None => mob.villager.biome = Villager::for_biome(&biome()?),
                    _ => return Err(invalid("invalid template VillagerData")),
                },
                Kind::IronGolem | Kind::Allay => {}
                Kind::Cat => mob.cat.initialize(random, self.clock.moon().1 >= 0.9),
                Kind::Camel => {
                    // Camel.finalizeSpawn resets the template pose to a
                    // completed stand at the current level time.
                    mob.camel.last_pose_tick = self.clock.game_time().saturating_sub(53).max(0);
                }
                Kind::Horse => {
                    mob.roll_horse(random, None);
                }
                Kind::Sheep => self.wild_variant(&mut mob, &biome()?, random)?,
                Kind::Chicken | Kind::Cow | Kind::Pig => {
                    if kind == Kind::Chicken {
                        self.wild_variant(&mut mob, &biome()?, random)?
                    }
                    random.next_bounded(1);
                    random.next_bounded(if kind == Kind::Pig { 3 } else { 2 });
                }
                _ => unreachable!(),
            }
            if nested {
                igloo::load(&mut mob, fields)?;
            } else if kind == Kind::ZombieVillager {
                // Zombie.finalizeSpawn runs after the template's villager
                // data. Its own age and equipment rolls replace Mob's base
                // finalization, with no group data for a template entity.
                mob.age = 0;
                self.equip(&mut mob, random, None);
            } else {
                random.triangle(0., 0.11485000000000001);
                random.next_float();
            }
            out.push(mob);
        }
        Ok(())
    }
}

#[test]
fn outpost_allay_initial_health_and_motion_roundtrip() -> io::Result<()> {
    for motion in [[-0.009659_f64, -0.078921, 0.], [0.021524, -0.043366, 0.006985]] {
        let mut request = Compound::new();
        request.insert("Pos", Tag::List(vec![Tag::Double(40.5_f64.to_bits()); 3]));
        request.insert("Rotation", Tag::List(vec![Tag::Float(0); 2]));
        request.insert("Health", Tag::Float(10_f32.to_bits()));
        request.insert("Motion", Tag::List(motion.map(|v| Tag::Double(v.to_bits())).to_vec()));
        let mut allay = Mob::new(1, Kind::Allay, position(&request)?, true)?;
        template::load(&mut allay, &request)?;
        assert_eq!((allay.health, allay.pose.motion), (10., motion));
        let loaded = Mob::load(2, &allay.save())?;
        assert_eq!((loaded.health, loaded.pose.motion), (10., motion));
    }
    Ok(())
}

#[test]
fn bastion_region_random_finalizes_hoglin_and_piglin_in_order() -> io::Result<()> {
    let cell = ChunkPos::new(0, 0);
    let mut random = region_random(LegacyRandomSource::new(169), cell);
    assert_eq!(random.clone().next_float(), 0.11570418);
    let tag = Compound::new();
    let mut hoglin = Mob::new(1, Kind::Hoglin, Default::default(), true)?;
    bastion::finalize(&mut hoglin, &tag, &mut random)?;
    assert_eq!(hoglin.age, -24000);
    assert!(!hoglin.gear.left);
    let mut piglin = Mob::new(2, Kind::Piglin, Default::default(), true)?;
    bastion::finalize(&mut piglin, &tag, &mut random)?;
    assert_eq!(piglin.nether.as_ref().unwrap().hunted, 1248);
    assert_eq!(piglin.equipped_item(5).unwrap().id, "minecraft:golden_helmet");
    assert!(piglin.gear.left);
    Ok(())
}
