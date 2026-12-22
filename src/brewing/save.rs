use super::*;

impl BrewingStand {
    /// Copies admit the pinned vanilla timing profile only. A new stand
    /// leaves the totals at zero until the first fuel charge or brew.
    pub(crate) fn compatible_copy(&self, tables: &Brewing) -> bool {
        let [remaining, fuel, duration, capacity] = self.data;
        self.speed == 1.
            && matches!(duration, 0 | 400)
            && matches!(capacity, 0 | 20)
            && (0..=duration).contains(&remaining)
            && (0..=capacity).contains(&fuel)
            && self.slots[..3].iter().flatten().all(|item| tables.is_bottle(item))
            // The last dragon's breath leaves an empty bottle in slot 3.
            && self.slots[3].as_ref().is_none_or(|item| {
                tables.is_reagent(item) || tables.remainders.values().any(|r| r == item)
            })
            && self.slots[4].as_ref().is_none_or(|item| {
                tables.fuels.get(&item.id).is_some_and(|fuel| fuel.uses == 20 && fuel.speed == 1.)
            })
    }

    pub fn from_nbt(root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        if !matches!(root.get("id"),Some(Tag::String(id)) if *id==STAND)
            || ["Lock", "lock", "LootTable", "LootTableSeed"]
                .iter()
                .any(|key| root.get(key).is_some())
            || !matches!(root.get("keepPacked"), None | Some(Tag::Byte(0)))
            || !matches!(
                root.get("CustomName"),
                None | Some(Tag::String(_) | Tag::Compound(_) | Tag::List(_))
            )
            || root
                .get("components")
                .is_some_and(|v| !matches!(v, Tag::Compound(fields) if fields.is_empty()))
        {
            return Err(invalid("unsupported brewing stand data"));
        }
        let timer = |key, default| match root.get(key) {
            None => Ok(default),
            Some(&Tag::Int(n)) if n >= 0 => Ok(n),
            _ => Err(invalid("invalid brewing timer")),
        };
        let data = [
            timer("BrewTime", 0)?,
            timer("Fuel", 0)?,
            timer("total_brew_time", 400)?,
            timer("total_fuel", 20)?,
        ];
        let speed = match root.get("speed_multiplier") {
            None => 1.,
            Some(&Tag::Float(bits))
                if f32::from_bits(bits).is_finite() && f32::from_bits(bits) >= 0. =>
            {
                f32::from_bits(bits)
            }
            _ => return Err(invalid("invalid brewing speed")),
        };
        let Some(Tag::List(items)) = root.get("Items") else {
            return Err(invalid("missing brewing inventory"));
        };
        let mut slots: [Option<Item>; 5] = Default::default();
        for value in items {
            let Tag::Compound(fields) = value else {
                return Err(invalid("invalid brewing stack"));
            };
            if fields.iter().any(|(key, _)| {
                !matches!(
                    key.to_string_lossy().as_str(),
                    "id" | "count" | "components" | "Slot"
                )
            }) {
                return Err(invalid("unrecognized brewing item field"));
            }
            let index = match fields.get("Slot") {
                None => 0,
                Some(&Tag::Byte(n @ 0..=4)) => n as usize,
                _ => return Err(invalid("invalid brewing slot")),
            };
            let stack = Item::parse(fields)?;
            menu::metadata(registry, &stack)?;
            // BrewEvent may replace a bottle with a stackable result. The
            // item's stack limit was checked above, insertion rules apply in set_slots.
            if slots[index].replace(stack).is_some() {
                return Err(invalid("duplicate brewing slot"));
            }
        }
        let ingredient = slots[3]
            .as_ref()
            .filter(|_| data[0] > 0)
            .map(|i| i.id.clone());
        Ok(Self {
            slots,
            data,
            speed,
            ingredient,
        })
    }

    pub fn to_nbt(&self, [x, y, z]: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Compound> {
        let mut items = Vec::new();
        for (index, item) in self.slots.iter().enumerate() {
            if let Some(item) = item {
                menu::metadata(registry, item)?;
                items.push(item.compound(Some(index)));
            }
        }
        Ok([
            ("id", Tag::String(STAND.into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("components", Tag::Compound(Compound::new())),
            ("keepPacked", Tag::Byte(0)),
            ("Items", Tag::List(items)),
            ("BrewTime", Tag::Int(self.data[0])),
            ("Fuel", Tag::Int(self.data[1])),
            ("total_brew_time", Tag::Int(self.data[2])),
            ("total_fuel", Tag::Int(self.data[3])),
            ("speed_multiplier", Tag::Float(self.speed.to_bits())),
        ]
        .into_iter()
        .collect())
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn populated_java_brewing_stand_retains_foreign_block_entity_fields() -> io::Result<()> {
    use crate::chunk::BlockState;
    use crate::region::ChunkPos;
    use crate::storage::flat_chunk;

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut chunk = flat_chunk(ChunkPos::new(0, 0));
    let [x, y, z] = [1, 64, 1];
    chunk
        .set_block(x, y, z, BlockState::new(STAND))
        .map_err(io::Error::other)?;
    let mut fields = chunk.into_nbt();
    let mut stand = BrewingStand::default();
    stand.slots[4] = Some(Item::parse(&crate::nbt::snbt::compound(
        r#"{id:"minecraft:blaze_powder",count:2,components:{"minecraft:custom_data":{marker:[L;2L,3L]}}}"#,
    ).map_err(io::Error::other)?)?);
    let mut saved = stand.to_nbt([x, y, z], &registry)?;
    saved.insert("example:counter", Tag::Long(37));
    fields.insert("block_entities", Tag::List(vec![Tag::Compound(saved)]));
    let mut chunk = crate::chunk::ChunkData::from_nbt(fields).map_err(io::Error::other)?;
    let tables = Brewing::load(VANILLA_BREWING, &registry)?;
    assert!(
        chunk
            .copied_brewing_stand([x, y, z], &registry, &tables)
            .is_some()
    );
    let mut opened = chunk.brewing_stand(x, y, z, &registry)?;
    assert_eq!(opened.slots[4], stand.slots[4]);
    opened.data[1] = 3;
    chunk.set_brewing_stand(x, y, z, &opened, &registry)?;
    let saved = chunk.into_nbt().remove("block_entities").unwrap();
    let Tag::List(records) = saved else {
        panic!("missing block entities")
    };
    let [Tag::Compound(saved)] = records.as_slice() else {
        panic!("missing brewing stand")
    };
    assert_eq!(saved.get("example:counter"), Some(&Tag::Long(37)));
    assert_eq!(saved.get("Fuel"), Some(&Tag::Int(3)));
    Ok(())
}
