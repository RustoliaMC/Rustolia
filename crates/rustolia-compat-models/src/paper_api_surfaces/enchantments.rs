#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EnchantmentRarity {
    Common = 10,
    Uncommon = 5,
    Rare = 2,
    VeryRare = 1,
}
impl EnchantmentRarity {
    pub const fn weight(self) -> u8 {
        self as u8
    }
}
