use super::*;
use crate::chunk::operator::{Edit, STRUCTURE, StructureArea, TEST_INSTANCE};
use crate::nbt::Tag;
use crate::protocol_game::{
    ClientboundTestInstanceBlockStatus, Component, StructureMode, StructureUpdateType,
    TestInstanceAction, Vec3i,
};

mod templates;

pub(in crate::play) enum OperatorUpdate {
    None,
    Message(&'static str, Option<String>),
    TestStatus(Box<ClientboundTestInstanceBlockStatus>),
}

fn editable(chunks: &Chunks, live: &TickWorld, key: ChunkPos) -> Option<()> {
    editable_column(chunks, live, key, false)
}

fn editable_column(
    chunks: &Chunks,
    live: &TickWorld,
    key: ChunkPos,
    in_place_java: bool,
) -> Option<()> {
    let loaded = chunks.get(&key)?;
    (live.owns(key)
        && (!loaded.copied || in_place_java)
        && loaded.editable
        && loaded.writing.strong_count() == 0)
        .then_some(())
}

impl World {
    pub(in crate::play) fn edit_operator_block(
        &self,
        view: &View,
        edit: Edit,
    ) -> io::Result<OperatorUpdate> {
        let [x, y, z] = edit.pos();
        let key = ChunkPos::new(x >> 4, z >> 4);
        let in_place_java = self.in_place_java();
        if (self.copied() && !in_place_java)
            || !self.dimension().build_range().contains(&y)
            || view.chunk(key).is_none()
        {
            return Ok(OperatorUpdate::None);
        }
        let center = view.center;
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let root = self.save.root().to_owned();
        let mobs = self.mobs.clone();
        let range = self.dimension().build_range();
        self.dispatch(center, RequestMode::Resident, move |chunks| {
            if editable_column(chunks, &live, key, in_place_java).is_none() {
                return Ok(OperatorUpdate::None);
            }
            let mut snapshot = chunks
                .get(&key)
                .unwrap()
                .chunk
                .read()
                .unwrap()
                .as_ref()
                .clone();
            if let Edit::TestInstance(packet) = &edit
                && matches!(
                    packet.action,
                    TestInstanceAction::Query | TestInstanceAction::Init
                )
            {
                if !snapshot
                    .block(x, y, z)
                    .is_some_and(|state| *state.name() == TEST_INSTANCE)
                {
                    return Ok(OperatorUpdate::None);
                }
                let mut tests = crate::gametest::TestInstanceRegistry::new();
                crate::gametest::GameTestInstances::bootstrap(&mut tests);
                let test = packet
                    .data
                    .test
                    .as_ref()
                    .and_then(|id| id.as_str().parse().ok())
                    .and_then(|id| tests.get(&id));
                let status = test.map_or_else(
                    || {
                        Component::translatable("test_instance.description.no_test", vec![])
                            .with_color(crate::chat::TextColor::named("red").unwrap())
                    },
                    |test| test.describe(),
                );
                let size = if packet.action == TestInstanceAction::Query {
                    test.and_then(|test| {
                        let name = test.data().structure.as_str().parse().ok()?;
                        let file = templates::TemplateFile::new(&root, name).ok()?;
                        let template = file.read().ok()?;
                        let [x, y, z] = template.size;
                        Some(Vec3i { x, y, z })
                    })
                } else {
                    None
                };
                return Ok(OperatorUpdate::TestStatus(Box::new(
                    ClientboundTestInstanceBlockStatus { status, size },
                )));
            }

            let pos = edit.pos();
            let Edit::Structure(mut packet) = edit else {
                if let Some((old, state)) = snapshot.edit_operator_block(edit, None)? {
                    publish(chunks, &dirty, key, snapshot, pos, &old, &state);
                }
                return Ok(OperatorUpdate::None);
            };
            if !snapshot
                .block(x, y, z)
                .is_some_and(|state| *state.name() == STRUCTURE)
            {
                return Ok(OperatorUpdate::None);
            }

            let raw_name = std::mem::take(&mut packet.name);
            let file = raw_name
                .parse()
                .ok()
                .and_then(|name| templates::TemplateFile::new(&root, name).ok());
            let mut placement = None;
            let mut area = None;
            let requested_area = (packet.offset.map(i32::from), packet.size.map(i32::from));
            let feedback = if let Some(file) = &file {
                packet.name = file.name.to_string();
                let key = match packet.update_type {
                    StructureUpdateType::UpdateData | StructureUpdateType::SaveArea => None,
                    StructureUpdateType::ScanArea => {
                        if packet.mode == StructureMode::Save {
                            area = scan(chunks, &live, pos, &packet.name);
                        }
                        Some(if area.is_some() {
                            "structure_block.size_success"
                        } else {
                            "structure_block.size_failure"
                        })
                    }
                    StructureUpdateType::LoadArea if packet.mode == StructureMode::Load => {
                        Some(match file.read() {
                            Ok(template) => {
                                area = Some((requested_area.0, template.size));
                                if template.size == requested_area.1 {
                                    placement = Some(template);
                                }
                                "structure_block.load_prepare"
                            }
                            Err(_) => "structure_block.load_not_found",
                        })
                    }
                    StructureUpdateType::LoadArea => Some("structure_block.load_not_found"),
                };
                key.map_or(OperatorUpdate::None, |key| {
                    OperatorUpdate::Message(
                        key,
                        (key != "structure_block.size_failure").then(|| packet.name.clone()),
                    )
                })
            } else {
                OperatorUpdate::Message("structure_block.invalid_structure_name", Some(raw_name))
            };
            let Some((old, state)) =
                snapshot.edit_operator_block(Edit::Structure(packet.clone()), area)?
            else {
                return Ok(OperatorUpdate::None);
            };
            publish(chunks, &dirty, key, snapshot, pos, &old, &state);

            let origin = std::array::from_fn(|axis| pos[axis] + requested_area.0[axis]);
            if let Some(file) = file.filter(|_| packet.update_type == StructureUpdateType::SaveArea)
            {
                let saved = packet.mode == StructureMode::Save
                    && templates::save(
                        &templates::EditableArea {
                            chunks,
                            live: &live,
                            range: &range,
                        },
                        &file,
                        origin,
                        requested_area.1,
                        mobs.get().filter(|_| !packet.flags.ignore_entities),
                    )
                    .is_ok();
                Ok(OperatorUpdate::Message(
                    if saved {
                        "structure_block.save_success"
                    } else {
                        "structure_block.save_failure"
                    },
                    Some(packet.name),
                ))
            } else if let Some(template) = placement
                && template
                    .place(chunks, &live, &dirty, &range, (origin, &packet), mobs.get())
                    .is_ok()
            {
                Ok(OperatorUpdate::Message(
                    "structure_block.load_success",
                    Some(packet.name),
                ))
            } else {
                Ok(feedback)
            }
        })?
    }
}

fn publish(
    chunks: &mut Chunks,
    dirty: &Dirty,
    key: ChunkPos,
    snapshot: ChunkData,
    pos: [i32; 3],
    old: &BlockState,
    state: &BlockState,
) {
    let loaded = chunks.get_mut(&key).unwrap();
    loaded.replace(Arc::new(snapshot));
    dirty.mark(key, loaded);
    loaded.publish(pos, old, state);
}

fn scan(chunks: &Chunks, live: &TickWorld, origin: [i32; 3], name: &str) -> Option<StructureArea> {
    let [x, _, z] = origin;
    let xmin = x - 80;
    let xmax = x + 80;
    let zmin = z - 80;
    let zmax = z + 80;
    let mut corners = 0;
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    // Inspect only resident columns owned by this region. A scan cannot
    // acquire chunks or read block entities on a different region thread.
    for cx in (xmin >> 4)..=(xmax >> 4) {
        for cz in (zmin >> 4)..=(zmax >> 4) {
            let key = ChunkPos::new(cx, cz);
            let Some(loaded) = chunks.get(&key).filter(|_| live.owns(key)) else {
                continue;
            };
            let chunk = loaded.chunk.read().unwrap();
            for record in chunk.block_entities().ok()? {
                let Tag::Compound(fields) = record else {
                    continue;
                };
                if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == STRUCTURE)
                    || !matches!(fields.get("mode"), Some(Tag::String(mode)) if *mode == "CORNER")
                    || !matches!(fields.get("name"), Some(Tag::String(value)) if *value == name)
                {
                    continue;
                }
                let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                else {
                    continue;
                };
                if !(xmin..=xmax).contains(&x)
                    || !(zmin..=zmax).contains(&z)
                    || [x, y, z] == origin
                    || !chunk
                        .block(x, y, z)
                        .is_some_and(|state| *state.name() == STRUCTURE)
                {
                    continue;
                }
                corners += 1;
                for (axis, point) in [x, y, z].into_iter().enumerate() {
                    min[axis] = min[axis].min(point);
                    max[axis] = max[axis].max(point);
                }
            }
        }
    }
    if corners == 0 {
        return None;
    }
    if corners == 1 {
        for (axis, point) in origin.into_iter().enumerate() {
            min[axis] = min[axis].min(point);
            max[axis] = max[axis].max(point);
        }
    }
    let offset = std::array::from_fn(|axis| min[axis] - origin[axis] + 1);
    let size = std::array::from_fn(|axis| max[axis] - min[axis] - 1);
    size.into_iter()
        .all(|length| length > 0)
        .then_some((offset, size))
}
