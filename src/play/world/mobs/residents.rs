//! SinglePoolElement places fractional entity positions, then runs each
//! mob's structure finalization. The chunk's processed marker belongs to
//! the complete batch, even if a resident later moves to another chunk.
mod bastion;
mod igloo;
mod template;
use super::*;
use crate::mobs::{SpawnOrigin, Villager};
use crate::nbt::{Compound, Tag};
use crate::random::{PositionalRandomFactory, RandomSource, XoroshiroRandomSource};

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
    let pose = EntityPose {
        pos: [*x, *y, *z].map(f64::from_bits),
        rotation: [*yaw, *pitch].map(f32::from_bits),
        ..Default::default()
    };
    pose.validate()?;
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
    ) -> io::Result<()> {
        let generator = save
            .generator()
            .ok_or_else(|| invalid("template outside generated terrain"))?;
        let cell = chunk.pos();
        let mut random = XoroshiroRandomSource::new(generator.seed())
            .fork_positional()
            .from_hash_of("minecraft:worldgen_region_random")
            .fork_positional()
            .at(cell.x << 4, 0, cell.z << 4);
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
            mob.age = match fields.get("Age") {
                None => 0,
                Some(&Tag::Int(age)) if (-24000..=6000).contains(&age) => age,
                _ => return Err(invalid("invalid village resident age")),
            };
            if nested {
                template::load(&mut mob, fields)?;
                if matches!(kind, Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin) {
                    bastion::finalize(&mut mob, fields, &mut random)?;
                    out.push(mob);
                    continue;
                }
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
                Kind::Cat => mob.cat.initialize(&mut random, self.clock.moon().1 >= 0.9),
                Kind::Camel => {
                    // Camel.finalizeSpawn resets the template pose to a
                    // completed stand at the current level time.
                    mob.camel.last_pose_tick = self.clock.game_time().saturating_sub(53).max(0);
                }
                Kind::Horse => {
                    mob.roll_horse(&mut random, None);
                }
                Kind::Sheep => self.wild_variant(&mut mob, &biome()?, &mut random)?,
                Kind::Chicken | Kind::Cow | Kind::Pig => {
                    if kind == Kind::Chicken {
                        self.wild_variant(&mut mob, &biome()?, &mut random)?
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
                self.equip(&mut mob, &mut random, None);
            } else {
                random.triangle(0., 0.11485000000000001);
                random.next_float();
            }
            out.push(mob);
        }
        Ok(())
    }
}
