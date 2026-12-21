//! Preserve the exact attachment height on slabs, stairs and thin blocks.
//! A passenger's connection lease is released on logout.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::level::BuiltinDimension;
use crate::nbt::{Compound, Tag};

impl Cushion {
    pub(in crate::play::world::mobs) fn validate(
        &self,
        registry: &RegistrySnapshot,
        dimension: BuiltinDimension,
    ) -> io::Result<()> {
        let [x, y, z] = self.at();
        if !dimension.build_range().contains(&y)
            || x.unsigned_abs() > 30_000_000
            || z.unsigned_abs() > 30_000_000
            || self.pose.pos[0] != f64::from(x) + 0.5
            || self.pose.pos[2] != f64::from(z) + 0.5
            || self.pose.motion != [0.; 3]
            || self.pose.rotation[1] != 0.
            || ![0., 90., 180., 270.].contains(&self.pose.rotation[0])
            || self.stack.count != 1
            || Self::color(&self.stack.id).is_none()
        {
            return Err(invalid("invalid cushion state"));
        }
        crate::menu::metadata(registry, &self.stack)?;
        Ok(())
    }

    pub(in crate::play::world::mobs) fn record(&self) -> io::Result<Compound> {
        let mut data = EntityRecord::create(Self::KIND, self.uuid, self.pose)?;
        data.insert("block_pos", Tag::IntArray(self.at().to_vec()));
        let dye = Self::color(&self.stack.id).ok_or_else(|| invalid("invalid cushion stack"))?;
        data.insert("color", Tag::String(DYE_COLORS[usize::from(dye)].into()));
        if let Some(name) = self.stack.custom_name() {
            data.insert("CustomName", Tag::String(name.into()));
        }
        Ok(data)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        cushions: Cushions,
    ) -> io::Result<()> {
        if !cushions.is_empty() {
            let entries = cushions
                .into_values()
                .map(|c| c.record().map(Tag::Compound))
                .collect::<io::Result<Vec<_>>>()?;
            root.insert("Cushions", Tag::List(entries));
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn read_all(
        tag: Option<&Tag>,
        uuids: &mut HashSet<[u8; 16]>,
        allocate: &mut impl FnMut() -> io::Result<i32>,
    ) -> io::Result<Cushions> {
        let mut out = Cushions::new();
        let Some(tag) = tag else { return Ok(out) };
        let malformed = || invalid("invalid cushion checkpoint");
        let Tag::List(entries) = tag else {
            return Err(malformed());
        };
        let mut columns = BTreeMap::<(i32, i32), Vec<f64>>::new();
        for entry in entries {
            let Tag::Compound(data) = entry else {
                return Err(malformed());
            };
            let record = EntityRecord::read(data)?;
            let Some(Tag::String(color)) = data.get("color") else {
                return Err(malformed());
            };
            let dye = DYE_COLORS
                .into_iter()
                .find(|name| *color == *name)
                .ok_or_else(malformed)?;
            let mut stack = Item::new(&format!("minecraft:{dye}_cushion"), 1)?;
            if let Some(Tag::String(name)) = data.get("CustomName") {
                stack.set_custom_name(Some(&name.to_string_lossy()))?;
            }
            let id = allocate()?;
            let c = Self {
                id,
                uuid: record.uuid,
                pose: record.pose,
                stack,
                rider: Weak::new(),
                checks: None,
            };
            if !uuids.insert(c.uuid) || &c.record()? != data {
                return Err(malformed());
            }
            let [x, _, z] = c.at();
            columns.entry((x, z)).or_default().push(c.pose.pos[1]);
            out.insert(c.id, c);
        }
        for column in columns.values_mut() {
            column.sort_unstable_by(f64::total_cmp);
            if column.windows(2).any(|v| v[0] + 0.25 > v[1]) {
                return Err(malformed());
            }
        }
        Ok(out)
    }
}
