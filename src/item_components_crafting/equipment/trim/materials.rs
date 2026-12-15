super::super::super::identifiers! {
    QUARTZ => "quartz",
    IRON => "iron",
    NETHERITE => "netherite",
    REDSTONE => "redstone",
    COPPER => "copper",
    GOLD => "gold",
    EMERALD => "emerald",
    DIAMOND => "diamond",
    LAPIS => "lapis",
    AMETHYST => "amethyst",
    RESIN => "resin",
}

pub const COLORS: [u32; IDS.len()] = [
    14931140, 15527148, 6445145, 9901575, 11823181, 14594349, 1155126, 7269586, 4288151, 10116294,
    16545810,
];
pub const PALETTES: &[&str] = &[
    "quartz",
    "iron",
    "iron_darker",
    "netherite",
    "netherite_darker",
    "redstone",
    "copper",
    "copper_darker",
    "gold",
    "gold_darker",
    "emerald",
    "diamond",
    "diamond_darker",
    "lapis",
    "amethyst",
    "resin",
];

pub fn bootstrap() -> impl Iterator<Item = (&'static str, u32, String, String)> {
    IDS.iter().copied().zip(COLORS).map(|(id, color)| {
        let key = super::super::super::Identifier::parse(id).expect("built-in trim key");
        (
            id,
            color,
            format!("minecraft:trim/{}", &id["minecraft:".len()..]),
            super::description_id("trim_material", &key),
        )
    })
}
