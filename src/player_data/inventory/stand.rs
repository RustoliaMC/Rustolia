//! Whitelisted ArmorStand appearance data. Placement must never import a
//! UUID, passengers, coordinates, equipment or arbitrary entity NBT.
use super::*;

const JOINTS: [&str; 6] = ["Head", "Body", "LeftArm", "RightArm", "LeftLeg", "RightLeg"];
const DEFAULT_POSE: [[f32; 3]; 6] = [
    [0.; 3],
    [0.; 3],
    [-10., 0., -10.],
    [-15., 0., 10.],
    [-1., 0., -1.],
    [1., 0., 1.],
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StandAppearance {
    pub flags: u8,
    pub invisible: bool,
    pub no_gravity: bool,
    pub name_visible: bool,
    pub disabled: i32,
    /// Head, body, left arm, right arm, left leg and right leg in degrees.
    pub rotations: [[f32; 3]; 6],
}

impl Default for StandAppearance {
    fn default() -> Self {
        Self {
            flags: 0,
            invisible: false,
            no_gravity: false,
            name_visible: false,
            disabled: 0,
            rotations: DEFAULT_POSE,
        }
    }
}

impl StandAppearance {
    pub const ENTITY: &'static str = "minecraft:armor_stand";
    pub const SMALL: u8 = 1;
    pub const ARMS: u8 = 4;
    pub const NO_BASE: u8 = 8;
    pub const MARKER: u8 = 16;

    pub fn small(&self) -> bool {
        self.flags & Self::SMALL != 0
    }

    pub fn marker(&self) -> bool {
        self.flags & Self::MARKER != 0
    }

    pub fn valid(&self) -> bool {
        self.flags & !(Self::SMALL | Self::ARMS | Self::NO_BASE | Self::MARKER) == 0
            && self
                .rotations
                .iter()
                .flatten()
                .all(|a| a.is_finite() && a.abs() < 360.)
    }

    pub(crate) fn parse(fields: &Compound, item: bool) -> io::Result<Self> {
        let mut result = Self::default();
        if item && !matches!(fields.get("id"), Some(Tag::String(s)) if *s == Self::ENTITY) {
            return Err(invalid("wrong armor stand item entity"));
        }
        for (name, value) in fields.iter() {
            let flag = || match value {
                Tag::Byte(b @ (0 | 1)) => Ok(*b != 0),
                _ => Err(invalid("invalid armor stand flag")),
            };
            match (name.to_string_lossy().as_str(), value) {
                ("Invisible", _) => result.invisible = flag()?,
                ("NoGravity", _) => result.no_gravity = flag()?,
                ("CustomNameVisible", _) => result.name_visible = flag()?,
                ("Small", _) => result.flags |= u8::from(flag()?) * Self::SMALL,
                ("ShowArms", _) => result.flags |= u8::from(flag()?) * Self::ARMS,
                ("NoBasePlate", _) => result.flags |= u8::from(flag()?) * Self::NO_BASE,
                ("Marker", _) => result.flags |= u8::from(flag()?) * Self::MARKER,
                ("DisabledSlots", Tag::Int(mask)) => result.disabled = *mask,
                ("Pose", Tag::Compound(pose)) => {
                    for (key, value) in pose.iter() {
                        let index = JOINTS
                            .iter()
                            .position(|joint| *key == *joint)
                            .ok_or_else(|| invalid("invalid armor stand joint"))?;
                        let Tag::List(axes) = value else {
                            return Err(invalid("invalid armor stand rotation"));
                        };
                        if axes.len() != 3 {
                            return Err(invalid("invalid armor stand rotation"));
                        }
                        for (axis, tag) in result.rotations[index].iter_mut().zip(axes) {
                            let Tag::Float(bits) = tag else {
                                return Err(invalid("invalid armor stand angle"));
                            };
                            let angle = f32::from_bits(*bits);
                            if !angle.is_finite() {
                                return Err(invalid("nonfinite armor stand angle"));
                            }
                            *axis = angle % 360.;
                        }
                    }
                }
                ("id", _) => {}
                _ if item => return Err(invalid("unsupported armor stand item field")),
                // Full records are separately round-tripped by the stand loader.
                _ => {}
            }
        }
        Ok(result)
    }

    pub(crate) fn save(&self, fields: &mut Compound) -> io::Result<()> {
        if !self.valid() {
            return Err(invalid("invalid armor stand appearance"));
        }
        fields.insert("Invisible", Tag::Byte(self.invisible as i8));
        fields.insert("Small", Tag::Byte(self.small() as i8));
        fields.insert("ShowArms", Tag::Byte((self.flags & Self::ARMS != 0) as i8));
        fields.insert(
            "NoBasePlate",
            Tag::Byte((self.flags & Self::NO_BASE != 0) as i8),
        );
        fields.insert("DisabledSlots", Tag::Int(self.disabled));
        for (key, present) in [
            ("Marker", self.marker()),
            ("NoGravity", self.no_gravity),
            ("CustomNameVisible", self.name_visible),
        ] {
            if present {
                fields.insert(key, Tag::Byte(1));
            }
        }
        let mut pose = Compound::new();
        for (i, angles) in self.rotations.iter().enumerate() {
            if *angles != DEFAULT_POSE[i] {
                pose.insert(
                    JOINTS[i],
                    Tag::List(angles.iter().map(|a| Tag::Float(a.to_bits())).collect()),
                );
            }
        }
        fields.insert("Pose", Tag::Compound(pose));
        Ok(())
    }
}

impl Item {
    pub(crate) const ENTITY_DATA: &str = "minecraft:entity_data";

    pub(crate) fn stand_appearance(&self) -> io::Result<StandAppearance> {
        if self.id != StandAppearance::ENTITY {
            return Err(invalid("unexpected entity data"));
        }
        match self.components.get(Self::ENTITY_DATA) {
            None => Ok(StandAppearance::default()),
            Some(Tag::Compound(data)) => StandAppearance::parse(data, true),
            _ => Err(invalid("invalid armor stand item data")),
        }
    }

    pub(crate) fn add_stand_data(&mut self, mut fields: Compound) -> bool {
        if self.id != StandAppearance::ENTITY
            || fields.get("id").is_some()
            || self.components.get(Self::ENTITY_DATA).is_some()
        {
            return false;
        }
        fields.insert("id", Tag::String(StandAppearance::ENTITY.into()));
        if StandAppearance::parse(&fields, true).is_err() {
            return false;
        }
        self.components
            .insert(Self::ENTITY_DATA, Tag::Compound(fields));
        true
    }
}
