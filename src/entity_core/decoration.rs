//! Decorative avatars and their saved appearance.

use super::{Avatar, HumanoidArm, Pose, player::PlayerModelPart};

pub mod painting {
    //! Painting entity package.
}

pub const DEFAULT_MANNEQUIN_DESCRIPTION: &str = "entity.minecraft.mannequin.label";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MannequinDescription<C> {
    DefaultLabel,
    Custom(C),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MannequinData<P, C> {
    pub profile: Option<P>,
    pub hidden_layers: Vec<PlayerModelPart>,
    pub main_hand: HumanoidArm,
    pub pose: Pose,
    pub immovable: bool,
    pub description: Option<C>,
    pub hide_description: bool,
}

impl<P, C> Default for MannequinData<P, C> {
    fn default() -> Self {
        Self {
            profile: None,
            hidden_layers: Vec::new(),
            main_hand: HumanoidArm::Right,
            pose: Pose::Standing,
            immovable: false,
            description: None,
            hide_description: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Mannequin<P, C> {
    pub avatar: Avatar<P>,
    pose: Pose,
    pub immovable: bool,
    description: MannequinDescription<C>,
    hide_description: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidMannequinPose(pub Pose);

impl<P, C> Mannequin<P, C> {
    pub const ALL_LAYERS: u8 = 0x7f;
    pub const VALID_POSES: [Pose; 5] = [
        Pose::Standing,
        Pose::Crouching,
        Pose::Swimming,
        Pose::FallFlying,
        Pose::Sleeping,
    ];

    pub fn new(profile: P) -> Self {
        let mut avatar = Avatar::new(profile);
        avatar.model_parts = Self::ALL_LAYERS;
        Self {
            avatar,
            pose: Pose::Standing,
            immovable: false,
            description: MannequinDescription::DefaultLabel,
            hide_description: false,
        }
    }

    pub fn pose(&self) -> Pose {
        self.pose
    }
    pub fn set_pose(&mut self, pose: Pose) -> Result<(), InvalidMannequinPose> {
        if !Self::VALID_POSES.contains(&pose) {
            return Err(InvalidMannequinPose(pose));
        }
        self.pose = pose;
        Ok(())
    }
    pub fn description(&self) -> Option<&MannequinDescription<C>> {
        (!self.hide_description).then_some(&self.description)
    }
    pub fn set_description(&mut self, description: MannequinDescription<C>) {
        self.description = description;
    }
    pub fn set_hide_description(&mut self, hide: bool) {
        self.hide_description = hide;
    }
    pub fn is_immobile(&self, base_immobile: bool) -> bool {
        self.immovable || base_immobile
    }
    pub fn is_effective_ai(&self, base_effective_ai: bool) -> bool {
        !self.immovable && base_effective_ai
    }
    pub fn apply_profile_component(&mut self, profile: P) {
        self.avatar.profile = profile;
    }
    pub fn hidden_layers(&self) -> impl Iterator<Item = PlayerModelPart> + '_ {
        PlayerModelPart::ALL
            .iter()
            .copied()
            .filter(|&part| !self.avatar.is_model_part_shown(part))
    }
    pub fn set_hidden_layers(&mut self, hidden: impl IntoIterator<Item = PlayerModelPart>) {
        self.avatar.model_parts = hidden
            .into_iter()
            .fold(Self::ALL_LAYERS, |mask, part| mask & !part.mask());
    }

    pub fn load(&mut self, data: MannequinData<P, C>) {
        if let Some(profile) = data.profile {
            self.avatar.profile = profile;
        }
        self.set_hidden_layers(data.hidden_layers);
        self.avatar.main_arm = data.main_hand;
        self.pose = if Self::VALID_POSES.contains(&data.pose) {
            data.pose
        } else {
            Pose::Standing
        };
        self.immovable = data.immovable;
        self.hide_description = data.hide_description;
        self.description = data.description.map_or(
            MannequinDescription::DefaultLabel,
            MannequinDescription::Custom,
        );
    }
}

impl<P: Clone, C: Clone> Mannequin<P, C> {
    pub fn save(&self) -> MannequinData<P, C> {
        let description = match self.description() {
            Some(MannequinDescription::Custom(description)) => Some(description.clone()),
            _ => None,
        };
        MannequinData {
            profile: Some(self.avatar.profile.clone()),
            hidden_layers: self.hidden_layers().collect(),
            main_hand: self.avatar.main_arm,
            pose: self.pose,
            immovable: self.immovable,
            description,
            hide_description: self.hide_description,
        }
    }
}

impl<P: Default, C> Default for Mannequin<P, C> {
    fn default() -> Self {
        Self::new(P::default())
    }
}
