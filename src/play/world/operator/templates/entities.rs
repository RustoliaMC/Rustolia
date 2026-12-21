use super::*;
use crate::auxiliary::{EntityPose, EntityRecord};
use crate::blocks_extra::Direction;
use crate::level::BuiltinDimension;
use mobs::portal::JavaTree;
use std::sync::Mutex;

#[derive(Clone)]
pub(super) struct TemplateEntity {
    pos: [f64; 3],
    block_pos: Pos,
    nbt: Compound,
}

pub(super) fn read(tag: Option<&Tag>) -> Vec<TemplateEntity> {
    let Some(Tag::List(entries)) = tag else {
        return Vec::new();
    };
    entries.iter().filter_map(TemplateEntity::read).collect()
}

fn doubles(pos: [f64; 3]) -> Tag {
    Tag::List(pos.map(|value| Tag::Double(value.to_bits())).into())
}

impl TemplateEntity {
    fn read(tag: &Tag) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let Tag::List(pos) = fields.get("pos")? else {
            return None;
        };
        let &[Tag::Double(x), Tag::Double(y), Tag::Double(z)] = pos.as_slice() else {
            return None;
        };
        let pos = [x, y, z].map(f64::from_bits);
        let block_pos = block_pos(fields.get("blockPos"))?;
        let Tag::Compound(nbt) = fields.get("nbt")? else {
            return None;
        };
        let Tag::String(id) = nbt.get("id")? else {
            return None;
        };
        id.to_string_lossy().parse::<ResourceId>().ok()?;
        pos.into_iter().all(f64::is_finite).then(|| Self {
            pos,
            block_pos,
            nbt: nbt.clone(),
        })
    }

    pub(super) fn capture(pos: [f64; 3], origin: Pos, mut nbt: Compound) -> Tag {
        let block_pos = block_pos(nbt.get("block_pos"))
            .unwrap_or_else(|| pos.map(|value| value.floor() as i32));
        let pos = std::array::from_fn(|axis| pos[axis] - f64::from(origin[axis]));
        nbt.remove("UUID");
        Self {
            pos,
            block_pos: std::array::from_fn(|axis| block_pos[axis] - origin[axis]),
            nbt,
        }
        .to_tag()
    }

    pub(super) fn to_tag(&self) -> Tag {
        Tag::Compound(
            [
                ("pos", doubles(self.pos)),
                ("blockPos", vector(self.block_pos)),
                ("nbt", Tag::Compound(self.nbt.clone())),
            ]
            .into_iter()
            .collect(),
        )
    }

    pub(super) fn place(
        self,
        area: &EditableArea<'_>,
        sim: &mobs::Simulation,
        origin: Pos,
        mirror: Mirror,
        rotation: Rotation,
    ) {
        let result = (|| {
            let (pos, anchor) = self.destination(origin, mirror, rotation)?;
            area.key(anchor)?;
            area.key(pos.map(|value| value.floor() as i32))?;
            let mut fields = self.nbt;
            prepare_record(&mut fields, pos, anchor, mirror, rotation)?;
            let name = entity_id(&fields)?;
            let tree = load_tree(&fields, &sim.registry, sim.dimension);
            match tree {
                Ok(tree) => sim.publish_java_trees(&Mutex::new(vec![tree])),
                Err(error)
                    if fields.get("Passengers").is_none()
                        && (name == "minecraft:armor_stand"
                            || crate::mobs::Kind::from_id(&name).is_some()) =>
                {
                    // Legacy summon-shaped mob and stand data can be less
                    // complete than a Java entity record.
                    eprintln!("Template entity {name} at {pos:?} used legacy loading: {error}");
                    sim.place_template_entity(pos, fields);
                    Ok(())
                }
                Err(error) => Err(error),
            }
        })();
        if let Err(error) = result {
            eprintln!("Could not place template entity at {origin:?}: {error}");
        }
    }

    fn destination(
        &self,
        origin: Pos,
        mirror: Mirror,
        rotation: Rotation,
    ) -> io::Result<([f64; 3], Pos)> {
        let local = transform(self.pos, mirror, rotation);
        let pos = std::array::from_fn(|axis| f64::from(origin[axis]) + local[axis]);
        let transform = rotation.rotation().compose(mirror.rotation());
        let anchor = crate::blocks_extra::offset(origin, transform.rotate_vector(self.block_pos))
            .ok_or_else(unavailable)?;
        Ok((pos, anchor))
    }
}

fn block_pos(tag: Option<&Tag>) -> Option<Pos> {
    match tag {
        Some(Tag::IntArray(values)) => values.as_slice().try_into().ok(),
        _ => read_vector(tag).ok(),
    }
}

fn entity_id(fields: &Compound) -> io::Result<String> {
    let Some(Tag::String(name)) = fields.get("id") else {
        return Err(invalid("missing template entity type"));
    };
    Ok(name.to_string_lossy().parse::<ResourceId>()?.to_string())
}

fn load_tree(
    fields: &Compound,
    registry: &RegistrySnapshot,
    dimension: BuiltinDimension,
) -> io::Result<JavaTree> {
    let painting_dimensions = if entity_id(fields)? == "minecraft:painting" {
        registry.painting_dimensions()?
    } else {
        Vec::new()
    };
    JavaTree::load(fields, registry, &painting_dimensions, dimension)
}

fn prepare_record(
    fields: &mut Compound,
    pos: [f64; 3],
    anchor: Pos,
    mirror: Mirror,
    rotation: Rotation,
) -> io::Result<()> {
    let name = entity_id(fields)?;
    let floats = |tag: Option<&Tag>| match tag {
        Some(Tag::List(values)) => match values.as_slice() {
            &[Tag::Float(yaw), Tag::Float(pitch)] => Ok([yaw, pitch].map(f32::from_bits)),
            _ => Err(invalid("invalid template entity rotation")),
        },
        None => Ok([0.; 2]),
        _ => Err(invalid("invalid template entity rotation")),
    };
    let [yaw, pitch] = floats(fields.get("Rotation"))?;
    let motion = match fields.get("Motion") {
        Some(Tag::List(values)) => match values.as_slice() {
            &[Tag::Double(x), Tag::Double(y), Tag::Double(z)] => [x, y, z].map(f64::from_bits),
            _ => return Err(invalid("invalid template entity motion")),
        },
        None => [0.; 3],
        _ => return Err(invalid("invalid template entity motion")),
    };
    let pose = EntityPose {
        pos,
        motion,
        rotation: [transform_yaw(yaw, mirror, rotation), pitch],
        grounded: matches!(fields.get("OnGround"), Some(Tag::Byte(1))),
    };
    let mut uuid = [0; 16];
    getrandom::fill(&mut uuid).map_err(io::Error::other)?;
    uuid[6] = (uuid[6] & 15) | 64;
    uuid[8] = (uuid[8] & 63) | 128;
    for (key, value) in EntityRecord::create(&name, uuid, pose)?.iter() {
        fields.insert(key.clone(), value.clone());
    }

    // The persistent mob loader expects fields that vanilla supplies
    // by default when a structure contains a sparse entity record.
    if let Some(kind) = crate::mobs::Kind::from_id(&name) {
        let defaults = [
            ("Health", Tag::Float(kind.max_health().to_bits())),
            ("HurtTime", Tag::Short(0)),
            ("PersistenceRequired", Tag::Byte(0)),
        ];
        for (key, value) in defaults {
            if fields.get(key).is_none() {
                fields.insert(key, value);
            }
        }
    }
    if name == "minecraft:painting" && fields.get("variant").is_none() {
        fields.insert("variant", Tag::String("minecraft:kebab".into()));
    }

    let (key, directions, default) = match name.as_str() {
        "minecraft:painting" => ("facing", &PAINTING_DIRECTIONS[..], 0),
        "minecraft:item_frame" | "minecraft:glow_item_frame" => {
            ("Facing", &FRAME_DIRECTIONS[..], 0)
        }
        _ => ("", &[][..], 0),
    };
    if !directions.is_empty() {
        let index = match fields.get(key) {
            None => default,
            Some(Tag::Byte(value)) => *value as usize,
            _ => return Err(invalid("invalid template attachment facing")),
        };
        let facing = *directions
            .get(index)
            .ok_or_else(|| invalid("invalid template attachment facing"))?;
        let facing = mirror.mirror(rotation.rotate(facing));
        let index = directions.iter().position(|&side| side == facing).unwrap();
        fields.insert(key, Tag::Byte(index as i8));
    }
    if !directions.is_empty() || fields.get("block_pos").is_some() {
        fields.insert("block_pos", Tag::IntArray(anchor.to_vec()));
    }

    if let Some(tag) = fields.get_mut("Passengers") {
        let Tag::List(riders) = tag else {
            return Err(invalid("invalid template passengers"));
        };
        for rider in riders {
            let Tag::Compound(rider) = rider else {
                return Err(invalid("invalid template passenger"));
            };
            prepare_record(rider, pos, anchor, mirror, rotation)?;
        }
    }
    Ok(())
}

const PAINTING_DIRECTIONS: [Direction; 4] = [
    Direction::South,
    Direction::West,
    Direction::North,
    Direction::East,
];
const FRAME_DIRECTIONS: [Direction; 6] = [
    Direction::Down,
    Direction::Up,
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];

fn transform([mut x, y, mut z]: [f64; 3], mirror: Mirror, rotation: Rotation) -> [f64; 3] {
    match mirror {
        Mirror::None => (),
        Mirror::LeftRight => z = 1. - z,
        Mirror::FrontBack => x = 1. - x,
    }
    match rotation {
        Rotation::None => [x, y, z],
        Rotation::Clockwise90 => [1. - z, y, x],
        Rotation::Clockwise180 => [1. - x, y, 1. - z],
        Rotation::Counterclockwise90 => [z, y, 1. - x],
    }
}

fn transform_yaw(yaw: f32, mirror: Mirror, rotation: Rotation) -> f32 {
    let mut wrapped = yaw % 360.;
    if wrapped >= 180. {
        wrapped -= 360.;
    } else if wrapped < -180. {
        wrapped += 360.;
    }
    let mirrored = match mirror {
        Mirror::None => wrapped,
        Mirror::FrontBack => -wrapped,
        Mirror::LeftRight => 180. - wrapped,
    };
    (wrapped + 90. * rotation.id() as f32) + (mirrored - yaw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_template_entity_layout_and_transforms() {
        let original = [11.25, 65.5, -2.75];
        let nbt = [
            ("id", Tag::String("minecraft:pig".into())),
            ("UUID", Tag::IntArray(vec![1, 2, 3, 4])),
            ("Pos", doubles(original)),
        ]
        .into_iter()
        .collect();
        let saved = TemplateEntity::capture(original, [10, 65, -3], nbt);
        let Tag::Compound(fields) = &saved else {
            panic!()
        };
        assert_eq!(fields.get("blockPos"), Some(&vector([1, 0, 0])));
        let entity = TemplateEntity::read(&saved).unwrap();
        assert_eq!(entity.pos, [1.25, 0.5, 0.25]);
        assert_eq!(entity.nbt.get("UUID"), None);
        assert_eq!(entity.nbt.get("Pos"), Some(&doubles(original)));
        assert_eq!(entity.to_tag(), saved);
        assert_eq!(
            transform(entity.pos, Mirror::FrontBack, Rotation::Clockwise90),
            [0.75, 0.5, -0.25]
        );
        assert_eq!(
            transform_yaw(30., Mirror::FrontBack, Rotation::Clockwise90),
            60.
        );
        assert_eq!(
            transform_yaw(30., Mirror::LeftRight, Rotation::Counterclockwise90),
            420.
        );
    }

    #[test]
    fn template_entities_spawn_with_anchors_and_nested_data() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = crate::play::PlaySettings::default();
        let (mut world, executor) = World::open(root.path(), crate::tick::TickRate::default())?;
        world.registry = Some(registry.clone());
        world.time = Some(crate::play::time::Time::start(
            root.path(),
            &registry,
            &world,
            None,
        )?);
        world.install_mobs(
            root.path(),
            registry,
            crate::play::Roster::default().entities(),
            &settings,
            false,
        )?;
        let key = ChunkPos::new(0, 0);
        let (_view, _) = world.watch(key)?;
        world
            .live
            .control(key)
            .unwrap()
            .post(crate::tick::Action::Pause)
            .unwrap();
        world.call(key, |_| ())?;
        world.call(key, |_| ())?;
        let live = world.live.clone();
        let mobs = world.mobs.clone();
        world.call(key, move |chunks| -> io::Result<()> {
            let area = EditableArea { chunks, live: &live, range: &(-64..320) };
            let sim = mobs.get().unwrap();
            let fixtures = [
                r#"{id:"minecraft:villager",VillagerData:{type:"minecraft:plains",profession:"minecraft:none",level:1}}"#,
                r#"{id:"minecraft:armor_stand",ShowArms:1b,Pose:{Head:[10.0f,0.0f,0.0f]},equipment:{head:{id:"minecraft:carved_pumpkin",count:1}}}"#,
                r#"{id:"minecraft:item_frame",Facing:3b,ItemRotation:2b,Item:{id:"minecraft:stick",count:1},block_pos:[I;200,70,200]}"#,
                r#"{id:"minecraft:painting",facing:0b,variant:"minecraft:kebab",block_pos:[I;200,70,200]}"#,
                r#"{id:"minecraft:pig",Passengers:[{id:"minecraft:chicken",UUID:[I;1,2,3,4],Pos:[900.0d,65.0d,900.0d],Foreign:{keep:23}}]}"#,
                r#"{id:"minecraft:marker",data:{nested:[{keep:5}]}}"#,
                r#"{id:"minecraft:block_display",block_state:{Name:"minecraft:stone"}}"#,
            ];
            for (x, raw) in fixtures.into_iter().enumerate() {
                let mut nbt = crate::nbt::snbt::compound(raw).map_err(io::Error::other)?;
                nbt.insert("UUID", Tag::IntArray(vec![1, 2, 3, 4]));
                TemplateEntity { pos: [0.25, 0.25, 0.25], block_pos: [0, 0, 1], nbt }
                    .place(&area, sim, [4 + x as i32, 65, 8], Mirror::None, Rotation::Clockwise90);
            }
            let (_, groups, objects) = sim.capture_java_entities(|| ());
            let mut saved = BTreeMap::new();
            objects.encode(&groups, &Mutex::new(Vec::new()), 100, |_, _, nbt| {
                saved.insert(entity_id(&nbt)?, nbt);
                Ok(())
            })?;
            assert_eq!(saved.len(), fixtures.len(), "{:?}", saved.keys());
            let get = |name: &str| &saved[&format!("minecraft:{name}")];
            assert!(get("villager").get("VillagerData").is_some());
            assert!(get("armor_stand").get("Pose").is_some());
            assert!(get("armor_stand").get("equipment").is_some());
            assert_eq!(get("item_frame").get("block_pos"), Some(&Tag::IntArray(vec![5, 65, 8])));
            assert_eq!(get("item_frame").get("Facing"), Some(&Tag::Byte(4)));
            assert_eq!(get("item_frame").get("ItemRotation"), Some(&Tag::Byte(2)));
            assert_eq!(get("painting").get("block_pos"), Some(&Tag::IntArray(vec![6, 65, 8])));
            assert_eq!(get("painting").get("facing"), Some(&Tag::Byte(1)));
            assert_eq!(get("marker").get("data"), crate::nbt::snbt::compound("{data:{nested:[{keep:5}]}}").unwrap().get("data"));
            assert!(get("block_display").get("block_state").is_some());
            let Some(Tag::List(riders)) = get("pig").get("Passengers") else {
                panic!("missing template passenger");
            };
            let Tag::Compound(rider) = &riders[0] else { panic!("expected passenger compound") };
            assert_eq!(entity_id(rider)?, "minecraft:chicken");
            assert_eq!(rider.get("Foreign"), crate::nbt::snbt::compound("{Foreign:{keep:23}}").unwrap().get("Foreign"));
            assert_ne!(rider.get("UUID"), Some(&Tag::IntArray(vec![1, 2, 3, 4])));
            Ok(())
        })??;
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn template_entity_preserves_distinct_anchor_and_nested_payload() {
        let nbt = crate::nbt::snbt::compound(
            r#"{id:"minecraft:pig",Tags:["marker"],Passengers:[{id:"minecraft:chicken",Health:2.0f}]}"#,
        )
        .unwrap();
        let entry = Tag::Compound(
            [
                ("pos", doubles([0.25, 1., 0.75])),
                ("blockPos", vector([0, 1, 1])),
                ("nbt", Tag::Compound(nbt)),
            ]
            .into_iter()
            .collect(),
        );
        let encoded = crate::nbt::write_network(&entry).unwrap();
        let (decoded, length) =
            crate::nbt::read_network_prefix(&encoded, Default::default()).unwrap();
        assert_eq!(length, encoded.len());
        assert_eq!(TemplateEntity::read(&decoded).unwrap().to_tag(), entry);
    }
}
