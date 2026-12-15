//! Canvas RegionResourceBar display state belongs to the player. The
//! world switches gate each one-second update, independently of tick rate.
mod format;
mod memory;

use super::Session;
use crate::nbt::{Tag, write_network};
use crate::player_data::{BarPlacement, RegionBar, RegionBars};
use crate::protocol::boss::{BOSS_EVENT, Bar, Color, remove_packet};
use std::io;

const ACTION_BAR: u32 = 89;

#[derive(Default)]
pub(super) struct Displays {
    tps: Display,
    ram: Display,
}

#[derive(Default)]
struct Display {
    // Paper discards the underlying ServerBossEvent on hide, but Adventure
    // retains the last name and progress for the next addViewer call.
    bar: Option<Bar>,
    showing: bool,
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
        // Boss removal also waits for the owner's next display tick.
        let tps = config.enable_tps_bar && (entries.tps.enabled || self.tps.showing);
        let ram = config.enable_ram_bar && (entries.ram.enabled || self.ram.showing);
        let Some(m) = session.slot.region_samples.poll(tps || ram) else {
            return Ok(());
        };
        let mut send = |id, data: &[u8]| session.conn.send(id, data);
        if tps {
            self.tps.update(
                entries.tps,
                Color::Blue,
                || {
                    format::tps(
                        &config.tps_bar_format,
                        m.tps,
                        m.mspt,
                        m.utilisation,
                        m.players,
                        m.sprinting,
                        f64::from(m.rate),
                    )
                },
                &mut send,
            )?;
        }
        if ram {
            self.ram.update(
                entries.ram,
                Color::Green,
                || match memory::sample() {
                    Some((used, max)) => {
                        format::ram(&config.ram_bar_format, used, max, f64::from(m.rate))
                    }
                    None => (Tag::String("RAM: N/A".into()), 0.),
                },
                &mut send,
            )?;
        }
        Ok(())
    }
}

impl Display {
    fn update(
        &mut self,
        entry: RegionBar,
        color: Color,
        sample: impl FnOnce() -> (Tag, f32),
        send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.showing && (!entry.enabled || entry.placement == BarPlacement::ActionBar) {
            let id = self.bar.as_ref().expect("visible resource bar").id;
            send(BOSS_EVENT, &remove_packet(id))?;
            self.showing = false;
        }
        if !entry.enabled {
            return Ok(());
        }
        let (name, progress) = sample();
        if entry.placement == BarPlacement::ActionBar {
            // The client fades action text. Refresh it even on identical samples.
            return send(ACTION_BAR, &write_network(&name).map_err(io::Error::other)?);
        }
        let bar = self.bar.get_or_insert_with(|| {
            let mut bar = Bar::new([0; 16], Tag::String("Waiting for region update...".into()));
            bar.color = color;
            bar
        });
        if !self.showing {
            getrandom::fill(&mut bar.id).map_err(io::Error::other)?;
            bar.id[6] = (bar.id[6] & 15) | 0x40;
            bar.id[8] = (bar.id[8] & 63) | 0x80;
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
    display.update(boss, Color::Blue, sample, &mut send)?;
    display.update(boss, Color::Blue, sample, &mut send)?;
    display.update(action, Color::Blue, sample, &mut send)?;
    display.update(action, Color::Blue, sample, &mut send)?;
    // Re-showing sends the previous title and progress on a new ADD.
    display.update(boss, Color::Blue, sample, &mut send)?;
    display.update(
        RegionBar::default(),
        Color::Blue,
        || panic!("disabled"),
        &mut send,
    )?;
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
    assert_eq!(packets[4], packets[5]);
    assert_eq!(packets[4].1, write_network(&sample().0).unwrap());
    Ok(())
}
