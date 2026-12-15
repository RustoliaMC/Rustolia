use super::{ActiveEffects, Details, Instance, Kind};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;

impl Instance {
    pub fn from_nbt(fields: &Compound) -> io::Result<Self> {
        let Some(Tag::String(name)) = fields.get("id") else {
            return Err(invalid("missing active effect id"));
        };
        let kind = Kind::lookup(&name.to_string_lossy())
            .ok_or_else(|| invalid("unsupported active effect"))?;
        let mut layer = fields;
        let mut layers: Vec<Details> = Vec::new();
        loop {
            let mut count = usize::from(layers.is_empty());
            let amplifier = match layer.get("amplifier") {
                None => 0,
                Some(&Tag::Byte(value)) => {
                    count += 1;
                    value as u8
                }
                _ => return Err(invalid("invalid active effect amplifier")),
            };
            let duration = match layer.get("duration") {
                None => 0,
                Some(&Tag::Int(value)) if value >= -1 => {
                    count += 1;
                    value
                }
                _ => return Err(invalid("invalid active effect duration")),
            };
            // A plugin can veto EXPIRATION. The vanilla codec omits the
            // resulting zero duration, even for the top-level effect.
            if layers
                .last()
                .is_some_and(|parent| parent.amplifier <= amplifier)
            {
                return Err(invalid("invalid active effect chain"));
            }
            let mut flag = |key: &str, default: bool| match layer.get(key) {
                None => Ok(default),
                Some(&Tag::Byte(value @ (0 | 1))) => {
                    count += 1;
                    Ok(value == 1)
                }
                _ => Err(invalid("invalid active effect flag")),
            };
            let ambient = flag("ambient", false)?;
            let visible = flag("show_particles", true)?;
            let icon = flag("show_icon", visible)?;
            layers.push(Details {
                duration,
                amplifier,
                ambient,
                visible,
                icon,
            });
            match layer.get("hidden_effect") {
                None if count == layer.len() => break,
                Some(Tag::Compound(child)) if count + 1 == layer.len() => layer = child,
                _ => return Err(invalid("unsupported active effect detail")),
            }
        }
        Ok(Self { kind, layers })
    }

    pub fn to_nbt(&self) -> Compound {
        let mut hidden = None;
        for details in self.layers.iter().rev() {
            let mut fields = Compound::new();
            if details.amplifier != 0 {
                fields.insert("amplifier", Tag::Byte(details.amplifier as i8));
            }
            if details.duration != 0 {
                fields.insert("duration", Tag::Int(details.duration));
            }
            if details.ambient {
                fields.insert("ambient", Tag::Byte(1));
            }
            if !details.visible {
                fields.insert("show_particles", Tag::Byte(0));
            }
            fields.insert("show_icon", Tag::Byte(i8::from(details.icon)));
            if let Some(child) = hidden {
                fields.insert("hidden_effect", Tag::Compound(child));
            }
            hidden = Some(fields);
        }
        let mut result = hidden.expect("an active effect has a current layer");
        result.insert("id", Tag::String(self.kind.name().into()));
        result
    }
}

impl ActiveEffects {
    pub(crate) fn parse(list: &[Tag]) -> io::Result<Self> {
        let mut effects = Self::default();
        for row in list {
            let Tag::Compound(fields) = row else {
                return Err(invalid("invalid saved effect"));
            };
            let effect = Instance::from_nbt(fields)?;
            if effects.get(effect.kind).is_some() {
                return Err(invalid("duplicate active effect"));
            }
            effects.instances.push(effect);
        }
        Ok(effects)
    }
}
