//! Keep the anchor independent of the rectangle center. The variant's
//! dimensions are resolved from the current registry before activation.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

impl Painting {
    pub(in crate::play::world::mobs) fn resolve(&mut self, sim: &Simulation) -> io::Result<()> {
        self.size = sim
            .registry
            .id(Item::PAINTING_TABLE, &self.variant)
            .and_then(|id| sim.painting_variants.sizes.get(id as usize))
            .copied()
            .ok_or_else(|| invalid("unknown saved painting variant"))?;
        let (pose, body) = self.geometry();
        let range = sim.dimension.build_range();
        if self.pose != pose
            || body.min[1] < f64::from(range.start)
            || body.max[1] > f64::from(range.end)
        {
            return Err(invalid("invalid painting attachment"));
        }
        crate::menu::metadata(&sim.registry, &self.stack()?)?;
        Ok(())
    }

    pub(in crate::play::world::mobs) fn record(&self) -> io::Result<Compound> {
        let mut tag = EntityRecord::create(Item::PAINTING, self.uuid, self.pose)?;
        tag.insert("block_pos", Tag::IntArray(self.pos.to_vec()));
        tag.insert(
            "facing",
            Tag::Byte([2, 0, 1, 3][usize::from(self.face - 2)]),
        );
        tag.insert("variant", Tag::String(self.variant.as_str().into()));
        if let Some(name) = &self.name {
            tag.insert("CustomName", Tag::String(name.as_str().into()));
        }
        self.java_nbt.apply(&mut tag);
        Ok(tag)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        paintings: Paintings,
    ) -> io::Result<()> {
        if !paintings.is_empty() {
            let rows = paintings
                .into_values()
                .map(|p| p.record().map(Tag::Compound))
                .collect::<io::Result<_>>()?;
            root.insert("Paintings", Tag::List(rows));
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn read_all(
        tag: Option<&Tag>,
        uuids: &mut HashSet<[u8; 16]>,
        allocate: &mut impl FnMut() -> io::Result<i32>,
    ) -> io::Result<Paintings> {
        let mut output = Paintings::new();
        let Some(tag) = tag else { return Ok(output) };
        let malformed = || invalid("invalid painting checkpoint");
        let Tag::List(rows) = tag else {
            return Err(malformed());
        };
        for row in rows {
            let Tag::Compound(data) = row else {
                return Err(malformed());
            };
            let p = Self::from_record(allocate()?, data)?;
            if !uuids.insert(p.uuid)
                || p.pos[0].unsigned_abs() > 30_000_000
                || p.pos[2].unsigned_abs() > 30_000_000
                || &p.record()? != data
            {
                return Err(malformed());
            }
            output.insert(p.id, p);
        }
        Ok(output)
    }

    fn from_record(id: i32, data: &Compound) -> io::Result<Self> {
        let malformed = || invalid("invalid painting record");
        let entity = EntityRecord::read(data)?;
        let (Some(Tag::IntArray(anchor)), Some(&Tag::Byte(face @ 0..=3)), Some(Tag::String(key))) = (
            data.get("block_pos"),
            data.get("facing"),
            data.get("variant"),
        ) else {
            return Err(malformed());
        };
        let p = Self {
            id,
            uuid: entity.uuid,
            pose: entity.pose,
            pos: anchor.as_slice().try_into().map_err(|_| malformed())?,
            face: [3, 4, 2, 5][face as usize],
            variant: key.to_string_lossy(),
            size: [0, 0],
            checks: None,
            java_nbt: Default::default(),
            name: match data.get("CustomName") {
                Some(Tag::String(s)) => Some(s.to_string_lossy()),
                None => None,
                _ => return Err(malformed()),
            },
        };
        if entity.id != Item::PAINTING
            || p.pos[0].unsigned_abs() > 30_000_000
            || p.pos[2].unsigned_abs() > 30_000_000
        {
            return Err(malformed());
        }
        Ok(p)
    }

    pub(in crate::play::world::mobs) fn load_java(
        id: i32,
        fields: &Compound,
        registry: &RegistrySnapshot,
        dimensions: &[[u8; 2]],
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<Self> {
        let mut painting = Self::from_record(id, fields)?;
        painting.size = registry
            .id(Item::PAINTING_TABLE, &painting.variant)
            .and_then(|id| dimensions.get(id as usize))
            .copied()
            .ok_or_else(|| invalid("unknown painting variant"))?;
        let (pose, body) = painting.geometry();
        let range = dimension.build_range();
        if body.min[1] < f64::from(range.start) || body.max[1] > f64::from(range.end) {
            return Err(invalid("painting outside build range"));
        }
        painting.pose = pose;
        crate::menu::metadata(registry, &painting.stack()?)?;
        painting.java_nbt = store::JavaNbt::retain(fields, painting.record()?, true);
        Ok(painting)
    }
}
