//! Mode defaults from GameType.updatePlayerAbilities. The player's flight
//! state survives a switch to creative, except for the near-ground check.
use super::*;
use crate::properties::GameMode;

impl GameMode {
    pub fn from_id(id: i32) -> Option<Self> {
        Some(match id {
            0 => Self::Survival,
            1 => Self::Creative,
            2 => Self::Adventure,
            3 => Self::Spectator,
            _ => return None,
        })
    }

    pub fn id(self) -> u8 {
        match self {
            Self::Survival => 0,
            Self::Creative => 1,
            Self::Adventure => 2,
            Self::Spectator => 3,
        }
    }

    pub fn may_build(self) -> bool {
        matches!(self, Self::Survival | Self::Creative)
    }

    pub fn may_fly(self) -> bool {
        matches!(self, Self::Creative | Self::Spectator)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerAbilities {
    pub mode: GameMode,
    pub previous: Option<GameMode>,
    pub flying: bool,
    pub fly_speed: f32,
    pub walk_speed: f32,
}

impl PlayerAbilities {
    pub fn new(mode: GameMode) -> Self {
        Self {
            mode,
            previous: None,
            flying: mode == GameMode::Spectator,
            fly_speed: 0.05,
            walk_speed: 0.1,
        }
    }

    pub fn change_mode(&mut self, mode: GameMode, near_ground: bool) -> bool {
        if self.mode == mode {
            return false;
        }
        self.previous = Some(self.mode);
        self.mode = mode;
        self.flying = mode == GameMode::Spectator
            || (mode == GameMode::Creative && self.flying && !near_ground);
        true
    }

    pub fn set_flying(&mut self, requested: bool) {
        if self.mode.may_fly() {
            self.flying = requested;
        }
    }

    pub fn packet(&self) -> Vec<u8> {
        let mut flags = if self.mode.may_fly() { 5 } else { 0 };
        if self.mode == GameMode::Creative {
            flags |= 8;
        }
        if self.flying {
            flags |= 2;
        }
        let mut payload = vec![flags];
        payload.extend(self.fly_speed.to_be_bytes());
        payload.extend(self.walk_speed.to_be_bytes());
        payload
    }
}

fn speed(fields: &Compound, name: &str, fallback: f32) -> io::Result<f32> {
    match fields.get(name) {
        Some(Tag::Float(bits)) if f32::from_bits(*bits).is_finite() => Ok(f32::from_bits(*bits)),
        None => Ok(fallback),
        _ => Err(invalid(format!("invalid {name}"))),
    }
}

impl PlayerData {
    pub fn abilities(&self) -> io::Result<PlayerAbilities> {
        let mut abilities = PlayerAbilities::new(GameMode::from_id(self.game_type).unwrap());
        abilities.previous = GameMode::from_id(integer(&self.root, "previousPlayerGameType", -1)?);
        if let Some(fields) = child(&self.root, "abilities")? {
            abilities.fly_speed = speed(fields, "flySpeed", 0.05)?;
            abilities.walk_speed = speed(fields, "walkSpeed", 0.1)?;
            if abilities.mode == GameMode::Creative {
                abilities.flying = integer(fields, "flying", 0)? != 0;
            }
        }
        Ok(abilities)
    }

    pub fn set_abilities(&mut self, abilities: PlayerAbilities) -> io::Result<()> {
        if !abilities.fly_speed.is_finite()
            || !abilities.walk_speed.is_finite()
            || (abilities.flying && !abilities.mode.may_fly())
        {
            return Err(invalid("invalid player abilities"));
        }
        child(&self.root, "abilities")?;
        let mode = abilities.mode;
        self.info.game_type = i32::from(mode.id());
        self.root
            .insert("playerGameType", Tag::Int(self.info.game_type));
        if let Some(previous) = abilities.previous {
            self.root
                .insert("previousPlayerGameType", Tag::Int(i32::from(previous.id())));
        } else {
            self.root.remove("previousPlayerGameType");
        }
        let fields = child_mut(&mut self.root, "abilities");
        for (key, flag) in [
            ("invulnerable", mode.may_fly()),
            ("mayfly", mode.may_fly()),
            ("flying", abilities.flying),
            ("instabuild", mode == GameMode::Creative),
            ("mayBuild", mode.may_build()),
        ] {
            fields.insert(key, Tag::Byte(i8::from(flag)));
        }
        fields.insert("flySpeed", Tag::Float(abilities.fly_speed.to_bits()));
        fields.insert("walkSpeed", Tag::Float(abilities.walk_speed.to_bits()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GameMode::*;

    #[test]
    fn abilities_follow_mode_transitions_and_flight_permission() {
        for initial in [Survival, Creative, Adventure, Spectator] {
            let mut player = PlayerAbilities::new(initial);
            assert!(!player.change_mode(initial, true));
            player.set_flying(true);
            assert_eq!(player.flying, initial.may_fly());
            for (mode, flags) in [
                (Survival, 0),
                (Adventure, 0),
                (Spectator, 7),
                (Creative, 13),
            ] {
                let mut change = player;
                if change.change_mode(mode, true) {
                    assert_eq!(change.previous, Some(initial));
                    assert_eq!(change.packet()[0], flags);
                }
            }
        }
        let mut player = PlayerAbilities::new(Spectator);
        player.change_mode(Creative, false);
        assert_eq!(player.packet()[0], 15);
    }
}
