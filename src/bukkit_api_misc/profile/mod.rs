//! `org.bukkit.profile` player-profile and texture contracts.

/// `PlayerTextures.SkinModel`: the skin overlay model.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SkinModel {
    /// The classic (wide) arm model.
    #[default]
    Classic,
    /// The slim (Alex) arm model.
    Slim,
}

/// A player's skin/cape texture set (`org.bukkit.profile.PlayerTextures`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlayerTextures {
    skin: Option<String>,
    skin_model: SkinModel,
    cape: Option<String>,
}

impl PlayerTextures {
    /// Whether no texture URLs are set.
    pub fn is_empty(&self) -> bool {
        self.skin.is_none() && self.cape.is_none()
    }

    /// Drop all texture data.
    pub fn clear(&mut self) {
        self.skin = None;
        self.cape = None;
    }

    pub fn skin(&self) -> Option<&str> {
        self.skin.as_deref()
    }

    /// Set the skin URL and default (classic) skin model.
    pub fn set_skin(&mut self, skin_url: Option<String>) {
        self.skin = skin_url;
        self.skin_model = SkinModel::Classic;
    }

    /// Set the skin URL and skin model together.
    pub fn set_skin_with_model(&mut self, skin_url: Option<String>, skin_model: SkinModel) {
        self.skin = skin_url;
        self.skin_model = skin_model;
    }

    pub fn skin_model(&self) -> SkinModel {
        self.skin_model
    }

    pub fn cape(&self) -> Option<&str> {
        self.cape.as_deref()
    }

    pub fn set_cape(&mut self, cape_url: Option<String>) {
        self.cape = cape_url;
    }
}

/// A player profile (`org.bukkit.profile.PlayerProfile`). Identity and textures
/// are pure data; `isComplete`/`update` (remote lookups) are host-supplied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerProfile {
    unique_id: Option<String>,
    name: Option<String>,
    textures: PlayerTextures,
}

impl PlayerProfile {
    /// Build a profile from an optional id and name with empty textures.
    pub fn new(unique_id: Option<String>, name: Option<String>) -> Self {
        PlayerProfile {
            unique_id,
            name,
            textures: PlayerTextures::default(),
        }
    }

    pub fn unique_id(&self) -> Option<&str> {
        self.unique_id.as_deref()
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn textures(&self) -> &PlayerTextures {
        &self.textures
    }

    pub fn set_textures(&mut self, textures: PlayerTextures) {
        self.textures = textures;
    }
}
