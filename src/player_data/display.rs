use super::PlayerData;
use crate::commands::view::resource;
use crate::nbt::Tag;
use crate::protocol::{put_string, put_varint, waypoint::Icon};

// Keep both the wire packet and command list feedback within the play frame.
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub(crate) struct PostEffects {
    pub ids: Vec<String>,
    pub dirty: bool,
    pub opaque: bool,
}

impl PostEffects {
    pub fn fits(&self, extra: &str) -> bool {
        self.ids.iter().map(|id| id.len() + 3).sum::<usize>() + extra.len() + 3 <= MAX_BYTES
    }

    pub fn packet(&self) -> Vec<u8> {
        let mut body = Vec::new();
        put_varint(&mut body, self.ids.len());
        for id in &self.ids {
            put_string(&mut body, id);
        }
        body
    }
}

impl PlayerData {
    pub(crate) fn post_effects(&self) -> PostEffects {
        let mut result = PostEffects::default();
        let Some(value) = self.root.get("post_effects") else {
            return result;
        };
        let read = || {
            let Tag::List(values) = value else {
                return None;
            };
            let mut used = 0;
            values
                .iter()
                .map(|value| {
                    let Tag::String(s) = value else { return None };
                    let id = resource(&s.to_string_lossy())?;
                    used += id.len() + 3;
                    (used <= MAX_BYTES).then_some(id)
                })
                .collect::<Option<Vec<_>>>()
        };
        match read() {
            Some(ids) => result.ids = ids,
            None => result.opaque = true,
        }
        result
    }

    pub(crate) fn waypoint(&self) -> Icon {
        Icon::load(&self.root).unwrap_or_else(|_| {
            let mut icon = Icon::default();
            icon.opaque = true;
            icon
        })
    }

    pub(crate) fn set_displays(&mut self, icon: &Icon, effects: &PostEffects) {
        icon.save(&mut self.root);
        if !effects.opaque {
            self.root.insert(
                "post_effects",
                Tag::List(
                    effects
                        .ids
                        .iter()
                        .map(|id| Tag::String(id.as_str().into()))
                        .collect(),
                ),
            );
        }
    }
}
