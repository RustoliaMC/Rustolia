//! Built-in brain activities in Canvas registry order.

named_enum! {
    pub enum Activity {
        Core = 0 => "core", Idle = 1 => "idle", Work = 2 => "work", Play = 3 => "play",
        Rest = 4 => "rest", Meet = 5 => "meet", Panic = 6 => "panic", Raid = 7 => "raid",
        PreRaid = 8 => "pre_raid", Hide = 9 => "hide", Fight = 10 => "fight",
        Celebrate = 11 => "celebrate", AdmireItem = 12 => "admire_item", Avoid = 13 => "avoid",
        Ride = 14 => "ride", PlayDead = 15 => "play_dead", LongJump = 16 => "long_jump",
        Ram = 17 => "ram", Tongue = 18 => "tongue", Swim = 19 => "swim", LaySpawn = 20 => "lay_spawn",
        Sniff = 21 => "sniff", Investigate = 22 => "investigate", Roar = 23 => "roar",
        Emerge = 24 => "emerge", Dig = 25 => "dig",
    }
}

impl Activity {
    pub fn java_hash(self) -> i32 {
        self.name().bytes().fold(0_i32, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(i32::from(byte))
        })
    }
}

impl std::fmt::Display for Activity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
