//! ExperienceOrb.fireImmune and the fire-related Entity inside-block effects.
use super::{Orb, OrbSettings};
use crate::drops::contact::{self, Effect};
use crate::drops::motion::Blocks;
use std::io;

impl Orb {
    pub(crate) fn burning(&self) -> bool {
        self.fire_ticks > 0
    }

    pub(crate) fn extinguish(&mut self) {
        self.fire_ticks = 0;
    }

    pub(super) fn fire_contact(
        &mut self,
        settings: &OrbSettings,
        blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
        next: &mut crate::auxiliary::EntityPose,
        z_first: bool,
        immersed: Option<bool>,
        mut inside: impl FnMut(&Orb, contact::Column) -> io::Result<bool>,
    ) -> io::Result<()> {
        let start = self.bounds();
        let delta = std::array::from_fn(|i| next.pos[i] - self.pos()[i]);
        let exposure = contact::scan(blocks, start, delta, z_first, immersed)?;
        for column in exposure.columns {
            self.pose = *next;
            if inside(self, column)? {
                column.apply(&mut next.motion);
            }
        }
        if settings.fire_resistant {
            self.extinguish();
            self.on_fire = self.fire_override.unwrap_or(false);
            return Ok(());
        }
        let mut ticks = self.fire_ticks;
        let periodic = ticks > 0 && ticks % 20 == 0;
        if ticks > 0 {
            ticks -= 1;
        }
        let previous = ticks;
        let mut damage = 0;
        for step in exposure.cells.chunk_by(|a, b| a.step == b.step) {
            let mut fire = 0;
            let mut lava = 0;
            let mut wet = false;
            for cell in step {
                match cell.effect {
                    Effect::Cactus | Effect::LayeredCauldron { .. } => {}
                    Effect::Fire(amount) => fire += i16::from(amount),
                    Effect::Lava | Effect::LavaCauldron => lava += 1,
                    Effect::Wet => wet = true,
                }
            }
            // One ignition per step, but a damage callback for each cell.
            if fire > 0 {
                if ticks < 0 {
                    ticks += 1;
                }
                if ticks >= 0 {
                    ticks = ticks.max(160);
                }
            }
            if lava > 0 {
                ticks = ticks.max(300);
            }
            if wet {
                ticks = ticks.min(0);
            }
            damage += fire + 4 * lava;
        }
        // Entity.baseTick precedes movement. Its lava check excludes firstTick.
        if periodic && (self.ticks == 0 || !exposure.in_lava) {
            damage += 1;
        }
        // Entity.baseTick publishes the flame flag after decrement, before
        // this tick's movement, inside-block effects and rain extinguishing.
        self.on_fire = self.fire_override.unwrap_or(previous > 0);
        self.fire_ticks = if ticks <= 0 && ticks <= previous {
            0
        } else {
            ticks
        };
        if damage > 0 && !self.invulnerable {
            self.hits = self.hits.wrapping_add(1);
            self.health = self.health.saturating_sub(damage);
            if self.health <= 0 {
                self.count = 0;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn orb_fire_contact_damage_resistance_and_reload() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let normal = OrbSettings::default();
    let immune = OrbSettings {
        fire_resistant: true,
        ..normal
    };
    let mut fresh = Orb::new(1, [1; 16], 7, [0.5, 64.1, 0.5], [0.; 3])?;
    fresh.no_gravity = true;
    let tick = |orb: &mut Orb, settings: &OrbSettings, name: &str| {
        let id = registry.default_block_state(name).unwrap();
        orb.tick(settings, &registry, &[], |x, y, z| {
            ([x, y, z] == [0, 64, 0]).then_some(id)
        })
    };
    for (name, health, fire) in [
        ("minecraft:fire", 4, 160),
        ("minecraft:soul_fire", 3, 160),
        ("minecraft:lava", 1, 300),
    ] {
        let mut orb = fresh.clone();
        let mut protected = fresh.clone();
        tick(&mut orb, &normal, name)?;
        tick(&mut protected, &immune, name)?;
        assert_eq!((orb.health, orb.fire_ticks), (health, fire));
        assert_eq!((protected.health, protected.fire_ticks), (5, 0));
        assert_eq!(orb.pos(), protected.pos());
        assert_eq!(orb.motion(), protected.motion());
        let saved = orb.to_nbt()?;
        assert_eq!(saved.get("Fire"), Some(&Tag::Short(fire)));
        let mut restored = Orb::from_nbt(1, &saved)?;
        tick(&mut restored, &immune, name)?;
        assert_eq!((restored.health, restored.fire_ticks), (health, 0));
        assert_eq!(restored.to_nbt()?.get("Fire"), Some(&Tag::Short(0)));
        let removed = tick(&mut orb, &normal, name)?.removed;
        assert_eq!(removed, name != "minecraft:fire");
    }
    tick(&mut fresh, &normal, "minecraft:fire")?;
    let mut orb = Orb::from_nbt(1, &fresh.to_nbt()?)?;
    tick(&mut orb, &normal, "minecraft:air")?;
    assert_eq!((orb.health, orb.fire_ticks), (3, 159));
    tick(&mut orb, &normal, "minecraft:water")?;
    assert_eq!((orb.health, orb.fire_ticks), (3, 0));
    let mut crossing = Orb::new(2, [2; 16], 7, [-1.5, 64.2, 0.5], [3., 0., 0.])?;
    tick(&mut crossing, &normal, "minecraft:soul_fire")?;
    assert_eq!((crossing.health, crossing.fire_ticks), (3, 160));
    Ok(())
}
