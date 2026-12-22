//! Piglin, PiglinBrute, Hoglin and Zoglin spawn state.
use super::{Kind, Mob};
use crate::player_data::Item;
use crate::random::RandomSource;
use std::io;

#[derive(Clone, Debug, Default)]
pub(crate) struct Nether {
    pub baby: bool,
    pub ride_delay: u16,
    pub ride: Option<(i32, u16)>,
    pub immune: bool,
    pub time: i32,
    pub cannot_hunt: bool,
    pub home: Option<[i32; 3]>,
    pub weapon: Option<Item>,
    pub offhand: Option<Item>,
    pub inventory: Vec<Item>,
    pub hunted: i32,
    pub admiring: i32,
    pub disabled: i32,
    pub pacified: i32,
    pub angry_at: Option<[u8; 16]>,
    pub anger: i32,
    pub charging: bool,
    pub charge: i32,
    pub dancing: i32,
    pub attacks: u32,
    pub flee: Option<([f64; 3], i32)>,
    pub repellent: Option<[f64; 3]>,
    pub nearest_adult_piglin: Option<[f64; 3]>,
    pub piglins_outnumber_hoglins: bool,
    pub hoglin_returning_home: bool,
}

impl Nether {
    pub(crate) fn hoglin_repellent(block: &str) -> bool {
        matches!(
            block,
            "minecraft:warped_fungus"
                | "minecraft:potted_warped_fungus"
                | "minecraft:nether_portal"
                | "minecraft:respawn_anchor"
        )
    }

    pub(crate) fn nearby_repellent(&self, pos: [f64; 3]) -> Option<[f64; 3]> {
        self.repellent
            .filter(|point| (0..3).map(|i| (pos[i] - point[i]).powi(2)).sum::<f64>() < 64.)
    }
}

impl Kind {
    pub(crate) fn nether(self) -> bool {
        matches!(
            self,
            Self::Piglin | Self::PiglinBrute | Self::Hoglin | Self::Zoglin
        )
    }
}

impl Mob {
    pub(crate) fn start_hoglin_retreat(&mut self, threat: [f64; 3]) {
        let Some(nether) = &mut self.nether else {
            return;
        };
        let pos = self.pose.pos;
        let distance = |point: [f64; 3]| (0..3).map(|i| (pos[i] - point[i]).powi(2)).sum::<f64>();
        let nearest = nether
            .flee
            .map(|(point, _)| point)
            .filter(|point| distance(*point) < distance(threat))
            .unwrap_or(threat);
        let mut random = self.brain.rng();
        nether.flee = Some((nearest, random.next_int_inclusive(100, 400)));
        nether.angry_at = None;
        nether.anger = 0;
        self.brain.random = random.state().seed;
        self.brain.prey = None;
        self.brain.pursuing = false;
        self.brain.target = None;
        self.brain.path.clear();
    }

    pub(crate) fn offhand(&self) -> Option<Item> {
        self.nether
            .as_ref()
            .and_then(|n| n.offhand.clone())
            .or_else(|| self.gear.shell_item())
    }

    pub(crate) fn finalize_nether(
        &mut self,
        structure: bool,
        random: &mut impl RandomSource,
    ) -> io::Result<()> {
        let Some(n) = &mut self.nether else {
            return Ok(());
        };
        match self.kind {
            Kind::Piglin => {
                // A template already supplies the age and held weapon. The weapon
                // roll on ordinary spawns uses the entity's own random stream.
                if !structure {
                    if random.next_float() < 0.2 {
                        n.baby = true;
                    } else if !n.baby {
                        let mut own = self.brain.rng();
                        let id = if own.next_float() < 0.5 {
                            "minecraft:crossbow"
                        } else if own.next_bounded(10) == 0 {
                            "minecraft:golden_spear"
                        } else {
                            "minecraft:golden_sword"
                        };
                        self.brain.random = own.state().seed;
                        n.weapon = Some(Item::new(id, 1)?);
                    }
                }
                n.hunted = random.next_int_inclusive(600, 2400);
                if !n.baby {
                    for slot in (0..4).rev() {
                        if random.next_float() < 0.1 {
                            self.gear.wear_gold(slot);
                        }
                    }
                }
            }
            Kind::PiglinBrute => {
                n.home = Some(self.pose.pos.map(|v| v.floor() as i32));
                n.weapon = Some(Item::new("minecraft:golden_axe", 1)?);
            }
            Kind::Hoglin => {
                if random.next_float() < 0.2 {
                    self.age = -24000;
                }
            }
            Kind::Zoglin => n.baby = random.next_float() < 0.2,
            _ => return Ok(()),
        }
        let _ = random.triangle(0., 0.11485000000000001);
        self.gear.left = random.next_float() < 0.05;
        Ok(())
    }
}

impl Mob {
    /// PiglinAi.canAdmire excludes young piglins and admiring-disabled adults.
    pub(crate) fn accepts_ingot(&self) -> bool {
        self.kind == Kind::Piglin
            && self.health > 0.
            && self.nether.as_ref().is_some_and(|n| {
                !n.baby && n.admiring == 0 && n.disabled == 0 && n.offhand.is_none()
            })
    }

    pub(crate) fn admire_ingot(&mut self, mut stack: Item) -> bool {
        if !self.accepts_ingot() || stack.id != "minecraft:gold_ingot" || stack.count == 0 {
            return false;
        }
        stack.count = 1;
        let state = self.nether.as_mut().unwrap();
        state.offhand = Some(stack);
        state.admiring = 119;
        state.charging = false;
        state.charge = 0;
        self.brain.path.clear();
        self.brain.target = None;
        self.brain.pursuing = false;
        true
    }

    pub(crate) fn zombifies(&mut self, unsafe_dimension: bool) -> bool {
        let Some(n) = &mut self.nether else {
            return false;
        };
        if !matches!(self.kind, Kind::Piglin | Kind::PiglinBrute | Kind::Hoglin) {
            return false;
        }
        if !unsafe_dimension || n.immune || self.no_ai {
            n.time = 0;
        } else {
            n.time += 1;
            if n.time > 300 {
                n.time = 0;
                return true;
            }
        }
        false
    }
}

#[test]
fn hoglin_retreat_replaces_combat_and_tracks_the_closest_threat() -> io::Result<()> {
    let mut hoglin = Mob::new(
        1,
        Kind::Hoglin,
        crate::auxiliary::EntityPose::default(),
        false,
    )?;
    hoglin.brain.prey = Some(2);
    hoglin.brain.pursuing = true;
    hoglin.brain.target = Some([2., 0., 0.]);
    hoglin.brain.path.push([2, 0, 0]);
    hoglin.start_hoglin_retreat([4., 0., 0.]);
    hoglin.start_hoglin_retreat([1., 0., 0.]);
    hoglin.start_hoglin_retreat([8., 0., 0.]);
    let (threat, duration) = hoglin.nether.as_ref().unwrap().flee.unwrap();
    assert_eq!(threat, [1., 0., 0.]);
    assert!((100..=400).contains(&duration));
    assert_eq!(hoglin.brain.prey, None);
    assert!(!hoglin.brain.pursuing);
    assert_eq!(hoglin.brain.target, None);
    assert!(hoglin.brain.path.is_empty());
    Ok(())
}
