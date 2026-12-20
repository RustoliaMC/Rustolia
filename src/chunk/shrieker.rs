//! SculkShriekerBlockEntity and the in-flight VibrationSystem.Data.
//! Editing the warning leaves other persistent and plugin fields intact.
use super::ChunkData;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

type Pos = [i32; 3];
const ID: &str = "minecraft:sculk_shrieker";
const CLICK: &str = "minecraft:sculk_sensor_tendrils_clicking";

fn listener(delay: i32) -> Compound {
    [
        ("event_delay", Tag::Int(delay)),
        ("selector", Tag::Compound(Compound::new())),
    ]
    .into_iter()
    .collect()
}

impl ChunkData {
    pub(crate) fn add_shrieker(&mut self, pos: Pos) -> io::Result<bool> {
        if !self.add_empty_entity(pos, ID)? {
            return Ok(false);
        }
        let fields = self.shrieker_mut(pos)?;
        fields.insert("warning_level", Tag::Int(0));
        fields.insert("listener", Tag::Compound(listener(0)));
        Ok(true)
    }

    fn shrieker_mut(&mut self, pos: Pos) -> io::Result<&mut Compound> {
        let (idx, _) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing sculk shrieker"))?;
        let Some(Tag::List(list)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(data) = &mut list[idx] else {
            unreachable!()
        };
        Ok(data)
    }

    pub(crate) fn shriekers(&self, pending_only: bool) -> Vec<Pos> {
        let Ok(list) = self.block_entities() else {
            return vec![];
        };
        list.iter().filter_map(|entry|{
            let Tag::Compound(c)=entry else {return None};
            if !matches!(c.get("id"),Some(Tag::String(id)) if *id==ID) {return None;}
            if pending_only && !matches!(c.get("listener"),Some(Tag::Compound(l)) if l.get("event").is_some()) {
                return None;
            }
            match (c.get("x"),c.get("y"),c.get("z")) {
                (Some(&Tag::Int(x)),Some(&Tag::Int(y)),Some(&Tag::Int(z)))=>Some([x,y,z]),
                _=>None,
            }
        }).collect()
    }

    pub(crate) fn queue_shriek(
        &mut self,
        pos: Pos,
        source: Pos,
        distance: f32,
        uuid: [u8; 16],
    ) -> io::Result<bool> {
        let fields = self.shrieker_mut(pos)?;
        if matches!(fields.get("listener"),Some(Tag::Compound(l)) if l.get("event").is_some()) {
            return Ok(false);
        }
        let mut data = listener((distance.floor() as i32).max(1));
        let values = source
            .into_iter()
            .map(|n| Tag::Double((f64::from(n) + 0.5).to_bits()))
            .collect();
        let uuid = uuid
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&part| i32::from_be_bytes(part))
            .collect();
        let event = [
            ("game_event", Tag::String(CLICK.into())),
            ("pos", Tag::List(values)),
            ("distance", Tag::Float(distance.to_bits())),
            ("source", Tag::IntArray(uuid)),
        ]
        .into_iter()
        .collect();
        data.insert("event", Tag::Compound(event));
        fields.insert("listener", Tag::Compound(data));
        Ok(true)
    }

    // None means the position no longer has a live listener. A delayed
    // event retains its source UUID, never a login-scoped entity id.
    pub(crate) fn advance_shriek(&mut self, pos: Pos) -> io::Result<Option<Option<[u8; 16]>>> {
        let fields = self.shrieker_mut(pos)?;
        let Some(Tag::Compound(l)) = fields.get_mut("listener") else {
            return Ok(None);
        };
        if !matches!(l.get("event"), Some(Tag::Compound(_))) {
            return Ok(None);
        }
        if let Some(Tag::Int(n)) = l.get_mut("event_delay")
            && *n > 1
        {
            *n -= 1;
            return Ok(Some(None));
        }
        let Some(Tag::Compound(event)) = l.remove("event") else {
            return Ok(None);
        };
        l.insert("event_delay", Tag::Int(0));
        let Some(Tag::IntArray(parts)) = event.get("source") else {
            return Ok(None);
        };
        if parts.len() != 4
            || !matches!(event.get("game_event"),Some(Tag::String(name)) if *name==CLICK)
        {
            return Ok(None);
        }
        let mut uuid = [0; 16];
        for (to, v) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
            to.copy_from_slice(&v.to_be_bytes())
        }
        Ok(Some(Some(uuid)))
    }

    pub(crate) fn warning(&self, pos: Pos) -> io::Result<i32> {
        let (_, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing sculk shrieker"))?;
        match fields.get("warning_level") {
            None => Ok(0),
            Some(&Tag::Int(n @ 0..=4)) => Ok(n),
            _ => Err(invalid("invalid shrieker warning")),
        }
    }

    pub(crate) fn set_shrieking(
        &mut self,
        pos @ [x, y, z]: Pos,
        warning: Option<i32>,
    ) -> io::Result<()> {
        let fields = self.shrieker_mut(pos)?;
        if let Some(n) = warning {
            fields.insert("warning_level", Tag::Int(n));
            fields.insert("listener", Tag::Compound(listener(0)));
        }
        let state = self.block(x, y, z).unwrap().clone().with_property(
            "shrieking",
            if warning.is_some() { "true" } else { "false" },
        );
        self.set_block(x, y, z, state).map_err(io::Error::other)?;
        Ok(())
    }

    pub(crate) fn remove_shrieker(&mut self, pos: Pos) -> io::Result<()> {
        let (index, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing sculk shrieker"))?;
        if fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_ref() {
                "id" | "x" | "y" | "z" | "warning_level" | "listener" => false,
                "keepPacked" => !matches!(value, Tag::Byte(0)),
                "components" => !matches!(value,Tag::Compound(c) if c.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("protected shrieker data"));
        }
        if let Some(Tag::List(list)) = Arc::make_mut(&mut self.fields).get_mut("block_entities") {
            list.remove(index);
        }
        Ok(())
    }
}
