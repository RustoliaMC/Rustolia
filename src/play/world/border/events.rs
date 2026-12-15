//! Paper calls the plugins before touching the extent. A callback may read
//! the current border or edit another property. Apply only this field on
//! return so unrelated changes and the untouched interpolation anchor survive.
use super::{Arc, Binding, BorderState, BuiltinDimension, Live, WorldBorder, io};
use crate::play::world::{World, WorldAccess};

#[derive(Clone, Copy, Debug)]
pub enum BorderEdit {
    Center([f64; 2]),
    Bounds {
        from: f64,
        target: f64,
        ticks: i64,
        timed: bool,
    },
    Damage(f64),
    Buffer(f64),
    WarningTime(i32),
    WarningDistance(i32),
}

#[derive(Clone, Copy, Debug)]
pub enum BorderEvent {
    Center { old: [f64; 2], new: [f64; 2] },
    Bounds { from: f64, target: f64, ticks: i64 },
    Finished { from: f64, target: f64, ticks: i64 },
}

/// None vetoes a new center or size. Completion is informational.
pub type BorderEvents =
    Arc<dyn Fn(BuiltinDimension, BorderEvent) -> Option<BorderEdit> + Send + Sync>;

#[derive(Clone, Copy)]
pub(super) struct Transition {
    start: i64,
    from: f64,
    target: f64,
    ticks: i64,
}

impl Transition {
    pub(super) fn new(start: i64, state: BorderState) -> Option<Self> {
        (state.lerp_time > 0 && state.size != state.lerp_target).then_some(Self {
            start,
            from: state.size,
            target: state.lerp_target,
            ticks: state.lerp_time,
        })
    }
}

impl Live {
    pub(in crate::play) fn bind(
        self: &Arc<Self>,
        primary: &World,
        local: &World,
        events: Option<BorderEvents>,
    ) -> io::Result<()> {
        let clock = local
            .time
            .as_ref()
            .ok_or_else(|| io::Error::other("Missing level clock"))?;
        let listen = events.is_some();
        self.binding
            .set(Binding {
                owner: Arc::downgrade(&primary.live),
                clock: clock.access(primary),
                dimension: local.dimension(),
                events,
            })
            .map_err(|_| io::Error::other("World border already bound"))?;
        if listen {
            let border = Arc::downgrade(self);
            primary
                .live
                .schedule_global(1, Some(1), move |_, _| {
                    if let Some(border) = border.upgrade() {
                        border.finish_move();
                    }
                })
                .map_err(io::Error::other)?;
        }
        Ok(())
    }

    fn finish_move(&self) {
        let Some(pending) = self.journal.read().unwrap().transition else {
            return;
        };
        let Some(binding) = self.binding.get() else {
            return;
        };
        let Some(now) = binding.clock.game_time() else {
            return;
        };
        if now.wrapping_sub(pending.start) < pending.ticks.max(1) {
            return;
        }
        // Moves are replaced only by the global owner. Remove the completed
        // move first so a listener can immediately start another one.
        self.journal.write().unwrap().transition = None;
        if let Some(notify) = &binding.events {
            notify(
                binding.dimension,
                BorderEvent::Finished {
                    from: pending.from,
                    target: pending.target,
                    ticks: pending.ticks,
                },
            );
        }
    }

    pub(in crate::play) fn apply_command(&self, tick: i64, before: BorderState, next: BorderState) {
        let change = if [next.center_x, next.center_z] != [before.center_x, before.center_z] {
            BorderEdit::Center([next.center_x, next.center_z])
        } else if next.damage_per_block != before.damage_per_block {
            BorderEdit::Damage(next.damage_per_block)
        } else if next.safe_zone != before.safe_zone {
            BorderEdit::Buffer(next.safe_zone)
        } else if next.warning_blocks != before.warning_blocks {
            BorderEdit::WarningDistance(next.warning_blocks)
        } else if next.warning_time != before.warning_time {
            BorderEdit::WarningTime(next.warning_time)
        } else {
            BorderEdit::Bounds {
                from: before.size,
                target: next.lerp_target,
                ticks: next.lerp_time,
                timed: next.lerp_time > 0,
            }
        };
        let mut approved = change;
        if let Some(binding) = self.binding.get()
            && let Some(notify) = &binding.events
        {
            match change {
                BorderEdit::Center(new) => {
                    let ask = BorderEvent::Center {
                        old: [before.center_x, before.center_z],
                        new,
                    };
                    let Some(edit @ BorderEdit::Center(_)) = notify(binding.dimension, ask) else {
                        return;
                    };
                    approved = edit;
                }
                BorderEdit::Bounds {
                    from,
                    target,
                    ticks,
                    ..
                } => {
                    let ask = BorderEvent::Bounds {
                        from,
                        target,
                        ticks,
                    };
                    let Some(BorderEdit::Bounds {
                        target,
                        ticks,
                        timed,
                        ..
                    }) = notify(binding.dimension, ask)
                    else {
                        return;
                    };
                    approved = BorderEdit::Bounds {
                        from,
                        target,
                        ticks,
                        timed,
                    };
                }
                _ => {}
            }
        }
        self.commit(tick, approved);
    }

    fn commit(&self, tick: i64, change: BorderEdit) -> bool {
        match change {
            BorderEdit::Center([x, z])
                if x.abs() <= WorldBorder::MAX_CENTER_COORDINATE
                    && z.abs() <= WorldBorder::MAX_CENTER_COORDINATE =>
            {
                self.edit(tick, |state| (state.center_x, state.center_z) = (x, z));
            }
            BorderEdit::Bounds {
                from,
                target,
                ticks,
                timed,
            } if from.is_finite()
                && from >= 0.
                && (1.0..=WorldBorder::MAX_SIZE).contains(&target)
                && ticks >= 0
                && (timed || ticks == 0) =>
            {
                let moving = timed && from != target;
                self.edit(tick, |state| {
                    state.size = if moving && ticks > 0 { from } else { target };
                    state.lerp_target = target;
                    state.lerp_time = if moving { ticks } else { 0 };
                });
                if moving && ticks == 0 {
                    // A timed move reduced to zero by a listener finishes
                    // on the next extent update, unlike setSize.
                    self.journal.write().unwrap().transition = Some(Transition {
                        start: tick,
                        from,
                        target,
                        ticks,
                    });
                } else if !moving {
                    self.journal.write().unwrap().transition = None;
                }
            }
            BorderEdit::Damage(n) if n.is_finite() => {
                self.edit(tick, |state| state.damage_per_block = n)
            }
            BorderEdit::Buffer(n) if n.is_finite() => self.edit(tick, |state| state.safe_zone = n),
            BorderEdit::WarningTime(n) if n >= 0 => self.edit(tick, |state| state.warning_time = n),
            BorderEdit::WarningDistance(n) => self.edit(tick, |state| state.warning_blocks = n),
            _ => return false,
        }
        true
    }
}

impl WorldAccess {
    pub fn world_border(&self) -> Option<(BorderState, i32)> {
        let border = self.border.upgrade()?;
        let tick = border.binding.get()?.clock.game_time()?;
        Some((border.at(tick), border.limit))
    }

    /// The host has already delivered the same editable event as commands.
    pub fn apply_border(&self, edit: BorderEdit) -> bool {
        let Some(border) = self.border.upgrade() else {
            return false;
        };
        let Some(binding) = border.binding.get() else {
            return false;
        };
        let Some(owner) = binding.owner.upgrade() else {
            return false;
        };
        owner.owns_global()
            && !owner.is_stopped()
            && binding
                .clock
                .game_time()
                .is_some_and(|tick| border.commit(tick, edit))
    }
}
