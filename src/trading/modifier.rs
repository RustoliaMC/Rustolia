use super::*;
use crate::loot_tables::LootStack;

impl Definition {
    pub(super) fn result(
        &self,
        registry: &RegistrySnapshot,
        params: &LootParams<'_>,
        random: &mut XoroshiroRandomSource,
    ) -> io::Result<Option<(Item, i32)>> {
        let Some(modifier) = &self.modifier else {
            return Ok(Some((self.sell.clone(), 0)));
        };
        let Tag::Compound(fields) = self.sell.compound(None) else {
            unreachable!()
        };
        let stack = LootStack::from_nbt(&fields, registry)?;
        let mut stack = modifier.apply(stack, params, random)?;
        if stack.is_empty() {
            return Ok(None);
        }
        let context = params.world.entity_context(params.origin());
        let prototype = params.world.item_components(&stack.id);
        let mut extra = match stack.component(&prototype, "minecraft:additional_trade_cost") {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        if let Some(double) = &self.double
            && let Some(Tag::Compound(enchantments)) =
                stack.component(&prototype, "minecraft:stored_enchantments")
            && enchantments.iter().any(|(name, _)| {
                double.contains(
                    context.components,
                    "minecraft:enchantment",
                    &name.to_string_lossy(),
                )
            })
        {
            extra = extra.wrapping_mul(2);
        }
        stack.components.remove("minecraft:additional_trade_cost");
        let result = Item::parse(&stack.to_nbt(registry)?)?;
        Ok(Some((result, extra)))
    }
}
