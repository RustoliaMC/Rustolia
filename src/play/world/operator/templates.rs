use super::{editable, *};
use crate::blocks_extra::{
    rail,
    transform::{Mirror, Rotation},
};
use crate::chunk_wire::ChunkIds;
use crate::data_core::{atomic_write, checked_path, structures};
use crate::nbt::Compound;
use crate::packs::ResourceId;
use crate::protocol_game::{Identifier, ServerboundSetStructureBlockPacket};
use crate::random::{LegacyRandomSource, RandomSource};
use crate::worldgen_templates::loader::{TemplateFileConverter, TemplatePathFactory};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Mutex;

mod entities;
mod jigsaw;

const VOID: &str = "minecraft:structure_void";
const MAX_SIZE: i32 = 48;
type Pos = [i32; 3];

pub(in crate::play::world) type CircuitTemplates = Mutex<BTreeMap<String, Compound>>;

pub(in crate::play::world) fn trigger_structure(
    chunks: &mut Chunks,
    live: &TickWorld,
    range: &Range<i32>,
    dirty: &Dirty,
    root: &Path,
    cache: &CircuitTemplates,
    pos: Pos,
    fields: &Compound,
    mobs: Option<&mobs::Simulation>,
) -> io::Result<()> {
    use crate::protocol_game::{
        Mirror, Rotation, StructureFlags, StructureMode, StructureUpdateType,
    };
    let string = |key| match fields.get(key) {
        Some(Tag::String(value)) => value.to_string_lossy(),
        _ => String::new(),
    };
    let mode = match string("mode").as_str() {
        "SAVE" => StructureMode::Save,
        "LOAD" => StructureMode::Load,
        _ => return Ok(()),
    };
    let name = string("name");
    if name.is_empty() {
        return Ok(());
    }
    let name = name.parse()?;
    let file = TemplateFile::new(root, name)?;
    let int = |key, min, max| match fields.get(key) {
        Some(Tag::Int(value)) => (*value).clamp(min, max) as i8,
        _ => 0,
    };
    let flag = |key| matches!(fields.get(key), Some(Tag::Byte(value)) if *value != 0);
    let offset = ["posX", "posY", "posZ"].map(|key| int(key, -48, 48));
    let size = ["sizeX", "sizeY", "sizeZ"].map(|key| int(key, 0, 48));
    let origin = std::array::from_fn(|axis| pos[axis] + i32::from(offset[axis]));
    let ignore_entities = flag("ignoreEntities");
    if mode == StructureMode::Save {
        let captured = capture(
            &EditableArea {
                chunks,
                live,
                range,
            },
            origin,
            size.map(i32::from),
            mobs.filter(|_| !ignore_entities),
        )?;
        cache
            .lock()
            .unwrap()
            .insert(file.name.to_string(), captured);
        return Ok(());
    }
    let saved = cache.lock().unwrap().get(file.name.as_str()).cloned();
    let template = match saved.as_ref().map_or_else(|| file.read(), Template::read) {
        Ok(template) => template,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let packet = ServerboundSetStructureBlockPacket {
        pos,
        update_type: StructureUpdateType::LoadArea,
        mode,
        name: file.name.to_string(),
        offset,
        size,
        mirror: match string("mirror").as_str() {
            "LEFT_RIGHT" => Mirror::LeftRight,
            "FRONT_BACK" => Mirror::FrontBack,
            _ => Mirror::None,
        },
        rotation: match string("rotation").as_str() {
            "CLOCKWISE_90" => Rotation::Clockwise90,
            "CLOCKWISE_180" => Rotation::Clockwise180,
            "COUNTERCLOCKWISE_90" => Rotation::Counterclockwise90,
            _ => Rotation::None,
        },
        data: String::new(),
        integrity: match fields.get("integrity") {
            Some(Tag::Float(value)) => f32::from_bits(*value).clamp(0., 1.),
            _ => 1.,
        },
        seed: match fields.get("seed") {
            Some(Tag::Long(value)) => *value,
            _ => 0,
        },
        flags: StructureFlags {
            ignore_entities,
            strict: flag("strict"),
            show_air: flag("showair"),
            show_bounding_box: flag("showboundingbox"),
        },
    };
    template.place(chunks, live, dirty, range, (origin, &packet), mobs)
}

pub(super) struct TemplateFile {
    pub name: Identifier,
    root: PathBuf,
    relative: PathBuf,
    canvas_relative: PathBuf,
}

impl TemplateFile {
    fn resource(name: &Identifier) -> io::Result<ResourceId> {
        let (namespace, path) = name.as_str().split_once(':').unwrap();
        if !crate::packs::valid_segment(namespace) || !crate::packs::valid_path(path) {
            return Err(invalid("invalid structure resource location"));
        }
        ResourceId::new(namespace, path)
    }

    pub(super) fn new(root: &Path, name: Identifier) -> io::Result<Self> {
        let resource = Self::resource(&name)?;
        let paths = TemplatePathFactory::new("generated");
        let relative = paths.path_for_template(
            &resource,
            &TemplateFileConverter::new("structures", ".nbt")?,
        )?;
        Ok(Self {
            name,
            root: root.to_owned(),
            relative,
            canvas_relative: paths.path_for_template(&resource, &TemplateFileConverter::nbt())?,
        })
    }

    pub(super) fn read(&self) -> io::Result<Template> {
        let open = |relative| File::open(checked_path(&self.root, relative, false)?);
        let file = match open(&self.relative) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => open(&self.canvas_relative),
            result => result,
        };
        match file {
            Ok(file) => Template::read(&structures::read_nbt(file)?),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && self.name.as_str() == "minecraft:empty" =>
            {
                // The built-in always_pass GameTest uses a one-block air template.
                Ok(Template {
                    size: [1; 3],
                    blocks: vec![TemplateBlock {
                        pos: [0; 3],
                        state: 0,
                        entity: None,
                    }],
                    palettes: vec![vec![BlockState::new("minecraft:air")]],
                    entities: Vec::new(),
                })
            }
            Err(error) => Err(error),
        }
    }

    fn write(&self, template: &Compound) -> io::Result<()> {
        let data = structures::write_nbt(template)?;
        let path = checked_path(&self.root, &self.relative, true)?;
        atomic_write(&path, &data)
    }
}

pub(super) struct Template {
    pub size: Pos,
    blocks: Vec<TemplateBlock>,
    palettes: Vec<Vec<BlockState>>,
    entities: Vec<entities::TemplateEntity>,
}

struct TemplateBlock {
    pos: Pos,
    state: usize,
    entity: Option<Compound>,
}

fn vector(point: Pos) -> Tag {
    Tag::List(point.into_iter().map(Tag::Int).collect())
}

fn read_vector(tag: Option<&Tag>) -> io::Result<Pos> {
    if let Some(Tag::List(values)) = tag
        && let [Tag::Int(x), Tag::Int(y), Tag::Int(z)] = values.as_slice()
    {
        return Ok([*x, *y, *z]);
    }
    Err(invalid("invalid structure vector"))
}

fn read_palette(tag: &Tag) -> io::Result<Vec<BlockState>> {
    let Tag::List(palette) = tag else {
        return Err(invalid("missing structure palette"));
    };
    palette
        .iter()
        .map(|entry| {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid structure palette entry"));
            };
            let state = BlockState::from_nbt(fields.clone()).map_err(io::Error::other)?;
            state.name().to_string_lossy().parse::<ResourceId>()?;
            // Normalize older Name/Properties palettes to the live chunk representation.
            let mut normalized = BlockState::new(state.name().clone());
            if let Some(properties) = state.properties() {
                for (key, value) in properties.iter() {
                    if let Tag::String(value) = value {
                        normalized = normalized.with_property(key.clone(), value.clone());
                    }
                }
            }
            Ok(normalized)
        })
        .collect()
}

impl Template {
    fn read(fields: &Compound) -> io::Result<Self> {
        let size = read_vector(fields.get("size"))?;
        if size.iter().any(|axis| !(0..=MAX_SIZE).contains(axis)) {
            return Err(invalid("structure dimensions exceed editor bounds"));
        }
        let palettes = match fields.get("palettes") {
            Some(Tag::List(palettes)) if !palettes.is_empty() => palettes
                .iter()
                .map(read_palette)
                .collect::<io::Result<Vec<_>>>()?,
            None => vec![read_palette(
                fields
                    .get("palette")
                    .ok_or_else(|| invalid("missing structure palette"))?,
            )?],
            _ => return Err(invalid("invalid structure palettes")),
        };
        let palette_len = palettes.iter().map(Vec::len).min().unwrap();
        let Some(Tag::List(blocks)) = fields.get("blocks") else {
            return Err(invalid("missing structure blocks"));
        };
        let mut positions = HashSet::new();
        let blocks = blocks
            .iter()
            .map(|tag| {
                let Tag::Compound(block) = tag else {
                    return Err(invalid("invalid structure block"));
                };
                let pos = read_vector(block.get("pos"))?;
                if pos
                    .into_iter()
                    .zip(size)
                    .any(|(point, length)| !(0..length).contains(&point))
                    || !positions.insert(pos)
                {
                    return Err(invalid("invalid or duplicate structure block position"));
                }
                let Some(&Tag::Int(state)) = block.get("state") else {
                    return Err(invalid("missing structure block state"));
                };
                let state = state as usize;
                if state >= palette_len {
                    return Err(invalid("unknown structure palette index"));
                }
                let entity = match block.get("nbt") {
                    Some(Tag::Compound(entity))
                        if matches!(entity.get("id"), Some(Tag::String(_))) =>
                    {
                        Some(entity.clone())
                    }
                    None => None,
                    _ => return Err(invalid("invalid structure block entity")),
                };
                Ok(TemplateBlock { pos, state, entity })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            size,
            blocks,
            palettes,
            entities: entities::read(fields.get("entities")),
        })
    }

    pub(super) fn place(
        self,
        chunks: &mut Chunks,
        live: &TickWorld,
        dirty: &Dirty,
        range: &Range<i32>,
        (origin, packet): (Pos, &ServerboundSetStructureBlockPacket),
        mobs: Option<&mobs::Simulation>,
    ) -> io::Result<()> {
        let mirror = Mirror::ALL[packet.mirror as usize];
        let rotation = Rotation::from_id(packet.rotation as i32);
        let transform = rotation.rotation().compose(mirror.rotation());
        let seed = if packet.seed == 0 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64
        } else {
            packet.seed
        };
        let integrity = packet.integrity < 1.0;
        let [x, y, z] = origin;
        let hash = i64::from(x.wrapping_mul(3129871)) ^ (i64::from(z) * 116129781) ^ i64::from(y);
        let position_seed = hash
            .wrapping_mul(hash)
            .wrapping_mul(42317861)
            .wrapping_add(hash.wrapping_mul(11))
            >> 16;
        let mut random = LegacyRandomSource::new(if integrity { seed } else { position_seed });
        let palette = &self.palettes[random.next_bounded(self.palettes.len() as i32) as usize];
        let palette: Vec<_> = palette
            .iter()
            .map(|state| transform_state(state, mirror, rotation))
            .collect();
        let mut batch = BlockBatch::default();
        let area = EditableArea {
            chunks,
            live,
            range,
        };
        for block in self.blocks {
            let state = &palette[block.state];
            if *state.name() == VOID || (integrity && random.next_float() > packet.integrity) {
                continue;
            }
            let pos = crate::blocks_extra::offset(origin, transform.rotate_vector(block.pos))
                .ok_or_else(unavailable)?;
            batch.stage(&area, pos, state, block.entity)?;
        }
        batch.commit(chunks, dirty, packet.flags.strict);
        if !packet.flags.ignore_entities
            && let Some(sim) = mobs
        {
            let area = EditableArea {
                chunks,
                live,
                range,
            };
            for entity in self.entities {
                entity.place(&area, sim, origin, mirror, rotation);
            }
        }
        Ok(())
    }
}

pub(super) struct EditableArea<'a> {
    pub chunks: &'a Chunks,
    pub live: &'a TickWorld,
    pub range: &'a Range<i32>,
}

impl EditableArea<'_> {
    fn key(&self, pos: Pos) -> io::Result<ChunkPos> {
        let key = chunk_at(pos, self.range)?;
        editable(self.chunks, self.live, key).ok_or_else(unavailable)?;
        Ok(key)
    }
}

type BlockUpdate = (Pos, BlockState, BlockState, u64);

#[derive(Default)]
struct BlockBatch(BTreeMap<ChunkPos, (ChunkData, Vec<BlockUpdate>)>);

impl BlockBatch {
    fn stage(
        &mut self,
        area: &EditableArea<'_>,
        pos: Pos,
        state: &BlockState,
        entity: Option<Compound>,
    ) -> io::Result<()> {
        let key = chunk_at(pos, area.range)?;
        let loaded = area.chunks.get(&key).ok_or_else(unavailable)?;
        if loaded
            .registry
            .as_ref()
            .is_some_and(|registry| registry.block_id(state).is_none())
        {
            return Err(invalid("unknown structure palette state"));
        }
        let (snapshot, updates) = match self.0.entry(key) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                area.key(pos)?;
                let snapshot = loaded.chunk.read().unwrap().as_ref().clone();
                entry.insert((snapshot, Vec::new()))
            }
        };
        let before = snapshot.block_revision();
        let old = snapshot.place_structure_block(pos, state.clone(), entity)?;
        let revision = snapshot.block_revision();
        if revision != before {
            updates.push((pos, old, state.clone(), revision));
        }
        Ok(())
    }

    fn commit(self, chunks: &mut Chunks, dirty: &Dirty, strict: bool) {
        let count = self.0.values().map(|(_, updates)| updates.len()).sum();
        let mut publication = watchers::Publication::bulk(count, strict);
        let _pending = dirty.publication();
        let mut edits = Vec::with_capacity(self.0.len());
        for (key, (snapshot, updates)) in self.0 {
            if updates.is_empty() {
                continue;
            }
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.replace(Arc::new(snapshot));
            dirty.mark(key, loaded);
            edits.push((key, updates));
        }
        for (key, updates) in edits {
            let loaded = chunks.get_mut(&key).unwrap();
            for (pos, old, state, revision) in updates {
                publication.push(loaded, pos, &old, &state, false, revision);
                if old != state {
                    loaded.container_shape_changed(pos);
                }
            }
        }
        publication.finish();
    }
}

fn unavailable() -> io::Error {
    invalid("structure extends outside editable resident chunks")
}

fn chunk_at([x, y, z]: Pos, range: &Range<i32>) -> io::Result<ChunkPos> {
    if !range.contains(&y)
        || !(-30_000_000..30_000_000).contains(&x)
        || !(-30_000_000..30_000_000).contains(&z)
    {
        return Err(unavailable());
    }
    Ok(ChunkPos::new(x >> 4, z >> 4))
}

pub(super) fn save(
    area: &EditableArea<'_>,
    file: &TemplateFile,
    origin: Pos,
    size: Pos,
    mobs: Option<&mobs::Simulation>,
) -> io::Result<()> {
    file.write(&capture(area, origin, size, mobs)?)
}

fn capture(
    area: &EditableArea<'_>,
    origin: Pos,
    size: Pos,
    mobs: Option<&mobs::Simulation>,
) -> io::Result<Compound> {
    let mut residents = Vec::new();
    let mut blocks = Vec::new();
    let mut palette = Vec::new();
    let mut indices = BTreeMap::new();
    if size.into_iter().all(|axis| axis > 0) {
        let end = std::array::from_fn(|axis| origin[axis] + size[axis] - 1);
        let first = chunk_at(origin, area.range)?;
        let last = chunk_at(end, area.range)?;
        for cx in first.x..=last.x {
            for cz in first.z..=last.z {
                let key = ChunkPos::new(cx, cz);
                editable(area.chunks, area.live, key).ok_or_else(unavailable)?;
                if let Some(sim) = mobs {
                    residents.extend(sim.capture_template_entities(key, origin, size));
                }
                let chunk = area.chunks[&key].chunk.read().unwrap();
                let entities = block_entities(&chunk)?;
                for y in origin[1]..=end[1] {
                    for z in origin[2].max(cz << 4)..=end[2].min((cz << 4) + 15) {
                        for x in origin[0].max(cx << 4)..=end[0].min((cx << 4) + 15) {
                            let state = chunk.block(x, y, z).ok_or_else(unavailable)?;
                            if *state.name() == VOID {
                                continue;
                            }
                            let tag = palette_entry(state);
                            let key = crate::nbt::write_network(&tag).map_err(io::Error::other)?;
                            let index = *indices.entry(key).or_insert_with(|| {
                                let index = palette.len() as i32;
                                palette.push(tag);
                                index
                            });
                            let local = [x - origin[0], y - origin[1], z - origin[2]];
                            let mut block: Compound =
                                [("pos", vector(local)), ("state", Tag::Int(index))]
                                    .into_iter()
                                    .collect();
                            if let Some(entity) = entities.get(&[x, y, z]) {
                                let mut entity = (*entity).clone();
                                for key in ["x", "y", "z", "keepPacked"] {
                                    entity.remove(key);
                                }
                                block.insert("nbt", Tag::Compound(entity));
                            }
                            blocks.push(Tag::Compound(block));
                        }
                    }
                }
            }
        }
    }
    residents.sort_unstable_by_key(|(id, _, _)| *id);
    Ok([
        ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
        (
            "size",
            vector(if size.contains(&0) { [0; 3] } else { size }),
        ),
        ("palette", Tag::List(palette)),
        ("blocks", Tag::List(blocks)),
        (
            "entities",
            Tag::List(
                residents
                    .into_iter()
                    .map(|(_, pos, nbt)| entities::TemplateEntity::capture(pos, origin, nbt))
                    .collect(),
            ),
        ),
    ]
    .into_iter()
    .collect())
}

fn block_entities(chunk: &ChunkData) -> io::Result<BTreeMap<Pos, &Compound>> {
    let mut entities = BTreeMap::new();
    for tag in chunk.block_entities().map_err(io::Error::other)? {
        let Tag::Compound(fields) = tag else {
            return Err(invalid("invalid structure source block entity"));
        };
        if let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
            (fields.get("x"), fields.get("y"), fields.get("z"))
        {
            entities.insert([x, y, z], fields);
        }
    }
    Ok(entities)
}

fn palette_entry(state: &BlockState) -> Tag {
    let mut fields: Compound = [("id", Tag::String(state.name().clone()))]
        .into_iter()
        .collect();
    if let Some(properties) = state.properties() {
        fields.insert("properties", Tag::Compound(properties.clone()));
    }
    Tag::Compound(fields)
}

fn transform_state(state: &BlockState, mirror: Mirror, rotation: Rotation) -> BlockState {
    const DIRECTIONS: [&str; 4] = ["north", "east", "south", "west"];
    let direction = |name: &str| {
        let index = DIRECTIONS.iter().position(|&dir| dir == name)?;
        let mirrored = match mirror {
            Mirror::None => index,
            Mirror::LeftRight => (6 - index) % 4,
            Mirror::FrontBack => (4 - index) % 4,
        };
        Some(DIRECTIONS[(mirrored + rotation as usize) % 4])
    };
    let reflected = mirror != Mirror::None;
    let quarter_turn = matches!(
        rotation,
        Rotation::Clockwise90 | Rotation::Counterclockwise90
    );
    let mut result = state.clone();
    if let Some(properties) = state.properties() {
        for (key, tag) in properties.iter() {
            let Tag::String(value) = tag else { continue };
            let key = key.to_string_lossy();
            let value = value.to_string_lossy();
            let next = match (key.as_str(), value.as_str()) {
                ("facing" | "horizontal_facing", facing) => direction(facing).map(str::to_owned),
                ("axis", "x") if quarter_turn => Some("z".into()),
                ("axis", "z") if quarter_turn => Some("x".into()),
                ("rotation", value) => value
                    .parse()
                    .ok()
                    .and_then(|i| mirror.mirror_index(i, 16))
                    .and_then(|i| rotation.rotate_index(i, 16))
                    .map(|i| i.to_string()),
                ("orientation", value) => value.split_once('_').map(|(a, b)| {
                    format!(
                        "{}_{}",
                        direction(a).unwrap_or(a),
                        direction(b).unwrap_or(b)
                    )
                }),
                ("shape", shape) => {
                    if let Ok(shape) = shape.parse() {
                        Some(rail::transform_shape(shape, mirror, rotation).name().into())
                    } else if state.name().to_string_lossy().ends_with("_stairs")
                        && stair_shape_flips(state, mirror, shape)
                    {
                        flip_side(shape)
                    } else {
                        None
                    }
                }
                ("hinge", value) if reflected => flip_side(value),
                _ => None,
            };
            if let Some(next) = next {
                result = result.with_property(key.as_str(), next);
            } else if let Some(key) = direction(&key) {
                result = result.with_property(key, value);
            }
        }
    }
    result
}

fn stair_shape_flips(state: &BlockState, mirror: Mirror, shape: &str) -> bool {
    match (
        mirror,
        state
            .property("facing")
            .map(|facing| facing.to_string_lossy())
            .as_deref(),
    ) {
        (Mirror::LeftRight, Some("north" | "south")) => true,
        (Mirror::FrontBack, Some("east" | "west")) => shape.starts_with("outer_"),
        _ => false,
    }
}

fn flip_side(value: &str) -> Option<String> {
    if let Some(prefix) = value.strip_suffix("left") {
        Some(format!("{prefix}right"))
    } else {
        value
            .strip_suffix("right")
            .map(|prefix| format!("{prefix}left"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_locations_reject_unsafe_segments() -> io::Result<()> {
        let root = Path::new("world");
        for name in [
            "",
            "../outside",
            "pack:a/../outside",
            "pack:/absolute",
            "pack:trailing/",
            "pack:double//slash",
            "pack:./local",
            "..:name",
            ".:name",
        ] {
            assert!(TemplateFile::new(root, name.parse()?).is_err(), "{name}");
        }
        assert_eq!(
            TemplateFile::new(root, "pack:sub/floor".parse()?)?.relative,
            Path::new("generated/pack/structures/sub/floor.nbt")
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn generated_templates_do_not_follow_symlinks() -> io::Result<()> {
        let world = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        std::os::unix::fs::symlink(outside.path(), world.path().join("generated"))?;
        let file = TemplateFile::new(world.path(), "pack:outside".parse()?)?;
        assert!(file.read().is_err());
        assert!(file.write(&Compound::new()).is_err());
        assert_eq!(outside.path().read_dir()?.count(), 0);
        Ok(())
    }
}

#[test]
fn lane_b_template_rail_transform_preserves_raised_end_and_curve() {
    for (shape, expected) in [
        ("ascending_south", "ascending_east"),
        ("north_east", "south_west"),
        ("north_south", "east_west"),
    ] {
        let rail = BlockState::new("minecraft:rail")
            .with_property("shape", shape)
            .with_property("waterlogged", "true");
        let transformed = transform_state(&rail, Mirror::LeftRight, Rotation::Clockwise90);
        assert_eq!(*transformed.property("shape").unwrap(), expected);
        assert_eq!(*transformed.property("waterlogged").unwrap(), "true");
    }
}
