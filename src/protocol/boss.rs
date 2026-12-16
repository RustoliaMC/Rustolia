//! ClientboundBossEventPacket bodies for protocol 777. Membership belongs
//! to the caller. Each connection remembers only its currently visible bars.
use super::invalid;
use crate::nbt::{Tag, write_network};
use std::collections::{BTreeMap, HashSet, btree_map::Entry};
use std::io;

#[cfg(test)]
mod comparison;

pub const BOSS_EVENT: u32 = 9;

// Reserve a version-8 UUID prefix for native region resource bars. The
// plugin packet ingress rejects this prefix, including for updates/removes.
const REGION_BAR_PREFIX: [u8; 8] = *b"RustBa\x80r";

pub(crate) fn is_region_bar_id(bytes: &[u8]) -> bool {
    bytes.starts_with(&REGION_BAR_PREFIX)
}

pub(crate) fn next_region_bar_id() -> [u8; 16] {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    const VARIANT: u64 = 1 << 63;
    let serial = NEXT
        .try_update(Relaxed, Relaxed, |value| {
            (value < VARIANT / 2).then_some(value + 1)
        })
        .expect("region boss bar UUID space exhausted");
    let mut id = [0; 16];
    id[..8].copy_from_slice(&REGION_BAR_PREFIX);
    id[8..].copy_from_slice(&(VARIANT | serial).to_be_bytes());
    id
}

// The protocol writes these Java enum ordinals as single-byte VarInts.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

impl Color {
    pub const ALL: [Self; 7] = [
        Self::Pink,
        Self::Blue,
        Self::Red,
        Self::Green,
        Self::Yellow,
        Self::Purple,
        Self::White,
    ];

    pub fn name(self) -> &'static str {
        ["pink", "blue", "red", "green", "yellow", "purple", "white"][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.name() == name)
    }

    /// BossBarColor.getFormatting for the bracketed command display.
    pub fn formatting(self) -> &'static str {
        match self {
            Self::Pink => "red",
            Self::Red => "dark_red",
            Self::Purple => "dark_blue",
            _ => self.name(),
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Progress,
    Notched6,
    Notched10,
    Notched12,
    Notched20,
}

impl Overlay {
    pub const ALL: [Self; 5] = [
        Self::Progress,
        Self::Notched6,
        Self::Notched10,
        Self::Notched12,
        Self::Notched20,
    ];

    pub fn name(self) -> &'static str {
        [
            "progress",
            "notched_6",
            "notched_10",
            "notched_12",
            "notched_20",
        ][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub id: [u8; 16],
    /// Trusted ComponentSerialization network tag, without the command's
    /// hover, insertion or square brackets.
    pub name: Tag,
    pub progress: f32,
    pub color: Color,
    pub overlay: Overlay,
    pub darken: bool,
    pub music: bool,
    pub fog: bool,
}

fn packet(id: [u8; 16], operation: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(17 + data.len() + if operation == 0 { 7 } else { 0 });
    bytes.extend(id);
    bytes.push(operation);
    bytes.extend_from_slice(data);
    bytes
}

pub fn remove_packet(id: [u8; 16]) -> Vec<u8> {
    packet(id, 1, &[])
}

impl Bar {
    /// Initial appearance of a newly created custom boss event.
    pub fn new(id: [u8; 16], name: Tag) -> Self {
        Self {
            id,
            name,
            progress: 0.0,
            color: Color::White,
            overlay: Overlay::Progress,
            darken: false,
            music: false,
            fog: false,
        }
    }

    fn flags(&self) -> u8 {
        u8::from(self.darken) | (u8::from(self.music) << 1) | (u8::from(self.fog) << 2)
    }

    fn title(&self) -> io::Result<Vec<u8>> {
        if !matches!(self.name, Tag::String(_) | Tag::Compound(_) | Tag::List(_)) {
            return Err(invalid("invalid boss bar component"));
        }
        write_network(&self.name).map_err(|_| invalid("invalid boss bar name"))
    }

    pub fn add_packet(&self) -> io::Result<Vec<u8>> {
        let mut data = packet(self.id, 0, &self.title()?);
        data.extend(self.progress.to_be_bytes());
        data.extend([self.color as u8, self.overlay as u8, self.flags()]);
        Ok(data)
    }

    pub fn progress_packet(&self) -> Vec<u8> {
        packet(self.id, 2, &self.progress.to_be_bytes())
    }

    pub fn name_packet(&self) -> io::Result<Vec<u8>> {
        Ok(packet(self.id, 3, &self.title()?))
    }

    pub fn style_packet(&self) -> Vec<u8> {
        packet(self.id, 4, &[self.color as u8, self.overlay as u8])
    }

    pub fn properties_packet(&self) -> Vec<u8> {
        packet(self.id, 5, &[self.flags()])
    }
}

#[derive(Default)]
pub struct Tracker {
    sent: BTreeMap<[u8; 16], Bar>,
    visible: HashSet<[u8; 16]>,
}

impl Tracker {
    /// Send the delta for one player's complete visible set. A hidden bar
    /// is forgotten and gets a fresh ADD when shown again. Retain scratch
    /// capacity and reuse titles when only the progress changes.
    pub fn sync(
        &mut self,
        visible: &[Bar],
        mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.visible.clear();
        for bar in visible {
            if !self.visible.insert(bar.id) {
                return Err(invalid("duplicate visible boss bar UUID"));
            }
        }
        let removed = self
            .sent
            .keys()
            .filter(|id| !self.visible.contains(*id))
            .copied()
            .collect::<Vec<_>>();
        for id in removed {
            send(BOSS_EVENT, &remove_packet(id))?;
            self.sent.remove(&id);
        }
        for bar in visible {
            let old = match self.sent.entry(bar.id) {
                Entry::Vacant(slot) => {
                    send(BOSS_EVENT, &bar.add_packet()?)?;
                    slot.insert(bar.clone());
                    continue;
                }
                Entry::Occupied(slot) => slot.into_mut(),
            };
            if old.progress != bar.progress {
                send(BOSS_EVENT, &bar.progress_packet())?;
                old.progress = bar.progress;
            }
            if old.name != bar.name {
                send(BOSS_EVENT, &bar.name_packet()?)?;
                old.name.clone_from(&bar.name);
            }
            if old.color != bar.color || old.overlay != bar.overlay {
                send(BOSS_EVENT, &bar.style_packet())?;
                old.color = bar.color;
                old.overlay = bar.overlay;
            }
            if old.flags() != bar.flags() {
                send(BOSS_EVENT, &bar.properties_packet())?;
                old.darken = bar.darken;
                old.music = bar.music;
                old.fog = bar.fog;
            }
        }
        Ok(())
    }
}
