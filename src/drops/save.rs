use super::{GroundItem, stack_limit};
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;
use std::sync::Arc;

fn uuid(root: &Compound, name: &str) -> io::Result<Option<[u8; 16]>> {
    match root.get(name) {
        None => Ok(None),
        Some(Tag::IntArray(parts)) if parts.len() == 4 => {
            let mut id = [0; 16];
            for (target, part) in id.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
                *target = part.to_be_bytes();
            }
            Ok(Some(id))
        }
        _ => Err(invalid("invalid item owner or thrower UUID")),
    }
}

impl GroundItem {
    /// Decode an entry in an EntityChunk. Retain unknown root fields. Reject
    /// passengers and opaque stack fields that would be lost during pickup.
    pub fn from_nbt(id: i32, root: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let record = EntityRecord::read(root)?;
        if record.id != "minecraft:item"
            || !matches!(root.get("Passengers"), None | Some(Tag::List(_)))
            || matches!(root.get("Passengers"), Some(Tag::List(items)) if !items.is_empty())
        {
            return Err(invalid("expected a standalone item entity"));
        }
        let Some(Tag::Compound(fields)) = root.get("Item") else {
            return Err(invalid("missing dropped stack"));
        };
        if fields.iter().any(|(name, _)| {
            !matches!(
                name.to_string_lossy().as_str(),
                "id" | "count" | "components"
            )
        }) {
            return Err(invalid("unrecognized dropped item fields"));
        }
        let item = Item::parse(fields)?;
        stack_limit(&item, registry)?;
        let get_short = |name: &str, default: i16| match root.get(name) {
            None => Ok(default),
            Some(&Tag::Short(n)) => Ok(n),
            _ => Err(invalid("invalid dropped item short")),
        };
        let friction = match root.get("Paper.FrictionState") {
            None => None,
            Some(Tag::String(s)) => match s.to_string_lossy().as_str() {
                "TRUE" => Some(true),
                "FALSE" => Some(false),
                "NOT_SET" => None,
                _ => return Err(invalid("unknown Paper.FrictionState")),
            },
            _ => return Err(invalid("invalid Paper.FrictionState")),
        };
        let mut pose = record.pose;
        pose.motion = pose.loaded_motion();
        Ok(Self {
            pickup_order: id as u64,
            event_data: crate::auxiliary::EventData::load(id, record.uuid, root),
            scoreboard_tags: crate::auxiliary::EntityTags::read(root),
            id,
            uuid: record.uuid,
            resistance: item.resolved_resistance(registry)?,
            item: Some(item),
            pose,
            portal_cooldown: record.state.portal_cooldown,
            ticks: 0,
            hints: Default::default(),
            ticks_lived: record.ticks_lived,
            age: i32::from(get_short("Age", 0)?),
            health: get_short("Health", 5)?,
            fire_ticks: record.state.fire_ticks,
            fire_override: match root.get("Paper.FireOverride") {
                Some(Tag::String(value)) if *value == "TRUE" => Some(true),
                Some(Tag::String(value)) if *value == "FALSE" => Some(false),
                Some(Tag::String(_)) => None,
                _ => match root.get("HasVisualFire") {
                    Some(Tag::Byte(value)) => Some(*value != 0),
                    _ => None,
                },
            },
            silent: record.state.silent,
            on_fire: false,
            hits: 0,
            pickup_delay: get_short("PickupDelay", 0)?,
            thrower: uuid(root, "Thrower")?,
            target: uuid(root, "Owner")?,
            invulnerable: record.state.invulnerable,
            invulnerable_time: record.state.invulnerable_time,
            no_gravity: record.state.no_gravity,
            friction,
            source: Some(Arc::new(root.clone())),
        })
    }

    pub fn to_nbt(&self) -> io::Result<Compound> {
        let item = self
            .item()
            .ok_or_else(|| invalid("cannot save a removed item"))?;
        let mut root = self.source.as_deref().cloned().unwrap_or_default();
        let base = EntityRecord::create("minecraft:item", self.uuid, self.pose)?;
        for (name, value) in base.iter() {
            root.insert(name.clone(), value.clone());
        }
        root.insert("Spigot.ticksLived", Tag::Int(self.ticks_lived));
        root.insert("Health", Tag::Short(self.health));
        if self.fire_ticks != 0 || root.get("Fire").is_some() {
            root.insert("Fire", Tag::Short(self.fire_ticks as i16));
        }
        root.insert("Age", Tag::Short(self.age as i16));
        root.insert("PickupDelay", Tag::Short(self.pickup_delay));
        if self.invulnerable_time > 0 {
            root.insert("invulnerable_time", Tag::Int(self.invulnerable_time));
        } else {
            root.remove("invulnerable_time");
        }
        if self.portal_cooldown != 0 || root.get("PortalCooldown").is_some() {
            root.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        for (name, id) in [("Owner", self.target), ("Thrower", self.thrower)] {
            if let Some(id) = id {
                let parts = id
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(i32::from_be_bytes)
                    .collect();
                root.insert(name, Tag::IntArray(parts));
            } else {
                root.remove(name);
            }
        }
        root.insert("Item", item.compound(None));
        self.event_data.write(&mut root);
        self.scoreboard_tags.write(&mut root);
        Ok(root)
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn item_entity_data_is_distinct_from_stack_and_survives_reload() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let drop = GroundItem::new(
        117,
        [3; 16],
        Item::new("diamond", 2)?,
        [0., 64., 0.],
        [0.; 3],
        &registry,
    )?;
    let state: Compound = [("plugin:sentinel", Tag::String("saved".into()))]
        .into_iter()
        .collect();
    drop.clone().event_data.replace(state.clone());
    let fields = drop.to_nbt()?;
    assert_eq!(
        fields.get("BukkitValues"),
        Some(&Tag::Compound(state.clone()))
    );
    let restored = GroundItem::from_nbt(118, &fields, &registry)?;
    assert_eq!(restored.item(), drop.item());
    assert_eq!(restored.event_data.snapshot(), state);
    restored.event_data.replace(Compound::new());
    assert!(restored.to_nbt()?.get("BukkitValues").is_none());
    Ok(())
}
