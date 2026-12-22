//! Living entity defaults and the transient modifiers of the active mob.
//! Gear bonuses are recorded separately from base attack damage so that
//! setting or resetting the base leaves the currently held weapon intact.
use super::{Kind, Mob};
use crate::attributes::{Attributes, Key, Native};

// Runtime overrides share the live attribute store with commands. Keep
// their keys with the entity so clones and transfers retain their lifetime.
#[derive(Clone, Debug, Default)]
pub(crate) struct TransientModifiers(Vec<(Key, String)>);

impl TransientModifiers {
    pub(crate) fn record(&mut self, key: Key, edit: &str) {
        let mut fields = edit.split(' ');
        let Some(action @ ("transient" | "remove" | "add")) = fields.next() else {
            return;
        };
        let Some(id) = fields.next().and_then(crate::attributes::identifier) else {
            return;
        };
        self.0.retain(|(k, name)| *k != key || *name != id);
        if action == "transient" {
            self.0.push((key, id));
        }
    }

    pub(crate) fn permanent(&self, live: &Attributes) -> Attributes {
        let mut saved = live.clone();
        for (key, name) in &self.0 {
            saved.remove(*key, name);
        }
        saved
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

// Read the native item table once. The IDs and slots are borrowed from
// the bundled vanilla components, just like the other native modifiers.
#[derive(serde::Deserialize)]
struct EquipmentModifier {
    #[serde(borrow)]
    id: &'static str,
    slot: &'static str,
    #[serde(rename = "type")]
    attribute: &'static str,
    amount: f64,
    operation: &'static str,
}

impl Native {
    pub(crate) fn equipped_stack(
        &mut self,
        key: Key,
        slot: &'static str,
        stack: &crate::player_data::Item,
    ) {
        use crate::item_behaviors_inventory::Items;
        static MODIFIERS: std::sync::LazyLock<
            std::collections::HashMap<&str, Vec<EquipmentModifier>>,
        > = std::sync::LazyLock::new(|| {
            Items::all()
                .iter()
                .filter_map(|item| {
                    let raw = item
                        .component("attribute_modifiers")
                        .filter(|s| *s != "[]")?;
                    Some((
                        item.name,
                        serde_json::from_str(raw).expect("vanilla equipment modifiers"),
                    ))
                })
                .collect()
        });
        let Some(item) = Items::by_name(&stack.id) else {
            return;
        };
        if item.max_damage > 0
            && !stack.unbreakable()
            && stack.damage() >= u32::from(item.max_damage)
        {
            return;
        }
        if let Some(modifiers) = MODIFIERS.get(item.name) {
            for modifier in modifiers {
                if modifier.attribute == key.id()
                    && modifier.slot == slot
                    && let Some(op) = crate::attributes::OPERATIONS
                        .iter()
                        .position(|&op| op == modifier.operation)
                {
                    self.add(modifier.id, modifier.amount, op as u8);
                }
            }
        }
    }
}

impl Mob {
    pub(super) fn inherent_armor(&self) -> i32 {
        match self.kind {
            Kind::Zombie
            | Kind::ZombieVillager
            | Kind::Drowned
            | Kind::Husk
            | Kind::ZombifiedPiglin => 2,
            Kind::Wither => 4,
            Kind::MagmaCube(size) => 3 * i32::from(size),
            Kind::Rabbit if self.rabbit.variant == 99 => 8,
            _ => 0,
        }
    }

    pub(crate) fn native_attribute(&self, key: Key) -> Option<Native> {
        let mut native = match key {
            Key::MaxHealth => Native::new(f64::from(self.base_health())),
            Key::Follow if self.kind == Kind::Mannequin => return None,
            Key::Follow => Native::new(self.kind.follow_range()),
            Key::Reinforcement if self.kind.zombie() => Native::new(0.),
            Key::Tempt if self.kind == Kind::HappyGhast => Native::new(16.),
            Key::Camera if self.kind == Kind::Giant => {
                Native::new(crate::entity_combat_vehicles::monster::Giant::CAMERA_DISTANCE)
            }
            Key::Camera if self.kind == Kind::HappyGhast => Native::new(8.),
            Key::FlyingSpeed if self.kind == Kind::HappyGhast => Native::new(0.05),
            Key::Tempt
                if self.kind.farm_animal() || matches!(self.kind, Kind::Tadpole | Kind::Parrot) =>
            {
                Native::new(10.)
            }
            Key::FlyingSpeed if self.kind == Kind::Ghast => Native::new(0.06),
            Key::FlyingSpeed => Native::new(f64::from(match self.kind {
                Kind::Allay => 0.1f32,
                Kind::Parrot => 0.4f32,
                Kind::Bee | Kind::Wither => 0.6f32,
                _ => return None,
            })),
            Key::SafeFall => Native::new(if self.kind.horse_family() {
                6.
            } else if self.kind == Kind::Fox {
                5.
            } else {
                3.
            }),
            Key::FallDamage => Native::new(if self.kind.horse_family() { 0.5 } else { 1. }),
            Key::Step => Native::new(f64::from(self.default_step())),
            Key::Knockback => Native::new(match self.kind {
                Kind::Ravager | Kind::Warden => 1.5,
                Kind::Hoglin | Kind::Zoglin => 1.,
                _ => 0.,
            }),
            Key::Jump => Native::new(if self.kind.horse_family() {
                self.horse.jump
            } else {
                f64::from(0.42f32)
            }),
            Key::Armor | Key::Toughness | Key::Resistance => {
                let (defense, toughness, resistance) = self.horse.defense();
                let defense = if self.wolf.armor.is_some() {
                    11
                } else {
                    defense
                };
                let (base, body) = match key {
                    Key::Armor => (f64::from(self.inherent_armor()), f64::from(defense)),
                    Key::Toughness => (0., f64::from(toughness)),
                    _ => (self.inherent_resistance(), f64::from(resistance)),
                };
                let mut n = Native::new(base);
                if key == Key::Armor && self.brain.covered {
                    n.add("minecraft:covered", 20., 0)
                }
                if defense > 0 && (key != Key::Resistance || resistance != 0.) {
                    n.add("minecraft:armor.body", body, 0)
                }
                n.equipment(key, self.armor_stats());
                n
            }
            Key::MovementSpeed => {
                let base = if let Some(ravager) = &self.ravager {
                    ravager.speed
                } else if self.panda.as_ref().is_some_and(|p| p.variant() == 1) {
                    f64::from(0.07f32)
                } else if self.kind.horse_family() {
                    self.horse.speed
                } else {
                    self.kind.speed()
                };
                let mut n = Native::new(base);
                if self.kind == Kind::Enderman && self.brain.prey.is_some() {
                    n.add("minecraft:attacking", f64::from(0.15f32), 0);
                }
                if self.witch_drinking() {
                    n.add("minecraft:drinking", -0.25, 0)
                }
                if self.baby_zombie {
                    n.add("minecraft:baby", self.baby_speed, 1)
                } else if self.kind == Kind::Piglin && self.baby() {
                    n.add("minecraft:baby", f64::from(0.2f32), 1)
                } else if self.kind == Kind::ZombifiedPiglin && self.brain.piglin.anger_end > 0 {
                    n.add("minecraft:attacking", 0.05, 0)
                }
                if self.brain.frost_speed != 0. {
                    n.add(
                        "minecraft:powder_snow",
                        f64::from(self.brain.frost_speed),
                        0,
                    )
                }
                if self.kind == Kind::Strider && self.brain.cold {
                    n.add("minecraft:suffocating", f64::from(-0.34f32), 1)
                }
                n
            }
            Key::AttackDamage => {
                if !self.kind.hostile()
                    && !matches!(
                        self.kind,
                        Kind::Ocelot
                            | Kind::PolarBear
                            | Kind::Goat
                            | Kind::Rabbit
                            | Kind::Fox
                            | Kind::Panda
                            | Kind::Wolf
                            | Kind::Dolphin
                            | Kind::Nautilus
                            | Kind::ZombieNautilus
                            | Kind::Frog
                            | Kind::IronGolem
                            | Kind::Axolotl
                            | Kind::Bee
                    )
                {
                    return None;
                }
                let (base, bonus) = match self.kind {
                    Kind::Goat => (if self.baby() { 1. } else { 2. }, 0.),
                    Kind::WitherSkeleton => (4., 4.),
                    Kind::Vex => (4., 5.),
                    Kind::Vindicator => (5., 8.),
                    Kind::ZombifiedPiglin => (5., if self.brain.piglin.spear { 0. } else { 3. }),
                    Kind::PiglinBrute => (7., 6.),
                    _ => (
                        self.kind.melee_default(),
                        self.gear.damage_bonus().unwrap_or(0.),
                    ),
                };
                let mut n = Native::new(base);
                if self.kind == Kind::Rabbit && self.rabbit.variant == 99 {
                    n.add("minecraft:evil", 5., 0);
                }
                if let Some(override_item) = self.plugin_equipment_slot(0) {
                    if let Some(item) = override_item {
                        n.equipped_stack(key, "mainhand", item);
                    }
                } else if bonus != 0. {
                    n.add("minecraft:base_attack_damage", bonus, 0)
                }
                n
            }
            _ => Native::new(key.common_base()?),
        };
        for data in self.sulfur_archetypes() {
            for modifier in &data.attribute_modifiers {
                if modifier.attribute == key.id() {
                    let operation = match modifier.operation {
                        crate::entity_core::sulfur_cube::AttributeOperation::AddValue => 0,
                        crate::entity_core::sulfur_cube::AttributeOperation::AddMultipliedTotal => {
                            2
                        }
                    };
                    native.add(&modifier.modifier_id, modifier.amount, operation);
                }
            }
        }
        native.effect(key, &self.effects);
        Some(native)
    }

    pub(super) fn custom_value(&self, key: Key) -> Option<f64> {
        if !self.attributes.has(key)
            && !(self.filled_sulfur_cube()
                && matches!(
                    key,
                    Key::Resistance | Key::Explosion | Key::Bounce | Key::Friction | Key::Drag
                ))
        {
            return None;
        }
        Some(self.attributes.value(key, &self.native_attribute(key)?))
    }

    pub(super) fn default_step(&self) -> f32 {
        if self.filled_sulfur_cube() {
            return 0.;
        }
        if self.kind == Kind::Creaking {
            return 1.0625;
        }
        if self.kind.camel() {
            1.5
        } else if matches!(
            self.kind,
            Kind::Enderman
                | Kind::IronGolem
                | Kind::CopperGolem
                | Kind::Ravager
                | Kind::Drowned
                | Kind::Warden
                | Kind::Axolotl
                | Kind::Frog
                | Kind::Turtle
        ) || self.kind.horse_family()
        {
            1.
        } else {
            0.6
        }
    }

    pub(super) fn inherent_resistance(&self) -> f64 {
        match self.kind {
            Kind::IronGolem | Kind::Warden | Kind::Shulker => 1.,
            Kind::Ravager => 0.75,
            Kind::Nautilus | Kind::ZombieNautilus => f64::from(0.3f32),
            Kind::Hoglin | Kind::Zoglin => f64::from(0.6f32),
            _ => 0.,
        }
    }

    pub(crate) fn explosion_multiplier(&self) -> f64 {
        1. - self.custom_value(Key::Explosion).unwrap_or(0.)
    }

    pub(crate) fn follow_range(&self) -> f64 {
        self.custom_value(Key::Follow)
            .unwrap_or_else(|| self.kind.follow_range())
    }

    pub(crate) fn tempt_range(&self) -> f64 {
        self.custom_value(Key::Tempt)
            .unwrap_or(if self.kind == Kind::HappyGhast {
                16.
            } else {
                10.
            })
    }

    pub(crate) fn ignite(&mut self, ticks: i32) {
        let multiplier = self.custom_value(Key::Burning).unwrap_or(1.);
        self.fire_ticks = self
            .fire_ticks
            .max(crate::attributes::Attributes::ignite_ticks(multiplier, ticks) as i16);
        if !self.freeze_locked {
            self.frozen = 0;
        }
    }

    pub(super) fn custom_melee(&self) -> Option<f32> {
        let base = match self.custom_value(Key::AttackDamage) {
            Some(damage) => damage as f32,
            None if self.kind == Kind::Goat && self.baby() => {
                (1. + self.effects.attack_damage_modifier()).max(0.) as f32
            }
            None => return None,
        };
        Some(if matches!(self.kind, Kind::MagmaCube(_)) {
            base + 2.
        } else {
            base
        })
    }

    pub(crate) fn melee_damage(&self) -> f32 {
        self.custom_melee()
            .unwrap_or_else(|| self.kind.melee_damage(&self.effects))
    }

    pub(crate) fn attack_knockback(&self) -> Option<f64> {
        self.custom_value(Key::Knockback)
    }

    pub(crate) fn attribute_packet(
        &self,
        registry: &crate::registry::RegistrySnapshot,
    ) -> std::io::Result<Option<Vec<u8>>> {
        self.attributes.packet(self.id, registry, |key| {
            self.native_attribute(key)
                .unwrap_or_else(|| Native::new(0.))
        })
    }
}

// Bukkit and the native attribute command share the same base and modifier
// store. Validate the whole edit before changing the resident instance.
impl crate::attributes::Attributes {
    pub(crate) fn plugin_edit(&mut self, key: Key, native: &Native, edit: &str) -> bool {
        let number = |value: &str| value.parse::<f64>().ok().filter(|n| n.is_finite());
        match edit.split(' ').collect::<Vec<_>>().as_slice() {
            ["base", value] => {
                let Some(value) = number(value) else {
                    return false;
                };
                self.set(key, value);
                true
            }
            ["remove", id] => {
                let Some(id) = crate::attributes::identifier(id) else {
                    return false;
                };
                self.remove(key, &id);
                true
            }
            ["add" | "transient", id, amount, op] => {
                let Some(id) = crate::attributes::identifier(id) else {
                    return false;
                };
                let Some(amount) = number(amount) else {
                    return false;
                };
                let Ok(op @ 0..=2) = op.parse::<u8>() else {
                    return false;
                };
                self.amount(key, native, &id).is_none()
                    && self.add(
                        key,
                        native.base,
                        crate::attributes::Modifier { id, amount, op },
                    )
            }
            _ => false,
        }
    }

    pub(crate) fn plugin_view(
        &self,
        key: Key,
        native: &Native,
    ) -> (f64, f64, Vec<(String, f64, u8)>) {
        use crate::nbt::{Compound, Tag};
        let mut modifiers = Vec::new();
        if self.has(key) {
            // Read the operation from the packed entry as well as its amount.
            let mut data = Compound::new();
            self.save(&mut data);
            if let Some(Tag::List(entries)) = data.get("attributes") {
                for entry in entries {
                    let Tag::Compound(entry) = entry else {
                        continue;
                    };
                    if !matches!(entry.get("id"), Some(Tag::String(id)) if id.to_string_lossy() == key.id())
                    {
                        continue;
                    }
                    let Some(Tag::List(list)) = entry.get("modifiers") else {
                        break;
                    };
                    for item in list {
                        let Tag::Compound(item) = item else { continue };
                        if let (
                            Some(Tag::String(id)),
                            Some(Tag::Double(bits)),
                            Some(Tag::String(op)),
                        ) = (item.get("id"), item.get("amount"), item.get("operation"))
                            && let Some(index) = crate::attributes::OPERATIONS
                                .iter()
                                .position(|&s| s == op.to_string_lossy())
                        {
                            modifiers.push((
                                id.to_string_lossy(),
                                f64::from_bits(*bits),
                                index as u8,
                            ));
                        }
                    }
                }
            }
        }
        // Vanilla equipment modifiers are additive. Permanent modifiers
        // with the same identifier already shadow the native entry.
        for id in self.names(key, native) {
            if modifiers.iter().any(|(name, _, _)| *name == id) {
                continue;
            }
            let op = match id.as_str() {
                "minecraft:baby" | "minecraft:suffocating" => 1,
                "minecraft:sprinting"
                | "minecraft:effect.speed"
                | "minecraft:effect.slowness"
                | "minecraft:effect.haste"
                | "minecraft:effect.mining_fatigue"
                | "minecraft:effect.waypoint_transmit_range_hide"
                | "minecraft:waypoint_transmit_range_crouch"
                | "minecraft:enchantment.aqua_affinity/head" => 2,
                name if name.starts_with("minecraft:enchantment.fire_protection/") => 1,
                _ => 0,
            };
            if let Some(amount) = self.amount(key, native, &id) {
                modifiers.push((id, amount, op));
            }
        }
        (
            self.base(key, native.base),
            self.value(key, native),
            modifiers,
        )
    }
}

#[test]
fn plugin_base_and_modifiers_change_real_mob_attributes() -> std::io::Result<()> {
    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    let key = Key::MaxHealth;
    let native = mob.native_attribute(key).unwrap();
    assert!(mob.attributes.plugin_edit(key, &native, "base 22"));
    assert!(
        mob.attributes
            .plugin_edit(key, &native, "add probe:bonus 0.5 1")
    );
    assert!(
        !mob.attributes
            .plugin_edit(key, &native, "add probe:bonus 1 0")
    );
    assert_eq!(mob.max_health(), 33.);
    assert_eq!(
        mob.attributes.plugin_view(key, &native),
        (22., 33., vec![("probe:bonus".into(), 0.5, 1)])
    );
    assert!(
        mob.attributes
            .plugin_edit(key, &native, "remove probe:bonus")
    );
    assert_eq!(mob.max_health(), 22.);
    assert!(!mob.attributes.plugin_edit(key, &native, "base NaN"));
    Ok(())
}

#[test]
fn transient_mob_modifiers_survive_reads_but_not_checkpoint() -> std::io::Result<()> {
    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    let key = Key::MaxHealth;
    let native = mob.native_attribute(key).unwrap();
    for edit in ["add probe:fixed 2 0", "transient probe:temporary 5 0"] {
        assert!(mob.attributes.plugin_edit(key, &native, edit));
        mob.transient_modifiers.record(key, edit);
    }
    mob.health = mob.max_health();
    assert_eq!(mob.health, 17.);
    let loaded = Mob::load(2, &mob.save())?;
    assert_eq!(loaded.health, 12.);
    assert_eq!(
        loaded.attributes.plugin_view(key, &native).2,
        vec![("probe:fixed".into(), 2., 0)]
    );
    assert_eq!(mob.attributes.plugin_view(key, &native).2.len(), 2);
    assert_eq!(mob.health, 17.);
    for edit in ["remove probe:temporary", "add probe:temporary 1 0"] {
        assert!(mob.attributes.plugin_edit(key, &native, edit));
        mob.transient_modifiers.record(key, edit);
    }
    mob.health = mob.max_health();
    assert_eq!(Mob::load(3, &mob.save())?.max_health(), 13.);
    Ok(())
}

#[test]
fn native_equipment_is_enumerated_once_and_removed_with_the_slot() -> std::io::Result<()> {
    let mut mob = Mob::new(1, Kind::Zombie, Default::default(), false)?;
    let slots = mob.plugin_equipment.get_or_insert_with(Default::default);
    slots[0] = Some(Some(crate::player_data::Item::new("diamond_sword", 1)?));
    slots[4] = Some(Some(crate::player_data::Item::new(
        "diamond_chestplate",
        1,
    )?));
    let view = |mob: &Mob, key| {
        mob.attributes
            .plugin_view(key, &mob.native_attribute(key).unwrap())
    };
    assert_eq!(
        view(&mob, Key::AttackDamage).2,
        vec![("minecraft:base_attack_damage".into(), 6., 0)]
    );
    assert_eq!(
        view(&mob, Key::Armor),
        (2., 10., vec![("minecraft:armor.chestplate".into(), 8., 0)])
    );
    let mut player = Native::new(0.);
    player.equipped_stack(Key::Toughness, "chest", &mob.equipped_item(4).unwrap());
    assert_eq!(
        mob.attributes.plugin_view(Key::Toughness, &player).2,
        vec![("minecraft:armor.chestplate".into(), 2., 0)]
    );
    mob.plugin_equipment.as_mut().unwrap()[4] = Some(None);
    assert!(view(&mob, Key::Armor).2.is_empty());
    Ok(())
}
