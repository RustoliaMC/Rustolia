use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinModel {
    Wide,
    Slim,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinPatch {
    #[serde(rename = "texture", skip_serializing_if = "Option::is_none")]
    pub body: Option<Key>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cape: Option<Key>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elytra: Option<Key>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<SkinModel>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ProfileForm")]
pub struct PaperResolvableProfile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<[i32; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<ProfileProperty>,
    #[serde(flatten)]
    pub skin: SkinPatch,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ProfileForm {
    Named(String),
    Full {
        name: Option<String>,
        id: Option<[i32; 4]>,
        #[serde(rename = "Id")]
        legacy_id: Option<String>,
        #[serde(default)]
        properties: ProfileProperties,
        #[serde(flatten)]
        skin: SkinPatch,
    },
}

#[derive(Default, Deserialize)]
#[serde(untagged)]
enum ProfileProperties {
    #[default]
    Empty,
    List(Vec<ProfileProperty>),
    Map(std::collections::BTreeMap<String, Vec<String>>),
}

impl From<ProfileForm> for PaperResolvableProfile {
    fn from(form: ProfileForm) -> Self {
        match form {
            ProfileForm::Named(name) => Self {
                name: Some(name),
                ..Self::default()
            },
            ProfileForm::Full {
                name,
                id,
                legacy_id,
                properties,
                skin,
            } => {
                let properties = match properties {
                    ProfileProperties::Empty => Vec::new(),
                    ProfileProperties::List(properties) => properties,
                    ProfileProperties::Map(map) => map
                        .into_iter()
                        .flat_map(|(name, values)| {
                            values.into_iter().map(move |value| ProfileProperty {
                                name: name.clone(),
                                value,
                                signature: None,
                            })
                        })
                        .collect(),
                };
                Self {
                    name,
                    id: id.or_else(|| legacy_id.as_deref().and_then(parse_uuid)),
                    properties,
                    skin,
                }
            }
        }
    }
}

pub(in super::super) fn parse_uuid(text: &str) -> Option<[i32; 4]> {
    let hex = text.replace('-', "");
    if hex.len() != 32 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let uuid = u128::from_str_radix(&hex, 16).ok()?;
    Some(std::array::from_fn(|part| {
        (uuid >> (96 - part * 32)) as i32
    }))
}

impl PaperResolvableProfile {
    pub fn dynamic(&self) -> bool {
        self.properties.is_empty() && (self.name.is_some() != self.id.is_some())
    }

    pub fn add_property(&mut self, property: ProfileProperty) -> Result<(), ComponentError> {
        if !self.properties.contains(&property) {
            check(
                self.properties.len() < 16,
                "profile cannot have more than sixteen properties",
            )?;
            self.properties.push(property);
        }
        Ok(())
    }

    pub async fn resolve<E, F, Fut>(&self, lookup: F) -> Result<Self, E>
    where
        F: FnOnce(Option<String>, Option<[i32; 4]>) -> Fut,
        Fut: std::future::Future<Output = Result<Option<Self>, E>>,
    {
        if !self.dynamic() {
            return Ok(self.clone());
        }
        let Some(mut resolved) = lookup(self.name.clone(), self.id).await? else {
            return Ok(self.clone());
        };
        resolved.skin = self.skin.clone();
        Ok(resolved)
    }
}
