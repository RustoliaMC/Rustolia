//! The payment is private to the viewer. The three data slots reflect the
//! currently selected powers on the world's shared BeaconBlockEntity.
use super::*;
use crate::chunk::Beacon;
use crate::effects::Kind;
use crate::nbt::{Compound, Tag};

pub(super) fn payment(item: &Item) -> bool {
    matches!(
        item.id.as_str(),
        "minecraft:netherite_ingot"
            | "minecraft:gold_ingot"
            | "minecraft:iron_ingot"
            | "minecraft:diamond"
            | "minecraft:emerald"
    )
}

impl Menu {
    pub(crate) fn beacon(id: u8) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("beacon requires a positive menu id"));
        }
        Ok(Self {
            id,
            top: vec![None],
            beacon: Some([-1; 3]),
            ..Self::inventory()
        })
    }

    pub(crate) fn is_beacon(&self) -> bool {
        self.beacon.is_some()
    }

    pub(crate) fn beacon_payment(&self) -> Option<&Item> {
        let item = self.beacon.as_ref().and_then(|_| self.top[0].as_ref())?;
        (payment(item) && item.count == 1).then_some(item)
    }

    pub(crate) fn take_beacon_payment(&mut self) -> Option<Item> {
        self.beacon?;
        self.top[0].take()
    }

    #[cfg(test)]
    pub(crate) fn set_beacon_payment(&mut self, item: Option<Item>) {
        if self.beacon.is_some() {
            self.top[0] = item;
        }
    }

    pub(crate) fn open_beacon_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let mut title = Compound::new();
        title.insert("translate", Tag::String("container.beacon".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub(crate) fn beacon_data(
        &mut self,
        beacon: Beacon,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Vec<u8>>> {
        let encode = |effect: Option<Kind>| match effect {
            None => Ok(0i16),
            Some(kind) => registry
                .id("minecraft:mob_effect", kind.name())
                .and_then(|id| i16::try_from(id + 1).ok())
                .ok_or_else(|| invalid("unknown beacon power")),
        };
        let values = [
            beacon.levels as i16,
            encode(beacon.primary)?,
            encode(beacon.secondary)?,
        ];
        let mut packets = Vec::new();
        let previous = self.beacon.ok_or_else(|| invalid("expected beacon"))?;
        for (index, value) in values.into_iter().enumerate() {
            if previous[index] != value {
                let mut bytes = self.close_packet();
                bytes.extend((index as i16).to_be_bytes());
                bytes.extend(value.to_be_bytes());
                packets.push(bytes);
            }
        }
        self.beacon = Some(values);
        Ok(packets)
    }
}
