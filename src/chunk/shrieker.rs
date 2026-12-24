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
            if pending_only && !matches!(c.get("listener"),Some(Tag::Compound(l)) if l.get("event").is_some()
                || matches!(l.get("selector"), Some(Tag::Compound(selector)) if selector.get("event").is_some())) {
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
        tick: i64,
    ) -> io::Result<bool> {
        let fields = self.shrieker_mut(pos)?;
        if !matches!(fields.get("listener"), Some(Tag::Compound(_))) {
            fields.insert("listener", Tag::Compound(listener(0)));
        }
        let Some(Tag::Compound(data)) = fields.get_mut("listener") else {
            unreachable!()
        };
        if data.get("event").is_some() {
            return Ok(false);
        }
        if let Some(Tag::Compound(selector)) = data.get("selector")
            && let Some(Tag::Compound(event)) = selector.get("event")
            && (selector.get("tick") != Some(&Tag::Long(tick))
                || matches!(event.get("distance"), Some(&Tag::Float(old)) if f32::from_bits(old) <= distance))
        {
            return Ok(false);
        }
        // All candidates have the same game event and therefore the same frequency.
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
        let selector = [("event", Tag::Compound(event)), ("tick", Tag::Long(tick))]
            .into_iter()
            .collect();
        data.insert("selector", Tag::Compound(selector));
        Ok(true)
    }

    // None means the position no longer has a live listener. A delayed
    // event retains its source UUID, never a login-scoped entity id.
    pub(crate) fn advance_shriek(
        &mut self,
        pos: Pos,
        tick: i64,
        ready: bool,
    ) -> io::Result<Option<Option<[u8; 16]>>> {
        let fields = self.shrieker_mut(pos)?;
        let Some(Tag::Compound(l)) = fields.get_mut("listener") else {
            return Ok(None);
        };
        if l.get("event").is_none() {
            let Some(Tag::Compound(selector)) = l.get_mut("selector") else {
                return Ok(None);
            };
            if matches!(selector.get("tick"), Some(&Tag::Long(selected)) if selected >= tick) {
                return Ok(Some(None));
            }
            let Some(Tag::Compound(event)) = selector.remove("event") else {
                return Ok(None);
            };
            selector.insert("tick", Tag::Long(-1));
            let delay = match event.get("distance") {
                Some(&Tag::Float(distance)) => f32::from_bits(distance).floor() as i32,
                _ => 0,
            };
            l.insert("event_delay", Tag::Int(delay));
            l.insert("event", Tag::Compound(event));
        }
        if let Some(Tag::Int(n)) = l.get_mut("event_delay") {
            *n = n.saturating_sub(1).max(0);
            if *n > 0 {
                return Ok(Some(None));
            }
        }
        if !ready {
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

#[test]
fn lane_b_shrieker_selects_nearest_and_waits_for_neighbors() -> io::Result<()> {
    let mut chunk = crate::storage::flat_chunk(crate::region::ChunkPos::new(0, 0));
    let pos = [0, 70, 0];
    chunk
        .set_block(0, 70, 0, super::BlockState::new(ID))
        .unwrap();
    assert!(chunk.add_shrieker(pos)?);
    assert!(chunk.queue_shriek(pos, [6, 70, 0], 6.0, [1; 16], 20)?);
    assert!(chunk.queue_shriek(pos, [2, 70, 0], 2.0, [2; 16], 20)?);
    assert!(!chunk.queue_shriek(pos, [-2, 70, 0], 2.0, [3; 16], 20)?);
    assert!(!chunk.queue_shriek(pos, [1, 70, 0], 1.0, [3; 16], 21)?);
    assert_eq!(chunk.shriekers(true), [pos]);
    assert_eq!(chunk.advance_shriek(pos, 20, true)?, Some(None));
    assert_eq!(chunk.advance_shriek(pos, 21, true)?, Some(None));
    assert_eq!(chunk.advance_shriek(pos, 22, false)?, Some(None));
    assert_eq!(chunk.advance_shriek(pos, 30, false)?, Some(None));
    assert_eq!(chunk.advance_shriek(pos, 31, true)?, Some(Some([2; 16])));
    assert!(chunk.shriekers(true).is_empty());
    Ok(())
}
