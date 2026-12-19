//! Canvas EnderPearls.addPearl and Pearl.spawn log suspension and successful
//! reattachment. Disk checkpoints and terminal impacts are separate events.
use super::*;
use crate::level::BuiltinDimension;
use crate::play::operators::format_uuid;
use std::io::Write;

type Uuid = [u8; 16];
type Positions = HashMap<Uuid, [i32; 3]>;

pub(in crate::play) struct PearlLog {
    shooter: Option<Uuid>,
    pending: Positions,
}

impl World {
    pub(in crate::play) fn pearl_log(&self, shooter: Uuid, enabled: bool) -> PearlLog {
        let shooter = (enabled && !self.staged_copy()).then_some(shooter);
        PearlLog {
            shooter,
            pending: shooter
                .map(|id| self.pearl_positions(id))
                .unwrap_or_default(),
        }
    }

    // Snapshot only the player's unresolved pearls. In particular, don't
    // hold the shared flight lock while formatting or writing diagnostics.
    fn pearl_positions(&self, shooter: Uuid) -> Positions {
        let Some(sim) = self.mobs.get() else {
            return HashMap::new();
        };
        sim.shots
            .lock()
            .unwrap()
            .values()
            .flat_map(|group| group.iter())
            .filter(|flight| {
                flight.shooter == shooter
                    && flight.shot.kind == crate::thrown::Kind::Pearl
                    && flight.shot.hit.is_none()
            })
            .map(|flight| {
                (
                    flight.shot.uuid,
                    flight.shot.pose.pos.map(|v| v.floor() as i32),
                )
            })
            .collect()
    }
}

impl PearlLog {
    pub(in crate::play) fn spawned(&mut self, tickets: &PearlTickets, dimension: BuiltinDimension) {
        if self.pending.is_empty() {
            return;
        }
        let acquired = |id| tickets.acquired(id);
        if dimension == BuiltinDimension::Overworld {
            self.report_spawned(acquired, &mut io::stderr());
        } else {
            self.report_spawned_in(dimension, acquired, &mut io::stderr());
        }
    }

    fn report_spawned(&mut self, acquired: impl Fn(Uuid) -> bool, out: &mut impl Write) {
        self.report_spawned_in(BuiltinDimension::Overworld, acquired, out);
    }

    fn report_spawned_in(
        &mut self,
        dimension: BuiltinDimension,
        acquired: impl Fn(Uuid) -> bool,
        out: &mut impl Write,
    ) {
        let level = dimension.id().trim_start_matches("minecraft:");
        self.pending.retain(|&id, &mut [x, y, z]| {
            if !acquired(id) {
                return true;
            }
            // Util.getLevelName strips the default namespace.
            let _ = writeln!(
                out,
                "Spawned saved pearl [{x}, {y}, {z}] in level ({level})"
            );
            false
        });
    }

    pub(in crate::play) fn saved(&self, world: &World) {
        if let Some(shooter) = self.shooter {
            self.report_saved(shooter, world.pearl_positions(shooter), &mut io::stderr());
        }
    }

    fn report_saved(&self, shooter: Uuid, shots: Positions, out: &mut impl Write) {
        for (id, [x, y, z]) in shots {
            // An interrupted login can leave a saved pearl still pending.
            if !self.pending.contains_key(&id) {
                let _ = writeln!(
                    out,
                    "Saved pearl at [{x}, {y}, {z}] for {}",
                    format_uuid(shooter)
                );
            }
        }
    }
}

#[test]
fn pearl_diagnostics_require_successful_ticket_and_only_report_once() {
    let shooter = [0x9a; 16];
    let pending = HashMap::from([([1; 16], [-3, 74, 51]), ([2; 16], [27, 90, 46])]);
    let mut log = PearlLog {
        shooter: Some(shooter),
        pending,
    };
    let mut output = Vec::new();
    for _ in 0..2 {
        log.report_spawned(|id| id == [1; 16], &mut output);
    }
    let shots = HashMap::from([([1; 16], [-4, 76, 53]), ([2; 16], [27, 90, 46])]);
    log.report_saved(shooter, shots, &mut output);
    assert_eq!(
        String::from_utf8(output).unwrap(),
        concat!(
            "Spawned saved pearl [-3, 74, 51] in level (overworld)\n",
            "Saved pearl at [-4, 76, 53] for 9a9a9a9a-9a9a-9a9a-9a9a-9a9a9a9a9a9a\n",
        )
    );
}
