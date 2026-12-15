//! EnchantWithLevelsFunction uses the on_random_loot holder set rather
//! than the table's in_enchanting_table set. The pin extends the same
//! non_treasure prefix with four entries, in the order checked below.
use super::*;

pub(crate) struct LootEnchanting {
    inputs: Vec<Input>,
    rules: Vec<Rule>,
}

// Enchantments.bootstrap, BOOTS_EXCLUSIVE and BOW_EXCLUSIVE. These also
// supply the possible book levels outside the ordinary table rules.
type Extra = (
    &'static str,
    &'static str,
    i32,
    &'static [[i32; 2]],
    Option<&'static str>,
);
const EXTRAS: [Extra; 4] = [
    (
        "minecraft:binding_curse",
        "minecraft:enchantable/equippable",
        1,
        &[[25, 50]],
        None,
    ),
    (
        "minecraft:vanishing_curse",
        "minecraft:enchantable/vanishing",
        1,
        &[[25, 50]],
        None,
    ),
    (
        "minecraft:frost_walker",
        "minecraft:enchantable/foot_armor",
        2,
        &[[10, 25], [20, 35]],
        Some("minecraft:depth_strider"),
    ),
    (
        "minecraft:mending",
        "minecraft:enchantable/durability",
        2,
        &[[25, 75]],
        Some("minecraft:infinity"),
    ),
];

impl Enchanting {
    pub(crate) fn trade_book_limit(&self, registry: &RegistrySnapshot, id: u32) -> Option<i32> {
        let name = registry.name(REGISTRY, id)?;
        self.rules
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.costs.len() as i32)
            .or_else(|| {
                EXTRAS
                    .iter()
                    .find(|r| r.0 == name)
                    .map(|r| r.3.len() as i32)
            })
    }

    /// Vanilla on_traded_equipment and in_enchanting_table are both ordered
    /// as non_treasure. Preserve the primary and conflict masks by checking
    /// this before reusing select without the enchanting-table clue draw.
    pub(crate) fn traded_equipment(
        &self,
        item: &Item,
        random: &mut impl RandomSource,
        cost: i32,
        order: &[u32],
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Item>> {
        if !self.rules.iter().map(|r| r.id).eq(order.iter().copied()) {
            return Err(invalid("unexpected trade enchantment order"));
        }
        let Some(&input) = registry
            .id("minecraft:item", &item.id)
            .and_then(|id| self.inputs.get(id as usize))
            .filter(|i| i.value != 0)
        else {
            return Ok(None);
        };
        let enchantments = Self::select(&self.rules, random, input, cost);
        if enchantments.is_empty() {
            return Ok(None);
        }
        Offer {
            cost,
            clue: None,
            enchantments,
        }
        .apply(item, registry)
        .map(Some)
    }

    pub(crate) fn loot_rules(&self, registry: &RegistrySnapshot) -> io::Result<LootEnchanting> {
        let item = "minecraft:item";
        let loot = "minecraft:on_random_loot";
        let tags = registry.selected_tag_ids(|table, name| {
            (table == REGISTRY && name == loot)
                || (table == item && name.starts_with("minecraft:enchantable/"))
        })?;
        let ordered = tags
            .get(&(REGISTRY, loot))
            .ok_or_else(|| invalid("missing on_random_loot tag"))?;
        let mut rules = self.rules.clone();
        let mut inputs = self.inputs.clone();
        if ordered.len() != rules.len() + EXTRAS.len()
            || ordered.len() > 64
            || !rules
                .iter()
                .map(|r| r.id)
                .eq(ordered[..rules.len()].iter().copied())
        {
            return Err(invalid("unexpected random loot enchantment order"));
        }
        for (name, target, weight, costs, except) in EXTRAS {
            let index = rules.len();
            let id = ordered[index];
            if registry.name(REGISTRY, id) != Some(name) {
                return Err(invalid("unexpected random loot enchantment"));
            }
            let mask = 1u64 << index;
            for &i in tags
                .get(&(item, target))
                .ok_or_else(|| invalid("missing enchantable item tag"))?
            {
                let input = inputs
                    .get_mut(i as usize)
                    .ok_or_else(|| invalid("missing enchantment input"))?;
                input.primary |= mask;
            }
            let mut conflicts = mask;
            if let Some(other) = except {
                let i = rules
                    .iter()
                    .position(|r| registry.name(REGISTRY, r.id) == Some(other))
                    .ok_or_else(|| invalid("missing exclusive enchantment"))?;
                conflicts |= 1 << i;
                rules[i].conflicts |= mask;
            }
            rules.push(Rule {
                id,
                weight,
                costs: costs.to_vec(),
                conflicts,
            });
        }
        Ok(LootEnchanting { inputs, rules })
    }
}

impl LootEnchanting {
    /// Select all enchantments before converting a book. The enchanting
    /// table's book penalty and clue draw do not apply to loot.
    pub(crate) fn enchant(
        &self,
        item: &Item,
        random: &mut impl RandomSource,
        cost: i32,
        registry: &RegistrySnapshot,
    ) -> io::Result<Item> {
        let mut input = *registry
            .id("minecraft:item", &item.id)
            .and_then(|id| self.inputs.get(id as usize))
            .filter(|i| i.value != 0)
            .ok_or_else(|| invalid("missing enchantable loot item"))?;
        if item.id == "minecraft:book" {
            // EnchantmentHelper.getAvailableEnchantmentResults admits
            // books for every holder, including the four loot-only rules.
            input.primary = u64::MAX;
        }
        Offer {
            cost,
            clue: None,
            enchantments: Enchanting::select(&self.rules, random, input, cost),
        }
        .apply(item, registry)
    }
}
