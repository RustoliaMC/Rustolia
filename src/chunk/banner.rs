//! BannerBlockEntity stores layers bottom-to-top. Its base dye is a
//! property of the standing or wall block, never a block entity field.
use super::{BlockState, ChunkData, Compound, Tag};
use crate::player_data::{BANNER_PATTERNS, BannerLayer, DYE_COLORS, Item};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

pub const BANNER: &str = "minecraft:banner";
const LIMIT: usize = 20; // CraftBukkit BannerBlockEntity.setPatterns

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Banner {
    pub color: String,
    pub name: Option<Tag>,
    layers: Vec<BannerLayer>,
}

impl Banner {
    pub(crate) fn dye(state: &BlockState) -> Option<&'static str> {
        Self::dye_name(&state.name().to_string_lossy())
    }

    pub(crate) fn dye_name(name: &str) -> Option<&'static str> {
        let base = name.strip_prefix("minecraft:")?.strip_suffix("_banner")?;
        let dye = base.strip_suffix("_wall").unwrap_or(base);
        DYE_COLORS.into_iter().find(|&value| value == dye)
    }

    fn from_block(color: &str, fields: &Compound) -> io::Result<Self> {
        if !matches!(fields.get("id"),Some(Tag::String(id)) if *id==BANNER)
            || fields.iter().any(|(key, value)| {
                if *key == "components" {
                    !matches!(value,Tag::Compound(data) if data.is_empty())
                } else if *key == "keepPacked" || *key == "allow_op_features" {
                    !matches!(value, Tag::Byte(0))
                } else {
                    !(*key == "id"
                        || *key == "x"
                        || *key == "y"
                        || *key == "z"
                        || *key == "patterns"
                        || *key == "CustomName")
                }
            })
        {
            return Err(invalid("unsupported banner block entity"));
        }
        let name = match fields.get("CustomName") {
            None => None,
            Some(tag @ Tag::String(text)) if crate::anvil::valid_name(text) => Some(tag.clone()),
            _ => return Err(invalid("unsupported banner name")),
        };
        // Reject long imported lists on mutation rather than silently
        // discarding data. Fresh placement applies CraftBukkit's item cap.
        let layers = match fields.get("patterns") {
            None => Vec::new(),
            Some(Tag::List(list)) if list.len() <= LIMIT => list
                .iter()
                .map(BannerLayer::parse)
                .collect::<io::Result<_>>()?,
            _ => return Err(invalid("unsupported banner patterns")),
        };
        Ok(Self {
            color: color.to_owned(),
            name,
            layers,
        })
    }

    fn from_item(
        color: &str,
        item: Option<&Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let mut banner = Self {
            color: color.to_owned(),
            name: None,
            layers: Vec::new(),
        };
        if let Some(item) = item {
            crate::menu::metadata(registry, item)?;
            if item.id != format!("minecraft:{color}_banner")
                || item.components().iter().any(|(key, value)| {
                    *key != BANNER_PATTERNS
                        && !(*key == crate::anvil::CUSTOM_NAME
                            && matches!(value,Tag::String(text) if crate::anvil::valid_name(text)))
                })
            {
                return Err(invalid("unsupported banner item"));
            }
            banner.name = item.components().get(crate::anvil::CUSTOM_NAME).cloned();
            banner.layers = item.banner_patterns()?;
            banner.layers.truncate(LIMIT);
        }
        Ok(banner)
    }

    pub(crate) fn item(&self, registry: &RegistrySnapshot) -> io::Result<Item> {
        let mut stack = Item::new(&format!("minecraft:{}_banner", self.color), 1)?;
        stack.set_banner_patterns(&self.layers)?;
        if let Some(Tag::String(text)) = &self.name {
            stack.set_custom_name(Some(&text.to_string_lossy()))?;
        }
        crate::menu::metadata(registry, &stack)?;
        Ok(stack)
    }

    fn save(&self, network: bool) -> Compound {
        let mut fields = Compound::new();
        // Paper forces the empty list onto the wire to clear old patterns.
        if network || !self.layers.is_empty() {
            fields.insert(
                "patterns",
                Tag::List(self.layers.iter().map(BannerLayer::to_tag).collect()),
            );
        }
        if let Some(name) = &self.name {
            fields.insert("CustomName", name.clone());
        }
        fields.insert("components", Tag::Compound(Compound::new()));
        fields
    }

    pub(crate) fn update_tag(&self) -> Tag {
        Tag::Compound(self.save(true))
    }

    pub(crate) fn network(state: &BlockState, fields: &Compound) -> Option<Tag> {
        Self::from_block(Self::dye(state)?, fields)
            .ok()
            .map(|banner| banner.update_tag())
    }
}

impl ChunkData {
    fn find_banner(&self, pos @ [x, y, z]: [i32; 3]) -> io::Result<Option<(usize, Banner)>> {
        let Some(color) = self.block(x, y, z).and_then(Banner::dye) else {
            return Ok(None);
        };
        let (index, fields) = self
            .find_block_entity_id(pos, BANNER)?
            .ok_or_else(|| invalid("missing banner block entity"))?;
        Ok(Some((index, Banner::from_block(color, fields)?)))
    }

    pub fn banner_at(&self, pos: [i32; 3]) -> io::Result<Option<Banner>> {
        Ok(self.find_banner(pos)?.map(|(_, banner)| banner))
    }

    pub(crate) fn place_banner(
        &mut self,
        pos @ [x, y, z]: [i32; 3],
        item: Option<&Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let color = self
            .block(x, y, z)
            .and_then(Banner::dye)
            .ok_or_else(|| invalid("expected a banner"))?;
        if self.find_block_entity_id(pos, BANNER)?.is_some() {
            return Err(invalid("duplicate banner block entity"));
        }
        let mut data = Banner::from_item(color, item, registry)?.save(false);
        data.insert("id", Tag::String(BANNER.into()));
        data.insert("x", Tag::Int(x));
        data.insert("y", Tag::Int(y));
        data.insert("z", Tag::Int(z));
        data.insert("keepPacked", Tag::Byte(0));
        if self.fields.get("block_entities").is_none() {
            Arc::make_mut(&mut self.fields).insert("block_entities", Tag::List(Vec::new()));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(invalid("invalid banner list"));
        };
        entries.push(Tag::Compound(data));
        Ok(())
    }

    pub(crate) fn remove_banner(
        &mut self,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Item> {
        let (index, banner) = self
            .find_banner(pos)?
            .ok_or_else(|| invalid("missing banner"))?;
        let item = banner.item(registry)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return Err(invalid("invalid banner list"));
        };
        entries.remove(index);
        Ok(item)
    }
}
