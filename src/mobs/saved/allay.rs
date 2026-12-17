//! The sample is equipment. Picked-up items live in the independent
//! one-slot InventoryCarrier inventory, and the liked player is a UUID.
use super::*;
use crate::level::BuiltinDimension;
use crate::mobs::allay::{Deposit, Flight, Listener, Note, Pos};
use crate::player_data::Item;
use crate::redstone::music::PLAY;

const LOCATION: &str = "minecraft:liked_noteblock";
const TICKS: &str = "minecraft:liked_noteblock_cooldown_ticks";

fn liked(id: Option<[u8; 16]>, deposit: Option<Deposit>) -> Tag {
    let mut memory = Compound::new();
    if let Some(uuid) = id {
        memory.insert(
            "minecraft:liked_player",
            Tag::Compound([("value", player_tag(uuid))].into_iter().collect()),
        );
    }
    if let Some(at) = deposit {
        let value = Tag::Compound(
            [
                ("dimension", Tag::String(at.dimension.id().into())),
                ("pos", Tag::IntArray(at.pos.to_vec())),
            ]
            .into_iter()
            .collect(),
        );
        memory.insert(
            LOCATION,
            Tag::Compound([("value", value)].into_iter().collect()),
        );
        memory.insert(
            TICKS,
            Tag::Compound([("value", Tag::Int(at.ticks))].into_iter().collect()),
        );
    }
    Tag::Compound([("memories", Tag::Compound(memory))].into_iter().collect())
}

fn listener(note: Option<Note>) -> Tag {
    let mut fields = Compound::new();
    let mut selector = Compound::new();
    let (mut tick, mut delay) = (-1, 0);
    if let Some(note) = note {
        let mut event = Compound::new();
        event.insert("game_event", Tag::String(PLAY.into()));
        event.insert("distance", Tag::Float(note.distance.to_bits()));
        event.insert(
            "pos",
            Tag::List(
                note.pos
                    .map(|v| Tag::Double((f64::from(v) + 0.5).to_bits()))
                    .to_vec(),
            ),
        );
        if let Some(uuid) = note.source {
            event.insert("source", player_tag(uuid));
        }
        match note.flight {
            Flight::Candidate(t) => {
                tick = t;
                selector.insert("event", Tag::Compound(event));
            }
            Flight::Traveling { remaining, .. } => {
                delay = remaining;
                fields.insert("event", Tag::Compound(event));
            }
        }
    }
    selector.insert("tick", Tag::Long(tick));
    fields.insert("selector", Tag::Compound(selector));
    fields.insert("event_delay", Tag::Int(delay));
    Tag::Compound(fields)
}

fn read_listener(
    tag: &Compound,
    memories: &Compound,
    uuid: [u8; 16],
) -> io::Result<Option<Box<Listener>>> {
    let bad = || invalid("invalid allay note memory");
    let mut value = Listener::default();
    if let Some(Tag::Compound(p)) = memories.get(LOCATION) {
        let Some(Tag::Compound(t)) = memories.get(TICKS) else {
            return Err(bad());
        };
        let Some(&Tag::Int(ticks @ 0..=600)) = t.get("value") else {
            return Err(bad());
        };
        let Some(Tag::Compound(at)) = p.get("value") else {
            return Err(bad());
        };
        let Some(Tag::String(name)) = at.get("dimension") else {
            return Err(bad());
        };
        let dimension = [
            BuiltinDimension::Overworld,
            BuiltinDimension::Nether,
            BuiltinDimension::End,
        ]
        .into_iter()
        .find(|d| *name == d.id())
        .ok_or_else(bad)?;
        let Some(Tag::IntArray(pos)) = at.get("pos") else {
            return Err(bad());
        };
        let pos: Pos = pos.as_slice().try_into().map_err(|_| bad())?;
        if pos.iter().any(|c| c.unsigned_abs() > 30_000_000) {
            return Err(bad());
        }
        value.liked = Some(Deposit {
            dimension,
            pos,
            ticks,
        });
    }
    if let Some(original) = tag.get("listener") {
        let Tag::Compound(data) = original else {
            return Err(bad());
        };
        let Some(Tag::Compound(selector)) = data.get("selector") else {
            return Err(bad());
        };
        let Some(&Tag::Long(tick)) = selector.get("tick") else {
            return Err(bad());
        };
        let Some(&Tag::Int(delay @ 0..=32)) = data.get("event_delay") else {
            return Err(bad());
        };
        if let Some(Tag::Compound(event)) = data.get("event").or_else(|| selector.get("event")) {
            let Some(Tag::List(coords)) = event.get("pos") else {
                return Err(bad());
            };
            let mut pos = [0; 3];
            for (at, coord) in pos.iter_mut().zip(coords) {
                let &Tag::Double(bits) = coord else {
                    return Err(bad());
                };
                *at = f64::from_bits(bits).floor() as i32;
                if at.unsigned_abs() > 30_000_000 {
                    return Err(bad());
                }
            }
            let Some(&Tag::Float(bits)) = event.get("distance") else {
                return Err(bad());
            };
            let distance = f32::from_bits(bits);
            if !(0.0..=32.).contains(&distance) {
                return Err(bad());
            }
            let source = match event.get("source") {
                Some(Tag::IntArray(raw)) => Some(player_uuid(raw, uuid)?),
                _ => None,
            };
            let flight = if data.get("event").is_some() {
                Flight::Traveling {
                    remaining: delay,
                    particle: true,
                }
            } else {
                Flight::Candidate(tick)
            };
            value.note = Some(Note {
                pos,
                distance,
                source,
                flight,
            });
        }
        if listener(value.note) != *original {
            return Err(bad());
        }
    }
    Ok((value.note.is_some() || value.liked.is_some()).then(|| Box::new(value)))
}

impl Mob {
    pub(super) fn save_allay(&self, tag: &mut Compound) {
        let data = self.allay.listener.as_deref();
        tag.insert("Brain", liked(self.allay.liked, data.and_then(|l| l.liked)));
        tag.insert("listener", listener(data.and_then(|l| l.note)));
        tag.insert(
            "Inventory",
            Tag::List(
                self.allay
                    .cargo
                    .iter()
                    .map(|item| item.compound(None))
                    .collect(),
            ),
        );
        tag.insert("DuplicationCooldown", Tag::Long(self.allay.cooldown));
    }

    pub(super) fn load_allay(&mut self, tag: &Compound) -> io::Result<()> {
        let bad = || invalid("invalid standalone allay");
        let Some(&Tag::Long(cooldown @ 0..=6000)) = tag.get("DuplicationCooldown") else {
            return Err(bad());
        };
        self.allay.cooldown = cooldown;
        let Some(Tag::Compound(brain)) = tag.get("Brain") else {
            return Err(bad());
        };
        let Some(Tag::Compound(memories)) = brain.get("memories") else {
            return Err(bad());
        };
        self.allay.listener = read_listener(tag, memories, self.uuid)?;
        if let Some(Tag::Compound(memory)) = memories.get("minecraft:liked_player") {
            let Some(Tag::IntArray(parts)) = memory.get("value") else {
                return Err(bad());
            };
            self.allay.liked = Some(player_uuid(parts, self.uuid)?);
        }
        if let Some(Tag::Compound(gear)) = tag.get("equipment") {
            let Some(Tag::Compound(raw)) = gear.get("mainhand") else {
                return Err(bad());
            };
            let item = Item::parse(raw)?;
            if item.count != 1 {
                return Err(bad());
            }
            self.allay.held = Some(Box::new(item));
        }
        let Some(Tag::List(stacks)) = tag.get("Inventory") else {
            return Err(bad());
        };
        self.allay.cargo = match stacks.as_slice() {
            [] => None,
            [Tag::Compound(raw)] => Some(Box::new(Item::parse(raw)?)),
            _ => return Err(bad()),
        };
        if tag.get("drop_chances").is_some()
            || !matches_brain(
                tag.get("Brain").expect("validated allay brain"),
                &liked(
                    self.allay.liked,
                    self.allay.listener.as_deref().and_then(|l| l.liked),
                ),
                &["minecraft:liked_player", LOCATION, TICKS],
            )
            || tag.get("equipment") != self.equipment().as_ref()
            || self.allay.held.is_some() != self.allay.liked.is_some()
        {
            return Err(bad());
        }
        Ok(())
    }
}
