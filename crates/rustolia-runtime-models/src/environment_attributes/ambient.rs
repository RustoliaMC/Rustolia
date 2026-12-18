use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SoundEvent {
    Reference(String),
    Direct {
        sound_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<f32>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientAdditionsSettings {
    pub sound: SoundEvent,
    pub tick_chance: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientMoodSettings {
    pub sound: SoundEvent,
    pub tick_delay: i32,
    pub block_search_extent: i32,
    pub offset: f64,
}

impl AmbientMoodSettings {
    pub fn legacy_cave_settings() -> Self {
        Self {
            sound: SoundEvent::Reference("minecraft:ambient.cave".into()),
            tick_delay: 6000,
            block_search_extent: 8,
            offset: 2.0,
        }
    }
}

/// Particle options retain the fields supplied by the particle type's registry codec.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParticleOptions {
    #[serde(rename = "type")]
    pub particle_type: String,
    #[serde(flatten)]
    pub parameters: Map<String, Value>,
}

impl ParticleOptions {
    pub fn simple(particle_type: impl Into<String>) -> Self {
        Self {
            particle_type: particle_type.into(),
            parameters: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientParticle {
    pub particle: ParticleOptions,
    pub probability: f32,
}

impl AmbientParticle {
    pub fn can_spawn(&self, next_float: impl FnOnce() -> f32) -> bool {
        next_float() <= self.probability
    }

    pub fn of(particle: ParticleOptions, probability: f32) -> Vec<Self> {
        vec![Self {
            particle,
            probability,
        }]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AmbientSounds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#loop: Option<SoundEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mood: Option<AmbientMoodSettings>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "compact_additions"
    )]
    pub additions: Vec<AmbientAdditionsSettings>,
}

impl AmbientSounds {
    pub const EMPTY: Self = Self {
        r#loop: None,
        mood: None,
        additions: Vec::new(),
    };

    pub fn legacy_cave_settings() -> Self {
        Self {
            mood: Some(AmbientMoodSettings::legacy_cave_settings()),
            ..Self::EMPTY
        }
    }
}

mod compact_additions {
    use super::AmbientAdditionsSettings;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Input {
        List(Vec<AmbientAdditionsSettings>),
        Single(AmbientAdditionsSettings),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<AmbientAdditionsSettings>, D::Error> {
        Ok(match Input::deserialize(deserializer)? {
            Input::List(list) => list,
            Input::Single(addition) => vec![addition],
        })
    }

    pub fn serialize<S: Serializer>(
        additions: &[AmbientAdditionsSettings],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match additions {
            [addition] => addition.serialize(serializer),
            _ => additions.serialize(serializer),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Music {
    pub sound: SoundEvent,
    pub min_delay: i32,
    pub max_delay: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace_current_music: bool,
}

impl Music {
    pub fn game_music(sound: SoundEvent) -> Self {
        Self {
            sound,
            min_delay: 12000,
            max_delay: 24000,
            replace_current_music: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BackgroundMusic {
    #[serde(rename = "default", default, skip_serializing_if = "Option::is_none")]
    pub default_music: Option<Music>,
    #[serde(rename = "creative", default, skip_serializing_if = "Option::is_none")]
    pub creative_music: Option<Music>,
    #[serde(
        rename = "underwater",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub underwater_music: Option<Music>,
}

impl BackgroundMusic {
    pub const EMPTY: Self = Self {
        default_music: None,
        creative_music: None,
        underwater_music: None,
    };

    pub fn overworld() -> Self {
        Self {
            default_music: Some(Music::game_music(SoundEvent::Reference(
                "minecraft:music.game".into(),
            ))),
            creative_music: Some(Music::game_music(SoundEvent::Reference(
                "minecraft:music.creative".into(),
            ))),
            underwater_music: None,
        }
    }

    pub fn new(music: Music) -> Self {
        Self {
            default_music: Some(music),
            ..Self::EMPTY
        }
    }

    pub fn from_sound(sound: SoundEvent) -> Self {
        Self::new(Music::game_music(sound))
    }

    pub fn with_underwater(mut self, music: Music) -> Self {
        self.underwater_music = Some(music);
        self
    }

    pub fn select(&self, creative: bool, underwater: bool) -> Option<&Music> {
        if underwater && self.underwater_music.is_some() {
            self.underwater_music.as_ref()
        } else if creative && self.creative_music.is_some() {
            self.creative_music.as_ref()
        } else {
            self.default_music.as_ref()
        }
    }
}
