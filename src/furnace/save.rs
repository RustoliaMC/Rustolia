use super::*;
use crate::nbt::{Compound, Tag};

fn timer(root: &Compound, key: &str) -> io::Result<i32> {
    match root.get(key) {
        None => Ok(0),
        Some(&Tag::Int(n)) if n >= 0 => Ok(n),
        _ => Err(invalid("invalid furnace time")),
    }
}

impl Furnace {
    /// Native saves are produced by this simulation. Imported timers must
    /// describe a resumable tick, and every stored recipe must still have an
    /// XP entry in this kind's table before a result take clears the ledger.
    pub(crate) fn compatible_copy(&self, tables: &Furnaces) -> bool {
        let kind = &tables.kinds[self.kind as usize];
        self.lit_remaining <= self.lit_total
            && (self.cooking == 0
                || (self.cooking < self.cooking_total
                    && self.slots[0]
                        .as_ref()
                        .is_some_and(|input| kind.recipes.contains_key(&input.id))))
            && (self.speed == 1. || kind.fuels.values().any(|fuel| fuel.speed == self.speed))
            && self.used.iter().all(|(id, &count)| {
                (1..i32::MAX).contains(&count)
                    && kind
                        .experience
                        .get(id)
                        .is_some_and(|xp| count as f32 * xp < i32::MAX as f32)
            })
    }

    /// Project the simulation fields. ChunkData writes changes back onto the
    /// original block entity, retaining unrelated fields there.
    pub fn from_nbt(root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let Some(Tag::String(name)) = root.get("id") else {
            return Err(invalid("missing furnace type"));
        };
        let kind = FurnaceKind::from_block(&name.to_string_lossy())
            .ok_or_else(|| invalid("unexpected furnace type"))?;
        if ["Lock", "lock", "LootTable", "LootTableSeed"]
            .into_iter()
            .any(|k| root.get(k).is_some())
            || !matches!(root.get("keepPacked"), None | Some(Tag::Byte(0)))
            || root
                .get("components")
                .is_some_and(|v| !matches!(v,Tag::Compound(fields) if fields.is_empty()))
        {
            return Err(invalid("unsupported locked, packed or patched furnace"));
        }
        let mut furnace = Self::new(kind);
        furnace.lit_remaining = timer(root, "lit_time_remaining")?;
        furnace.lit_total = timer(root, "lit_total_time")?;
        furnace.cooking = timer(root, "cooking_time_spent")?;
        furnace.cooking_total = timer(root, "cooking_total_time")?;
        furnace.speed = match root.get("speed_multiplier") {
            Some(&Tag::Float(bits))
                if f32::from_bits(bits).is_finite() && f32::from_bits(bits) >= 0. =>
            {
                f32::from_bits(bits)
            }
            None => 1.,
            _ => return Err(invalid("invalid furnace fuel speed")),
        };
        match root.get("Paper.CookSpeedMultiplier") {
            Some(&Tag::Double(bits)) => furnace.set_cook_speed_multiplier(f64::from_bits(bits))?,
            None => (),
            _ => return Err(invalid("invalid furnace cook multiplier")),
        }
        if let Some(used) = root.get("RecipesUsed") {
            let Tag::Compound(counts) = used else {
                return Err(invalid("invalid furnace recipe ledger"));
            };
            for (id, value) in counts.iter() {
                let Tag::Int(count) = value else {
                    return Err(invalid("invalid furnace recipe count"));
                };
                let name = id.to_string_lossy();
                if *count < 0 || name.is_empty() || furnace.used.insert(name, *count).is_some() {
                    return Err(invalid("invalid furnace recipe entry"));
                }
            }
        }
        let Some(Tag::List(items)) = root.get("Items") else {
            return Err(invalid("missing furnace inventory"));
        };
        if items.len() > 3 {
            return Err(invalid("oversized furnace inventory"));
        }
        for tag in items {
            let Tag::Compound(fields) = tag else {
                return Err(invalid("invalid furnace inventory"));
            };
            if fields.iter().any(|(key, _)| {
                !matches!(
                    key.to_string_lossy().as_str(),
                    "Slot" | "id" | "count" | "components"
                )
            }) {
                return Err(invalid("unrecognized furnace stack field"));
            }
            let slot = match fields.get("Slot") {
                None => 0,
                Some(&Tag::Byte(n)) if (0..3).contains(&n) => n as usize,
                _ => return Err(invalid("invalid furnace slot")),
            };
            let stack = Item::parse(fields)?;
            stack_limit(&stack, registry)?;
            if furnace.slots[slot].replace(stack).is_some() {
                return Err(invalid("duplicate furnace slot"));
            }
        }
        Ok(furnace)
    }

    pub fn to_nbt(&self, [x, y, z]: [i32; 3], registry: &RegistrySnapshot) -> io::Result<Compound> {
        let mut items = Vec::new();
        for (slot, stack) in self.slots.iter().enumerate() {
            if let Some(item) = stack {
                stack_limit(item, registry)?;
                items.push(item.compound(Some(slot)));
            }
        }
        let mut used = Compound::new();
        for (name, n) in &self.used {
            used.insert(name.as_str(), Tag::Int(*n));
        }
        Ok([
            ("id", Tag::String(self.kind.name().into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("components", Tag::Compound(Compound::new())),
            ("keepPacked", Tag::Byte(0)),
            ("Items", Tag::List(items)),
            ("RecipesUsed", Tag::Compound(used)),
            ("lit_time_remaining", Tag::Int(self.lit_remaining)),
            ("lit_total_time", Tag::Int(self.lit_total)),
            ("cooking_time_spent", Tag::Int(self.cooking)),
            ("cooking_total_time", Tag::Int(self.cooking_total)),
            ("speed_multiplier", Tag::Float(self.speed.to_bits())),
            (
                "Paper.CookSpeedMultiplier",
                Tag::Double(self.paper_speed.to_bits()),
            ),
        ]
        .into_iter()
        .collect())
    }
}
