#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Tone {
    G,
    A,
    B,
    C,
    D,
    E,
    F,
}

impl Tone {
    pub const TONES_COUNT: u8 = 12;
    pub const ALL: [Self; 7] = [
        Self::G,
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
    ];

    pub const fn is_sharpable(self) -> bool {
        !matches!(self, Self::B | Self::E)
    }

    pub const fn id(self, sharp: bool) -> u8 {
        let natural = [1, 3, 5, 6, 8, 10, 11][self as usize];
        (natural + (sharp && self.is_sharpable()) as u8) % Self::TONES_COUNT
    }

    pub fn by_id(id: u8) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tone| id == tone.id(false) || id == tone.id(true))
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Note(u8);

impl Note {
    pub fn new(id: i32) -> Option<Self> {
        (0..=24).contains(&id).then_some(Self(id as u8))
    }

    pub fn from_tone(octave: i32, mut tone: Tone, mut sharp: bool) -> Option<Self> {
        if sharp && !tone.is_sharpable() {
            tone = Tone::ALL[tone as usize + 1];
            sharp = false;
        }
        if !(0..=2).contains(&octave) || (octave == 2 && !(tone == Tone::F && sharp)) {
            return None;
        }
        Self::new(octave * i32::from(Tone::TONES_COUNT) + i32::from(tone.id(sharp)))
    }

    pub fn flat(octave: i32, tone: Tone) -> Option<Self> {
        if octave == 2 {
            return None;
        }
        let previous = Tone::ALL[(tone as usize + Tone::ALL.len() - 1) % Tone::ALL.len()];
        Self::from_tone(octave, previous, previous.is_sharpable())
    }

    pub fn sharp(octave: i32, tone: Tone) -> Option<Self> {
        Self::from_tone(octave, tone, true)
    }
    pub fn natural(octave: i32, tone: Tone) -> Option<Self> {
        Self::from_tone(octave, tone, false)
    }
    pub fn sharped(self) -> Option<Self> {
        Self::new(i32::from(self.0) + 1)
    }
    pub fn flattened(self) -> Option<Self> {
        Self::new(i32::from(self.0) - 1)
    }
    pub const fn id(self) -> u8 {
        self.0
    }
    pub const fn octave(self) -> u8 {
        self.0 / Tone::TONES_COUNT
    }
    pub fn tone(self) -> Tone {
        use Tone::*;
        [F, G, G, A, A, B, C, C, D, D, E, F][usize::from(self.0 % Tone::TONES_COUNT)]
    }
    pub fn is_sharped(self) -> bool {
        self.0 % Tone::TONES_COUNT != self.tone().id(false)
    }
    pub fn pitch(self) -> f32 {
        2.0_f64.powf(f64::from((f32::from(self.0) - 12.0) / 12.0)) as f32
    }
}
