use crate::random::RandomSource;

#[derive(Clone, Debug)]
pub(crate) struct Cat {
    pub variant: &'static str,
    pub sound: &'static str,
    pub observed: Option<([f64; 3], [f32; 2])>,
    pub trusted: Option<i32>,
    /// An ocelot's permanent trust is independent of the cat's
    /// temporary confidence in one particular approaching player.
    pub trusting: bool,
    pub stalking: bool,
    pub threat: Option<[f64; 3]>,
    pub fleeing: bool,
    pub running: bool,
    /// Only tamed cats run MoveToBlockGoal and CatRelaxOnOwnerGoal.
    pub rest: Option<Box<Rest>>,
}

impl Default for Cat {
    fn default() -> Self {
        Self {
            variant: "minecraft:black",
            sound: "minecraft:classic",
            observed: None,
            trusted: None,
            trusting: false,
            stalking: false,
            threat: None,
            fleeing: false,
            running: false,
            rest: None,
        }
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Rest {
    pub target: Option<[i32; 3]>,
    pub near_owner: bool,
    pub bed: bool,
    pub lying: bool,
    pub relaxing: bool,
    pub seated: bool,
    pub delay: [i32; 2],
    pub elapsed: i32,
    pub stay: i32,
    pub on_bed: u8,
}

impl Cat {
    pub fn still(&self) -> bool {
        self.rest
            .as_ref()
            .is_some_and(|r| r.lying || r.relaxing || r.seated)
    }

    // Data pack registry order. All black is selectable at normal priority
    // only at moon brightness >= 0.9; hut spawns set it unconditionally.
    pub const COATS: [&'static str; 11] = [
        "minecraft:all_black",
        "minecraft:black",
        "minecraft:british_shorthair",
        "minecraft:calico",
        "minecraft:jellie",
        "minecraft:persian",
        "minecraft:ragdoll",
        "minecraft:red",
        "minecraft:siamese",
        "minecraft:tabby",
        "minecraft:white",
    ];
    pub const SOUNDS: [&'static str; 2] = ["minecraft:classic", "minecraft:royal"];

    pub(crate) fn initialize_in_hut(&mut self, random: &mut impl RandomSource) {
        // A structure selector at priority 1 wins even under a full moon.
        random.next_bounded(1);
        self.variant = "minecraft:all_black";
        self.sound = Self::SOUNDS[random.next_bounded(Self::SOUNDS.len() as i32) as usize];
    }

    pub(crate) fn initialize(&mut self, random: &mut impl RandomSource, full_moon: bool) {
        let choices = &Self::COATS[usize::from(!full_moon)..];
        self.variant = choices[random.next_bounded(choices.len() as i32) as usize];
        self.sound = Self::SOUNDS[random.next_bounded(Self::SOUNDS.len() as i32) as usize];
    }
}
