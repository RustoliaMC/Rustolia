//! A login sends the latest report from its owner without doing TCP I/O on
//! the region worker. Preference and config teardown run even between reports.
#[cfg(test)]
mod comparison;
mod memory;

use super::Session;
use crate::canvas_runtime::world::region_bar::{
    BarKind, RamSample, RegionizedRamBar, RegionizedTpsBar, TpsSample,
};
use crate::chat::{Component, ComponentSerialization};
use crate::nbt::{Tag, write_network};
use crate::player_data::{BarPlacement, RegionBar, RegionBars};
use crate::protocol::boss::{BOSS_EVENT, Bar, Color, next_region_bar_id, remove_packet};
use std::io;

const ACTION_BAR: u32 = 89;

pub(super) struct Displays {
    tps: Display,
    ram: Display,
    tps_format: RegionizedTpsBar,
    ram_format: RegionizedRamBar,
    last_action: Option<BarKind>,
}

impl Default for Displays {
    fn default() -> Self {
        Self {
            tps: Display::default(),
            ram: Display::default(),
            tps_format: RegionizedTpsBar::new(0),
            ram_format: RegionizedRamBar::new(0),
            last_action: None,
        }
    }
}

#[derive(Default)]
struct Display {
    // Adventure retains the last boss title and progress after hide.
    bar: Option<Bar>,
    showing: bool,
}

fn action_bar(entry: RegionBar) -> bool {
    entry.enabled && entry.placement == BarPlacement::ActionBar
}

impl Displays {
    pub(super) fn tick(
        &mut self,
        session: &mut Session<'_>,
        entries: &RegionBars,
    ) -> io::Result<()> {
        let live = session.world.reload.current();
        let config = live
            .as_deref()
            .map_or(session.region_bars, |s| &s.region_bars);
        let mut tps = entries.tps;
        let mut ram = entries.ram;
        tps.enabled &= config.enable_tps_bar;
        ram.enabled &= config.enable_ram_bar;

        let mut send = |id, data: &[u8]| session.conn.send(id, data);
        self.reconcile(tps, ram, &mut send)?;
        let Some(m) = session.slot.region_samples.poll(tps.enabled || ram.enabled) else {
            return Ok(());
        };
        if tps.enabled {
            let (name, progress) = self.tps_format.build_component(
                Some(&config.tps_bar_format),
                TpsSample {
                    tps: m.tps,
                    average_tick_ns: m.average_tick_ns,
                    utilisation: m.utilisation,
                    players: i32::try_from(m.players).unwrap_or(i32::MAX),
                    sprinting: m.sprinting,
                    rate: m.tick_rate,
                },
            );
            let name = ComponentSerialization::to_nbt(&name).map_err(io::Error::other)?;
            self.tps
                .update(tps, Color::Blue, (name, progress), &mut send)?;
            if action_bar(tps) {
                self.last_action = Some(BarKind::Tps);
            }
        }
        if ram.enabled {
            let (name, progress) = memory::sample().map_or_else(
                || (Component::literal("RAM: N/A"), 0.0),
                |(used, max)| {
                    self.ram_format.build_component(
                        Some(&config.ram_bar_format),
                        RamSample {
                            used_bytes: i64::try_from(used).unwrap_or(i64::MAX),
                            max_bytes: i64::try_from(max).unwrap_or(i64::MAX),
                            rate: m.tick_rate,
                        },
                    )
                },
            );
            let name = ComponentSerialization::to_nbt(&name).map_err(io::Error::other)?;
            self.ram
                .update(ram, Color::Green, (name, progress), &mut send)?;
            if action_bar(ram) {
                self.last_action = Some(BarKind::Ram);
            }
        }
        Ok(())
    }

    pub(super) fn reset(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.reconcile(
            RegionBar::default(),
            RegionBar::default(),
            &mut |id, data| session.conn.send(id, data),
        )
    }

    fn reconcile(
        &mut self,
        tps: RegionBar,
        ram: RegionBar,
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.tps.reconcile(tps, send)?;
        self.ram.reconcile(ram, send)?;
        if self.last_action.is_some_and(|kind| match kind {
            BarKind::Tps => !action_bar(tps),
            BarKind::Ram => !action_bar(ram),
        }) {
            send(
                ACTION_BAR,
                &ComponentSerialization::write_network(&Component::empty())?,
            )?;
            self.last_action = None;
        }
        Ok(())
    }
}

impl Display {
    fn reconcile(
        &mut self,
        entry: RegionBar,
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.showing && (!entry.enabled || action_bar(entry)) {
            let id = self.bar.as_ref().expect("visible resource bar").id;
            send(BOSS_EVENT, &remove_packet(id))?;
            self.showing = false;
        }
        Ok(())
    }

    fn update(
        &mut self,
        entry: RegionBar,
        color: Color,
        (name, progress): (Tag, f32),
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if action_bar(entry) {
            // The client fades action text. Refresh it even on identical samples.
            return send(ACTION_BAR, &write_network(&name).map_err(io::Error::other)?);
        }
        let bar = self.bar.get_or_insert_with(|| {
            let mut bar = Bar::new([0; 16], Tag::String("Waiting for region update...".into()));
            bar.color = color;
            bar
        });
        if !self.showing {
            bar.id = next_region_bar_id();
            send(BOSS_EVENT, &bar.add_packet()?)?;
            self.showing = true;
        }
        // RegionResourceBar.DisplayManager updates the name before progress.
        if bar.name != name {
            bar.name = name;
            send(BOSS_EVENT, &bar.name_packet()?)?;
        }
        if bar.progress != progress {
            bar.progress = progress;
            send(BOSS_EVENT, &bar.progress_packet())?;
        }
        Ok(())
    }
}

#[test]
fn region_bar_cadence_changes_placement_and_refreshes_action_text() -> io::Result<()> {
    let mut display = Display::default();
    let boss = RegionBar {
        enabled: true,
        placement: BarPlacement::BossBar,
    };
    let action = RegionBar {
        placement: BarPlacement::ActionBar,
        ..boss
    };
    let sample = || (Tag::String("Players 2".into()), 0.25);
    let mut packets = Vec::new();
    let mut send = |id, payload: &[u8]| {
        packets.push((id, payload.to_vec()));
        Ok(())
    };
    display.update(boss, Color::Blue, sample(), &mut send)?;
    display.update(boss, Color::Blue, sample(), &mut send)?;
    display.reconcile(action, &mut send)?;
    display.update(action, Color::Blue, sample(), &mut send)?;
    display.update(action, Color::Blue, sample(), &mut send)?;
    // Re-showing sends the previous title and progress on a new ADD.
    display.update(boss, Color::Blue, sample(), &mut send)?;
    display.reconcile(RegionBar::default(), &mut send)?;
    let actions: Vec<_> = packets
        .iter()
        .map(|(id, data)| {
            if *id == BOSS_EVENT {
                data[16]
            } else {
                *id as u8
            }
        })
        .collect();
    assert_eq!(actions, [0, 3, 2, 1, 89, 89, 0, 1]);
    assert_eq!(&packets[0].1[..16], &packets[3].1[..16]);
    assert_eq!(&packets[6].1[..16], &packets[7].1[..16]);
    assert_ne!(&packets[0].1[..16], &packets[6].1[..16]);
    assert!(crate::play::ViewerChange::boss_event(&packets[0].1).is_none());
    assert!(crate::play::ViewerChange::boss_event(&packets[3].1).is_none());
    let mut ordinary = packets[0].1.clone();
    ordinary[6] = 0x40;
    assert!(crate::play::ViewerChange::boss_event(&ordinary).is_some());
    assert_eq!(packets[4], packets[5]);
    assert_eq!(packets[4].1, write_network(&sample().0).unwrap());
    Ok(())
}
