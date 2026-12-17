//! Player-shaped living entities retain their appearance data in its NBT form.
use super::Kind;
#[cfg(test)]
use super::Mob;
#[cfg(test)]
use crate::auxiliary::EntityPose;
use crate::chat::ComponentSerialization;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mannequin {
    fields: Compound,
}

impl Mannequin {
    pub(super) const FIELDS: &[&str] = &[
        "profile",
        "pose",
        "immovable",
        "description",
        "hide_description",
        "hidden_layers",
        "main_hand",
    ];

    pub(super) fn load(tag: &Compound) -> io::Result<Arc<Self>> {
        let data = Self {
            fields: Self::FIELDS
                .iter()
                .filter_map(|&key| tag.get(key).map(|value| (key, value.clone())))
                .collect(),
        };
        if let Some(profile) = data.fields.get("profile")
            && Item::head_component(Item::PROFILE, profile).is_none()
        {
            return Err(invalid("invalid mannequin profile"));
        }
        if let Some(pose) = data.fields.get("pose")
            && !matches!(pose, Tag::String(pose) if matches!(
                pose.to_string_lossy().as_str(),
                "standing" | "fall_flying" | "sleeping" | "swimming" | "crouching"
            ))
        {
            return Err(invalid("invalid mannequin pose"));
        }
        for key in ["immovable", "hide_description"] {
            if !matches!(data.fields.get(key), None | Some(Tag::Byte(0 | 1))) {
                return Err(invalid("invalid mannequin flag"));
            }
        }
        if let Some(description) = data.fields.get("description") {
            ComponentSerialization::from_nbt(description)
                .map_err(|_| invalid("invalid mannequin description"))?;
        }
        if let Some(hand) = data.fields.get("main_hand")
            && !matches!(hand, Tag::String(hand) if *hand == "left" || *hand == "right")
        {
            return Err(invalid("invalid mannequin main hand"));
        }
        if let Some(layers) = data.fields.get("hidden_layers")
            && !matches!(layers, Tag::List(layers) if layers.iter().all(|layer| {
                matches!(layer, Tag::String(name) if LAYERS.iter().any(|&layer| *name == layer))
            }))
        {
            return Err(invalid("invalid mannequin skin layers"));
        }
        Ok(Arc::new(data))
    }

    pub(super) fn save(&self, tag: &mut Compound) {
        for (key, value) in self.fields.iter() {
            tag.insert(key.clone(), value.clone());
        }
    }

    pub(crate) fn immovable(&self) -> bool {
        matches!(self.fields.get("immovable"), Some(Tag::Byte(1)))
    }

    pub(crate) fn pose(&self) -> u8 {
        match self.fields.get("pose") {
            Some(Tag::String(pose)) if *pose == "fall_flying" => 1,
            Some(Tag::String(pose)) if *pose == "sleeping" => 2,
            Some(Tag::String(pose)) if *pose == "swimming" => 3,
            Some(Tag::String(pose)) if *pose == "crouching" => 5,
            _ => 0,
        }
    }

    pub(super) fn dimensions(&self) -> [f64; 2] {
        let dimensions: [f32; 2] = match self.pose() {
            1 | 3 => [0.6, 0.6],
            2 => [0.2, 0.2],
            5 => [0.6, 1.5],
            _ => return Kind::Mannequin.dimensions(),
        };
        dimensions.map(f64::from)
    }

    pub(super) fn eye_height(&self) -> f64 {
        f64::from(match self.pose() {
            1 | 3 => 0.4f32,
            2 => 0.2,
            5 => 1.27,
            _ => 1.62,
        })
    }
}

const LAYERS: [&str; 7] = [
    "cape",
    "jacket",
    "left_sleeve",
    "right_sleeve",
    "left_pants_leg",
    "right_pants_leg",
    "hat",
];

#[test]
fn mannequin_nbt_preserves_profile_pose_and_hidden_description() -> io::Result<()> {
    let mut fields = Mob::new(1, Kind::Mannequin, EntityPose::default(), false)?.save();
    fields.insert(
        "profile",
        Tag::Compound(
            [
                ("id", Tag::IntArray(vec![1, 2, 3, 4])),
                ("name", Tag::String("Example".into())),
                (
                    "texture",
                    Tag::String("minecraft:entity/player/slim/alex".into()),
                ),
                ("model", Tag::String("slim".into())),
            ]
            .into_iter()
            .collect(),
        ),
    );
    fields.insert("pose", Tag::String("crouching".into()));
    fields.insert("immovable", Tag::Byte(1));
    fields.insert(
        "description",
        Tag::Compound(
            [("text", Tag::String("Guide".into()))]
                .into_iter()
                .collect(),
        ),
    );
    fields.insert("hide_description", Tag::Byte(1));
    fields.insert("main_hand", Tag::String("left".into()));
    fields.insert("hidden_layers", Tag::List(vec![Tag::String("hat".into())]));

    let mob = Mob::load(1, &fields)?;
    assert_eq!(mob.dimensions(), [0.6f32, 1.5f32].map(f64::from));
    assert!(mob.mannequin.as_ref().unwrap().immovable());
    assert_eq!(mob.save(), fields);
    Ok(())
}
