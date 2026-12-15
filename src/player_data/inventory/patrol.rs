//! Canonical item components used by Raid.getOminousBannerTemplate and a
//! pillager's ordinary one-arrow charge. No nested player-defined projectiles.
use super::*;
use crate::player_data::BannerLayer;

impl Item {
    pub(crate) const CHARGED_ARROW: &'static str = "minecraft:charged_projectiles";
    pub(crate) const HIDE_PATTERNS: &'static str = "minecraft:tooltip_display";
    pub(crate) const PATROL_NAME: &'static str = "minecraft:item_name";
    pub(crate) const RARITY: &'static str = "minecraft:rarity";

    pub(crate) fn patrol_component(&self, key: &str) -> Option<Tag> {
        match key {
            Self::CHARGED_ARROW if self.id == "minecraft:crossbow" => {
                Some(Tag::List(vec![Tag::Compound(
                    [("id", Tag::String("minecraft:arrow".into()))]
                        .into_iter()
                        .collect(),
                )]))
            }
            _ if self.id != "minecraft:white_banner" => None,
            Self::PATROL_NAME => Some(Tag::Compound(
                [(
                    "translate",
                    Tag::String("block.minecraft.ominous_banner".into()),
                )]
                .into_iter()
                .collect(),
            )),
            Self::HIDE_PATTERNS => Some(Tag::Compound(
                [(
                    "hidden_components",
                    Tag::List(vec![Tag::String("minecraft:banner_patterns".into())]),
                )]
                .into_iter()
                .collect(),
            )),
            Self::RARITY => Some(Tag::String("uncommon".into())),
            _ => None,
        }
    }

    pub(crate) fn add_patrol_component(&mut self, key: &str) -> io::Result<()> {
        let tag = self
            .patrol_component(key)
            .ok_or_else(|| invalid("invalid patrol component"))?;
        self.components.insert(key, tag);
        Ok(())
    }

    pub(crate) fn ominous_banner() -> Self {
        let mut banner = Item::new("minecraft:white_banner", 1).expect("valid banner");
        let layers = [
            ("rhombus", "cyan"),
            ("stripe_bottom", "light_gray"),
            ("stripe_center", "gray"),
            ("border", "light_gray"),
            ("stripe_middle", "black"),
            ("half_horizontal", "light_gray"),
            ("circle", "light_gray"),
            ("border", "black"),
        ]
        .map(|(pattern, color)| BannerLayer {
            pattern: format!("minecraft:{pattern}"),
            color: color.into(),
        });
        banner
            .set_banner_patterns(&layers)
            .expect("valid captain banner");
        for key in [Self::HIDE_PATTERNS, Self::PATROL_NAME, Self::RARITY] {
            banner
                .add_patrol_component(key)
                .expect("valid captain banner component");
        }
        banner
    }
}
