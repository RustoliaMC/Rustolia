use super::team::{Arg, Reply, argument_error, failure, string, translated};
use super::{World, time::Time};
use crate::commands::BorderCommand;
use crate::level::{BorderState, WorldBorder};

fn plain(value: String) -> Arg {
    Arg(string(&value), value)
}
fn seconds(ticks: i64) -> Arg {
    plain(format!("{:.2}", ticks as f64 / 20.))
}

fn apply(state: &mut BorderState, request: BorderCommand) -> Reply {
    use BorderCommand::*;
    let error = |key, text: &str| argument_error(key, vec![], text.to_owned());
    let (mut reply, result) = match request {
        Get => (
            translated(
                "commands.worldborder.get",
                "The world border is currently %s block(s) wide",
                [plain(format!("{:.0}", state.size))],
            ),
            (state.size + 0.5).floor() as i32,
        ),
        Center([x, z]) => {
            let (x, z) = (f64::from(x), f64::from(z));
            if state.center_x == x && state.center_z == z {
                return error(
                    "commands.worldborder.center.failed",
                    "Nothing changed. The world border is already centered there",
                );
            }
            if x.abs() > WorldBorder::MAX_CENTER_COORDINATE
                || z.abs() > WorldBorder::MAX_CENTER_COORDINATE
            {
                return argument_error("commands.worldborder.set.failed.far",
                    vec![crate::nbt::Tag::Double(WorldBorder::MAX_CENTER_COORDINATE.to_bits())],
                    "The world border cannot be centered further than 29999984 blocks from the origin".into());
            }
            state.center_x = x;
            state.center_z = z;
            (
                translated(
                    "commands.worldborder.center.success",
                    "Set the center of the world border to %s, %s",
                    [plain(format!("{x:.2}")), plain(format!("{z:.2}"))],
                ),
                0,
            )
        }
        Size {
            add,
            distance,
            ticks,
        } => {
            let target = if add { state.size + distance } else { distance };
            let duration = ticks.map_or(0, |n| {
                i64::from(n).saturating_add(if add { state.lerp_time } else { 0 })
            });
            if target == state.size {
                return error(
                    "commands.worldborder.set.failed.nochange",
                    "Nothing changed. The world border is already that size",
                );
            }
            if target < 1. {
                return error(
                    "commands.worldborder.set.failed.small",
                    "The world border cannot be smaller than 1 block wide",
                );
            }
            if target > WorldBorder::MAX_SIZE {
                return argument_error(
                    "commands.worldborder.set.failed.big",
                    vec![crate::nbt::Tag::Float(
                        (WorldBorder::MAX_SIZE as f32).to_bits(),
                    )],
                    "The world border cannot be bigger than 59999968 blocks wide".into(),
                );
            }
            let change = target - state.size;
            state.lerp_time = duration;
            state.lerp_target = target;
            let distance = plain(format!("{target:.1}"));
            let reply = if duration == 0 {
                state.size = target;
                translated(
                    "commands.worldborder.set.immediate",
                    "Set the world border to %s block(s) wide",
                    [distance],
                )
            } else if change > 0. {
                translated(
                    "commands.worldborder.set.grow",
                    "Growing the world border to %s block(s) wide over %s second(s)",
                    [distance, seconds(duration)],
                )
            } else {
                translated(
                    "commands.worldborder.set.shrink",
                    "Shrinking the world border to %s block(s) wide over %s second(s)",
                    [distance, seconds(duration)],
                )
            };
            (reply, change as i32)
        }
        Damage(n) => {
            if state.damage_per_block == f64::from(n) {
                return error(
                    "commands.worldborder.damage.amount.failed",
                    "Nothing changed. The world border damage is already that amount",
                );
            }
            state.damage_per_block = f64::from(n);
            (
                translated(
                    "commands.worldborder.damage.amount.success",
                    "Set the world border damage to %s per block each second",
                    [plain(format!("{n:.2}"))],
                ),
                n as i32,
            )
        }
        Buffer(n) => {
            if state.safe_zone == f64::from(n) {
                return error(
                    "commands.worldborder.damage.buffer.failed",
                    "Nothing changed. The world border damage buffer is already that distance",
                );
            }
            state.safe_zone = f64::from(n);
            (
                translated(
                    "commands.worldborder.damage.buffer.success",
                    "Set the world border damage buffer to %s block(s)",
                    [plain(format!("{n:.2}"))],
                ),
                n as i32,
            )
        }
        WarningDistance(n) => {
            if state.warning_blocks == n {
                return error(
                    "commands.worldborder.warning.distance.failed",
                    "Nothing changed. The world border warning is already that distance",
                );
            }
            state.warning_blocks = n;
            (
                translated(
                    "commands.worldborder.warning.distance.success",
                    "Set the world border warning to %s block(s)",
                    [Arg(crate::nbt::Tag::Int(n), n.to_string())],
                ),
                n,
            )
        }
        WarningTime(n) => {
            if state.warning_time == n {
                return error(
                    "commands.worldborder.warning.time.failed",
                    "Nothing changed. The world border warning is already that amount of time",
                );
            }
            state.warning_time = n;
            (
                translated(
                    "commands.worldborder.warning.time.success",
                    "Set the world border warning to %s second(s)",
                    [seconds(i64::from(n))],
                ),
                n,
            )
        }
    };
    reply.value = result;
    reply
}

pub(in crate::play) fn execute(
    world: &World,
    time: &Time,
    owner: &World,
    request: BorderCommand,
) -> Reply {
    if world.live.on_tick_owner() {
        return failure("Cannot wait for a global command on a tick owner");
    }
    let border = world.border.clone();
    time.on_global(owner, move |clock| {
        let tick = clock.game_time();
        let before = border.at(tick);
        let mut proposal = before;
        let reply = apply(&mut proposal, request);
        if before != proposal {
            // WorldBorderCommand reports the original request even if a
            // listener vetoes or changes the resulting extent.
            border.apply_command(tick, before, proposal);
        }
        Ok(reply)
    })
    .unwrap_or_else(|e| failure(e.to_string()))
}
