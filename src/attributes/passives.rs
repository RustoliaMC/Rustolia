//! LivingEntity.createLivingAttributes defaults, plus the passives that can
//! be derived from the selected item and equipped stacks.
use super::{Attributes, Key, Modifier, Native};
use crate::enchantments::Passives;

impl Key {
    pub(crate) fn common_base(self) -> Option<f64> {
        Some(match self {
            Key::Gravity => 0.08,
            Key::Step => 0.6,
            Key::MaxAbsorption
            | Key::Knockback
            | Key::Resistance
            | Key::Explosion
            | Key::Oxygen
            | Key::Water
            | Key::Movement
            | Key::Bounce
            | Key::Transmit => 0.,
            Key::Burning | Key::Drag | Key::Friction | Key::Scale => 1.,
            Key::Camera => 4.,
            Key::NameDistance => 64.,
            Key::ScoreDistance => 10.,
            Key::EntityRange => 3.,
            _ => return None,
        })
    }
}

macro_rules! piece_ids {
    ($name:literal) => {
        [
            concat!("minecraft:enchantment.", $name, "/feet"),
            concat!("minecraft:enchantment.", $name, "/legs"),
            concat!("minecraft:enchantment.", $name, "/chest"),
            concat!("minecraft:enchantment.", $name, "/head"),
        ]
    };
}
impl Native {
    pub(crate) fn passives(&mut self, key: Key, p: Passives) {
        let linear = |step: f32, level: u8| f64::from(step + step * (f32::from(level) - 1.));
        match key {
            Key::Burning | Key::Explosion => {
                let (ids, values, step, op) = if key == Key::Burning {
                    (piece_ids!("fire_protection"), p.fire_protection, -0.15, 1)
                } else {
                    (piece_ids!("blast_protection"), p.blast_protection, 0.15, 0)
                };
                for (slot, level) in ids.into_iter().zip(values) {
                    if level > 0 {
                        self.add(slot, linear(step, level), op)
                    }
                }
            }
            Key::Oxygen if p.respiration > 0 => self.add(
                "minecraft:enchantment.respiration/head",
                f64::from(p.respiration),
                0,
            ),
            Key::Sneaking if p.swift_sneak > 0 => self.add(
                "minecraft:enchantment.swift_sneak/legs",
                linear(0.15, p.swift_sneak),
                0,
            ),
            Key::Water if p.depth_strider > 0 => self.add(
                "minecraft:enchantment.depth_strider/feet",
                linear(0.33333334, p.depth_strider),
                0,
            ),
            Key::Submerged if p.aqua_affinity > 0 => self.add(
                "minecraft:enchantment.aqua_affinity/head",
                linear(4., p.aqua_affinity),
                2,
            ),
            Key::Efficiency if p.efficiency > 0 => self.add(
                "minecraft:enchantment.efficiency/mainhand",
                f64::from(p.efficiency).powi(2) + 1.,
                0,
            ),
            _ => {}
        }
    }
}

impl Attributes {
    pub(super) fn enchanted(&self, key: Key) -> Option<&[Modifier]> {
        self.1
            .as_ref()?
            .iter()
            .find(|e| e.0 == key)
            .map(|e| e.1.as_slice())
    }

    pub(crate) fn equip_enchantments(
        &mut self,
        inventory: &crate::menu::Inventory,
        selected: usize,
        definitions: &crate::enchantment_system::EnchantmentRegistry,
    ) -> std::io::Result<()> {
        use crate::enchantment_system::effects::AttributeOperation;
        // Retain previously sent keys so unequipping also sends a reset.
        let mut entries: Vec<(Key, Vec<Modifier>)> = self
            .1
            .iter()
            .flat_map(|old| old.iter().map(|e| (e.0, Vec::new())))
            .collect();
        let mut insert = |key: Key, modifier: Option<Modifier>| {
            let index = entries.iter().position(|e| e.0 == key).unwrap_or_else(|| {
                entries.push((key, Vec::new()));
                entries.len() - 1
            });
            if let Some(modifier) = modifier {
                let mods = &mut entries[index].1;
                mods.retain(|m| m.id != modifier.id);
                mods.push(modifier);
            }
        };
        Passives::for_each_modifier(inventory, selected, definitions, |effect| {
            if let Some(key) = Key::parse(effect.attribute).filter(|key| key.player()) {
                insert(
                    key,
                    Some(Modifier {
                        id: effect.id,
                        amount: effect.amount,
                        op: match effect.operation {
                            AttributeOperation::AddValue => 0,
                            AttributeOperation::AddMultipliedBase => 1,
                            AttributeOperation::AddMultipliedTotal => 2,
                        },
                    }),
                );
            }
        })?;
        // A pack can remove or relocate a vanilla effect. Override the
        // corresponding legacy equipment snapshot even when no effect remains.
        let old = Passives::from_inventory(inventory, selected);
        for (key, present) in [
            (Key::Burning, old.fire_protection != [0; 4]),
            (Key::Explosion, old.blast_protection != [0; 4]),
            (Key::Oxygen, old.respiration != 0),
            (Key::Submerged, old.aqua_affinity != 0),
            (Key::Water, old.depth_strider != 0),
            (Key::Sneaking, old.swift_sneak != 0),
            (Key::Efficiency, old.efficiency != 0),
            (
                Key::Sweep,
                selected < 9
                    && inventory[selected]
                        .as_ref()
                        .is_some_and(|i| i.enchantment("sweeping_edge") != 0),
            ),
        ] {
            if present {
                insert(key, None);
            }
        }
        self.1 = (!entries.is_empty()).then(|| std::sync::Arc::new(entries));
        Ok(())
    }

    pub(crate) fn decrease_air(
        bonus: f64,
        current: i32,
        random: &mut impl crate::random::RandomSource,
    ) -> i32 {
        if bonus > 0. && random.next_double() >= 1. / (bonus + 1.) {
            current
        } else {
            current.wrapping_sub(1)
        }
    }
    pub(crate) fn ignite_ticks(multiplier: f64, ticks: i32) -> i32 {
        ((f64::from(ticks) * multiplier).ceil() as i32).min(i32::from(i16::MAX))
    }
    pub(crate) fn apply_resistance(&self, stats: &mut crate::armor::ArmorStats) {
        if self.has(Key::Resistance) {
            let mut native = Native::new(0.);
            native.equipment(Key::Resistance, *stats);
            stats.knockback_resistance = self.value(Key::Resistance, &native) as f32;
        }
    }
    pub(crate) fn explosion_multiplier(&self, levels: [u8; 4]) -> f64 {
        let mut native = Native::new(0.);
        native.passives(
            Key::Explosion,
            Passives {
                blast_protection: levels,
                ..Default::default()
            },
        );
        1. - self.value(Key::Explosion, &native)
    }
    pub(crate) fn friction(&self, key: Key, original: f32) -> f32 {
        if !self.has(key) {
            return original;
        }
        let modifier = self.value(key, &Native::new(1.)) as f32;
        (1. - (1. - original) * modifier).clamp(0., 1.)
    }

    pub(crate) fn transmit_range(&self) -> f64 {
        self.value(Key::Transmit, &Native::new(6.0e7))
    }
}
