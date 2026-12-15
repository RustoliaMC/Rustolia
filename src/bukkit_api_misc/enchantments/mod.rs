//! `org.bukkit.enchantments` enchantment contracts.
//!
//! [`EnchantmentKind`] enumerates the enchantments that Paper exposes as `public
//! static final` registry fields. [`Enchantment`] carries the abstract
//! attributes (max level, cost, conflicts) as plain data, [`EnchantmentTarget`]
//! reproduces the deprecated item-target matching, and [`EnchantmentOffer`]
//! models a villager offer. [`EnchantmentWrapper`] delegates to another kind.

/// The enchantments registered as `public static final` fields on Paper's
/// `Enchantment`, keyed to the `minecraft:enchantment` registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnchantmentKind {
    Protection,
    FireProtection,
    FeatherFalling,
    BlastProtection,
    ProjectileProtection,
    Respiration,
    AquaAffinity,
    Thorns,
    DepthStrider,
    FrostWalker,
    BindingCurse,
    Sharpness,
    Smite,
    BaneOfArthropods,
    Knockback,
    FireAspect,
    Looting,
    SweepingEdge,
    Efficiency,
    SilkTouch,
    Unbreaking,
    Fortune,
    Power,
    Punch,
    Flame,
    Infinity,
    LuckOfTheSea,
    Lure,
    Loyalty,
    Impaling,
    Riptide,
    Channeling,
    Multishot,
    QuickCharge,
    Piercing,
    Density,
    Breach,
    WindBurst,
    Mending,
    VanishingCurse,
    SoulSpeed,
    SwiftSneak,
    Lunge,
}

impl EnchantmentKind {
    /// The registry key for this enchantment.
    pub const fn key(self) -> &'static str {
        match self {
            EnchantmentKind::Protection => "protection",
            EnchantmentKind::FireProtection => "fire_protection",
            EnchantmentKind::FeatherFalling => "feather_falling",
            EnchantmentKind::BlastProtection => "blast_protection",
            EnchantmentKind::ProjectileProtection => "projectile_protection",
            EnchantmentKind::Respiration => "respiration",
            EnchantmentKind::AquaAffinity => "aqua_affinity",
            EnchantmentKind::Thorns => "thorns",
            EnchantmentKind::DepthStrider => "depth_strider",
            EnchantmentKind::FrostWalker => "frost_walker",
            EnchantmentKind::BindingCurse => "binding_curse",
            EnchantmentKind::Sharpness => "sharpness",
            EnchantmentKind::Smite => "smite",
            EnchantmentKind::BaneOfArthropods => "bane_of_arthropods",
            EnchantmentKind::Knockback => "knockback",
            EnchantmentKind::FireAspect => "fire_aspect",
            EnchantmentKind::Looting => "looting",
            EnchantmentKind::SweepingEdge => "sweeping_edge",
            EnchantmentKind::Efficiency => "efficiency",
            EnchantmentKind::SilkTouch => "silk_touch",
            EnchantmentKind::Unbreaking => "unbreaking",
            EnchantmentKind::Fortune => "fortune",
            EnchantmentKind::Power => "power",
            EnchantmentKind::Punch => "punch",
            EnchantmentKind::Flame => "flame",
            EnchantmentKind::Infinity => "infinity",
            EnchantmentKind::LuckOfTheSea => "luck_of_the_sea",
            EnchantmentKind::Lure => "lure",
            EnchantmentKind::Loyalty => "loyalty",
            EnchantmentKind::Impaling => "impaling",
            EnchantmentKind::Riptide => "riptide",
            EnchantmentKind::Channeling => "channeling",
            EnchantmentKind::Multishot => "multishot",
            EnchantmentKind::QuickCharge => "quick_charge",
            EnchantmentKind::Piercing => "piercing",
            EnchantmentKind::Density => "density",
            EnchantmentKind::Breach => "breach",
            EnchantmentKind::WindBurst => "wind_burst",
            EnchantmentKind::Mending => "mending",
            EnchantmentKind::VanishingCurse => "vanishing_curse",
            EnchantmentKind::SoulSpeed => "soul_speed",
            EnchantmentKind::SwiftSneak => "swift_sneak",
            EnchantmentKind::Lunge => "lunge",
        }
    }
}

/// The abstract attributes of an enchantment, from `Enchantment`'s abstract
/// methods, held as data so the contract is usable without a live registry.
#[derive(Clone, Debug, PartialEq)]
pub struct Enchantment {
    kind: EnchantmentKind,
    max_level: i32,
    start_level: i32,
    min_cost: i32,
    max_cost: i32,
    anvil_cost: i32,
    treasure: bool,
    cursed: bool,
    tradeable: bool,
    discoverable: bool,
    conflicts: Vec<EnchantmentKind>,
    target: EnchantmentTarget,
}

impl Enchantment {
    /// Construct an enchantment with its observable attributes.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: EnchantmentKind,
        max_level: i32,
        start_level: i32,
        min_cost: i32,
        max_cost: i32,
        anvil_cost: i32,
        treasure: bool,
        cursed: bool,
        tradeable: bool,
        discoverable: bool,
        conflicts: Vec<EnchantmentKind>,
        target: EnchantmentTarget,
    ) -> Self {
        Enchantment {
            kind,
            max_level,
            start_level,
            min_cost,
            max_cost,
            anvil_cost,
            treasure,
            cursed,
            tradeable,
            discoverable,
            conflicts,
            target,
        }
    }

    pub fn kind(&self) -> EnchantmentKind {
        self.kind
    }

    pub fn max_level(&self) -> i32 {
        self.max_level
    }

    pub fn start_level(&self) -> i32 {
        self.start_level
    }

    pub fn is_treasure(&self) -> bool {
        self.treasure
    }

    pub fn is_cursed(&self) -> bool {
        self.cursed
    }

    pub fn is_tradeable(&self) -> bool {
        self.tradeable
    }

    pub fn is_discoverable(&self) -> bool {
        self.discoverable
    }

    pub fn anvil_cost(&self) -> i32 {
        self.anvil_cost
    }

    /// `conflictsWith`: whether this enchantment conflicts with `other`.
    pub fn conflicts_with(&self, other: EnchantmentKind) -> bool {
        self.conflicts.contains(&other)
    }

    pub fn target(&self) -> EnchantmentTarget {
        self.target
    }
}

/// `EnchantmentTarget`: the deprecated item-category a enchantment can be applied
/// to. Matching is delegated to a host-provided [`ItemCategory`] predicate since
/// the Java implementation consults item tags/`Material`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnchantmentTarget {
    All,
    Armor,
    ArmorFeet,
    ArmorLegs,
    ArmorTorso,
    ArmorHead,
    Weapon,
    Tool,
    Bow,
    FishingRod,
    Breakable,
    Wearable,
    Trident,
    Crossbow,
    Vanishable,
}

impl EnchantmentTarget {
    /// `includes`: whether an item of `category` (an opaque item id string) is
    /// eligible. The host supplies the concrete membership via `membership`, a
    /// map from category to the item ids that belong to it.
    pub fn includes(
        self,
        item: &str,
        membership: &std::collections::HashMap<&str, Vec<String>>,
    ) -> bool {
        let name = match self {
            EnchantmentTarget::All => {
                return membership
                    .values()
                    .any(|items| items.iter().any(|x| x == item));
            }
            EnchantmentTarget::Armor => "armor",
            EnchantmentTarget::ArmorFeet => "armor_feet",
            EnchantmentTarget::ArmorLegs => "armor_legs",
            EnchantmentTarget::ArmorTorso => "armor_torso",
            EnchantmentTarget::ArmorHead => "armor_head",
            EnchantmentTarget::Weapon => "weapon",
            EnchantmentTarget::Tool => "tool",
            EnchantmentTarget::Bow => "bow",
            EnchantmentTarget::FishingRod => "fishing_rod",
            EnchantmentTarget::Breakable => "breakable",
            EnchantmentTarget::Wearable => "wearable",
            EnchantmentTarget::Trident => "trident",
            EnchantmentTarget::Crossbow => "crossbow",
            EnchantmentTarget::Vanishable => "vanishable",
        };
        membership
            .get(name)
            .map(|items| items.iter().any(|x| x == item))
            .unwrap_or(false)
    }
}

/// `EnchantmentOffer`: a villager trade offer of an enchantment at a level/cost.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnchantmentOffer {
    enchantment: EnchantmentKind,
    ench_level: i32,
    cost: i32,
}

impl EnchantmentOffer {
    /// Build an offer.
    pub fn new(enchantment: EnchantmentKind, ench_level: i32, cost: i32) -> Self {
        EnchantmentOffer {
            enchantment,
            ench_level,
            cost,
        }
    }

    pub fn enchantment(&self) -> EnchantmentKind {
        self.enchantment
    }

    pub fn ench_level(&self) -> i32 {
        self.ench_level
    }

    pub fn set_ench_level(&mut self, level: i32) {
        self.ench_level = level;
    }

    pub fn cost(&self) -> i32 {
        self.cost
    }

    pub fn set_cost(&mut self, cost: i32) {
        self.cost = cost;
    }
}

/// `EnchantmentWrapper`: an enchantment that delegates to another kind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnchantmentWrapper {
    kind: EnchantmentKind,
}

impl EnchantmentWrapper {
    /// Wrap the given enchantment kind.
    pub fn new(kind: EnchantmentKind) -> Self {
        EnchantmentWrapper { kind }
    }

    /// The wrapped kind.
    pub fn get_enchantment(&self) -> EnchantmentKind {
        self.kind
    }
}
