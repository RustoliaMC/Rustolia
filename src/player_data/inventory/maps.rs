//! ExplorationMapFunction adds one static '+' marker to the item, not
//! the saved map pixel data. Other decorations remain opaque on disk.
use super::*;

impl Item {
    pub(crate) const MAP_DECORATIONS: &str = "minecraft:map_decorations";

    // SetNameFunction.Target.ITEM_NAME is distinct from an anvil's
    // custom_name. Accept only the eight translated camp map labels.
    pub(crate) fn camp_name(tag: &Tag) -> Option<&'static str> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let Tag::String(key) = fields.get("translate")? else {
            return None;
        };
        if fields.len() != 1 {
            return None;
        }
        crate::loot::treasure::camp_names().find(|name| *key == *name)
    }

    pub(crate) fn set_camp_name(&mut self, name: &str) -> io::Result<()> {
        if self.id != "minecraft:abandoned_camp_map"
            || !crate::loot::treasure::camp_names().any(|key| key == name)
        {
            return Err(invalid("invalid camp map label"));
        }
        let mut fields = Compound::new();
        fields.insert("translate", Tag::String(name.into()));
        self.components
            .insert(Self::PATROL_NAME, Tag::Compound(fields));
        Ok(())
    }

    pub(crate) fn is_map(&self) -> bool {
        self.id == "minecraft:filled_map" || self.map_icon().is_some()
    }

    pub(crate) fn map_icon(&self) -> Option<&'static str> {
        Some(match self.id.as_str() {
            "minecraft:woodland_mansion_map" => "minecraft:mansion",
            "minecraft:ocean_monument_map" => "minecraft:monument",
            "minecraft:buried_trial_chambers_map" => "minecraft:trial_chambers",
            "minecraft:jungle_pyramid_map" => "minecraft:jungle_temple",
            "minecraft:swamp_hut_map" => "minecraft:swamp_hut",
            "minecraft:desert_village_map" => "minecraft:village_desert",
            "minecraft:plains_village_map" => "minecraft:village_plains",
            "minecraft:savanna_village_map" => "minecraft:village_savanna",
            "minecraft:snowy_village_map" => "minecraft:village_snowy",
            "minecraft:taiga_village_map" => "minecraft:village_taiga",
            "minecraft:buried_treasure_map" => "minecraft:red_x",
            "minecraft:buried_ancient_city_map" => "minecraft:ancient_city",
            "minecraft:buried_mineshaft_map" => "minecraft:mineshaft",
            "minecraft:desert_pyramid_map" => "minecraft:desert_pyramid",
            "minecraft:abandoned_camp_map" => "minecraft:abandoned_camp",
            "minecraft:warm_ocean_ruins_map" => "minecraft:ocean_ruin_warm",
            _ => return None,
        })
    }

    pub(crate) fn map_target(&self) -> Option<(&'static str, i32, i32)> {
        if !self.id.ends_with("_map") {
            return None;
        }
        let tag = self.components.get(Self::MAP_DECORATIONS)?;
        self.read_map_target(tag)
    }

    pub(crate) fn read_map_target(&self, tag: &Tag) -> Option<(&'static str, i32, i32)> {
        let icon = self.map_icon()?;
        let Tag::Compound(markers) = tag else {
            return None;
        };
        let Tag::Compound(fields) = markers.get("+")? else {
            return None;
        };
        if markers.len() != 1
            || fields.len() != 4
            || !matches!(fields.get("type"),Some(Tag::String(name)) if *name==icon)
            || fields.get("rotation") != Some(&Tag::Float(180f32.to_bits()))
        {
            return None;
        }
        let coord = |name: &str| {
            let &Tag::Double(bits) = fields.get(name)? else {
                return None;
            };
            let n = f64::from_bits(bits) as i32;
            (f64::from(n).to_bits() == bits).then_some(n)
        };
        Some((icon, coord("x")?, coord("z")?))
    }

    pub(crate) fn set_map_target(&mut self, x: i32, z: i32) -> io::Result<()> {
        self.check_map()?;
        let icon = self
            .map_icon()
            .ok_or_else(|| invalid("not an exploration map"))?;
        if self.components.get(Self::MAP_DECORATIONS).is_some() {
            return Err(invalid("duplicate map decorations"));
        }
        let mut fields = Compound::new();
        fields.insert("type", Tag::String(icon.into()));
        fields.insert("x", Tag::Double(f64::from(x).to_bits()));
        fields.insert("z", Tag::Double(f64::from(z).to_bits()));
        fields.insert("rotation", Tag::Float(180f32.to_bits()));
        let mut markers = Compound::new();
        markers.insert("+", Tag::Compound(fields));
        self.components
            .insert(Self::MAP_DECORATIONS, Tag::Compound(markers));
        Ok(())
    }
}
