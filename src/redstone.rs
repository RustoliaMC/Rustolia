//! Canvas SignalGetter and the default wire evaluator. Signal suppression
//! during the direct input pass is local to a read, never shared by owners.
use crate::registry::{BlockState, RegistrySnapshot};

pub(crate) mod bell;
pub(crate) mod chain;
pub(crate) mod comparator;
pub(crate) mod door;
#[cfg(test)]
mod door_comparison;
pub(crate) mod fence;
#[cfg(test)]
mod fence_comparison;
pub(crate) mod gate;
#[cfg(test)]
mod gate_comparison;
pub(crate) mod music;
mod network;
pub(crate) mod piston;
pub(crate) mod placement;
mod plate;
pub(crate) use plate::Plate;
pub(crate) mod rail;
pub(crate) mod repeater;
pub(crate) mod sulfur;
#[cfg(test)]
mod tests;
pub(crate) mod torch;
pub(crate) mod trapdoor;
#[cfg(test)]
mod trapdoor_comparison;
pub(crate) mod tripwire;
pub(crate) mod wall;

pub(crate) fn mushroom(name: &str) -> bool {
    matches!(
        name,
        "minecraft:red_mushroom_block"
            | "minecraft:brown_mushroom_block"
            | "minecraft:mushroom_stem"
    )
}

pub(crate) fn mushroom_shape(
    name: &str,
    mut same: impl FnMut(usize) -> bool,
) -> crate::chunk::BlockState {
    let mut state = crate::chunk::BlockState::new(name);
    for (side, key) in NAMES.into_iter().enumerate() {
        state = state.with_property(key, boolean(!same(side)));
    }
    state
}

pub(crate) type Pos = [i32; 3];
pub(crate) const DIRECTIONS: [Pos; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];
const NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
const DUST: &str = "minecraft:redstone_wire";
const LEVELS: [&str; 16] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];

pub(crate) fn offset(at: Pos, direction: usize) -> Pos {
    std::array::from_fn(|i| at[i] + DIRECTIONS[direction][i])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Lever,
    Torch,
    Repeater,
    Comparator,
    Observer,
    Trapdoor,
    Door,
    Gate,
    Bell,
    Note,
    Skull,
    Daylight,
    Hopper,
    WoodenShelf,
    Dispenser,
    Crafter,
    Piston,
    Head,
    Lectern,
    TrappedChest,
    Jukebox,
    Button(u8),
    Plate(Plate),
    Rail,
    Tripwire,
    Hook,
    Wire,
    Block,
    Target,
    Sensor,
    LightningRod,
    Lamp,
    Bulb,
    Other,
}

pub(crate) fn kind(name: &str) -> Kind {
    match name {
        piston::NORMAL | piston::STICKY => Kind::Piston,
        piston::HEAD => Kind::Head,
        "minecraft:lever" => Kind::Lever,
        "minecraft:bell" => Kind::Bell,
        music::NOTE => Kind::Note,
        crate::chunk::DAYLIGHT => Kind::Daylight,
        "minecraft:skeleton_skull"
        | "minecraft:skeleton_wall_skull"
        | "minecraft:wither_skeleton_skull"
        | "minecraft:wither_skeleton_wall_skull"
        | "minecraft:zombie_head"
        | "minecraft:zombie_wall_head"
        | "minecraft:player_head"
        | "minecraft:player_wall_head"
        | "minecraft:creeper_head"
        | "minecraft:creeper_wall_head"
        | "minecraft:dragon_head"
        | "minecraft:dragon_wall_head"
        | "minecraft:piglin_head"
        | "minecraft:piglin_wall_head" => Kind::Skull,
        "minecraft:redstone_torch" | "minecraft:redstone_wall_torch" => Kind::Torch,
        "minecraft:stone_button" | "minecraft:polished_blackstone_button" => Kind::Button(20),
        DUST => Kind::Wire,
        "minecraft:repeater" => Kind::Repeater,
        "minecraft:comparator" => Kind::Comparator,
        "minecraft:observer" => Kind::Observer,
        crate::chunk::hopper::HOPPER => Kind::Hopper,
        name if crate::chunk::WoodenShelf::named(name) => Kind::WoodenShelf,
        "minecraft:dropper" | "minecraft:dispenser" => Kind::Dispenser,
        crate::chunk::CRAFTER => Kind::Crafter,
        crate::chunk::LECTERN => Kind::Lectern,
        "minecraft:trapped_chest" => Kind::TrappedChest,
        crate::chunk::JUKEBOX => Kind::Jukebox,
        n if n.ends_with("_trapdoor") => Kind::Trapdoor,
        n if n.ends_with("_door") && n.starts_with("minecraft:") => Kind::Door,
        n if n.ends_with("_fence_gate") && n.starts_with("minecraft:") => Kind::Gate,
        "minecraft:redstone_block" => Kind::Block,
        "minecraft:target" => Kind::Target,
        "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor" => Kind::Sensor,
        "minecraft:lightning_rod"
        | "minecraft:exposed_lightning_rod"
        | "minecraft:weathered_lightning_rod"
        | "minecraft:oxidized_lightning_rod"
        | "minecraft:waxed_lightning_rod"
        | "minecraft:waxed_exposed_lightning_rod"
        | "minecraft:waxed_weathered_lightning_rod"
        | "minecraft:waxed_oxidized_lightning_rod" => Kind::LightningRod,
        "minecraft:redstone_lamp" => Kind::Lamp,
        n if rail::rail(n) => Kind::Rail,
        tripwire::WIRE => Kind::Tripwire,
        tripwire::HOOK => Kind::Hook,
        n if n.starts_with("minecraft:") && n.ends_with("_pressure_plate") => {
            Kind::Plate(Plate::for_block(n))
        }
        n if n.ends_with("_button") => Kind::Button(30),
        n if n.ends_with("copper_bulb") => Kind::Bulb,
        _ => Kind::Other,
    }
}

fn prop<'a>(state: &'a BlockState, name: &str) -> &'a str {
    state
        .pairs()
        .find(|(key, _)| *key == name)
        .map_or("", |(_, v)| v)
}

pub(crate) fn direction(state: &BlockState) -> usize {
    match prop(state, "face") {
        "floor" => 1,
        "ceiling" => 0,
        _ => NAMES
            .iter()
            .position(|&n| n == prop(state, "facing"))
            .unwrap_or(2),
    }
}

pub(crate) fn powered(state: &BlockState) -> bool {
    prop(state, "powered") == "true"
}

/// TargetBlock projects to the hit face and measures distance from the
/// center by the farther of its two coordinates. Java's frac uses floor.
pub(crate) fn target_strength(face: usize, location: [f64; 3]) -> u8 {
    let [x, y, z] = location.map(|v| (v - v.floor() - 0.5).abs());
    let distance = match face {
        0 | 1 => x.max(z),
        2 | 3 => x.max(y),
        _ => y.max(z),
    };
    (15. * ((0.5 - distance) / 0.5).clamp(0., 1.))
        .ceil()
        .max(1.) as u8
}

fn number(state: &BlockState) -> u8 {
    prop(state, "power").parse().unwrap_or(0)
}

fn boolean(flag: bool) -> &'static str {
    if flag { "true" } else { "false" }
}

fn change(registry: &RegistrySnapshot, state: &BlockState, key: &str, value: &str) -> u32 {
    let properties: Vec<_> = state
        .pairs()
        .map(|(k, v)| (k, if k == key { value } else { v }))
        .collect();
    registry
        .block_state_id(&state.name, &properties)
        .expect("known block properties")
}

pub(crate) fn with_light(registry: &RegistrySnapshot, state: &BlockState, lit: bool) -> u32 {
    change(registry, state, "lit", boolean(lit))
}

/// The second result is the delay of a scheduled block tick. A second
/// click on a pressed button consumes the action without extending it.
pub(crate) fn press(registry: &RegistrySnapshot, id: u32) -> (u32, u8) {
    let state = registry.block_state(id).unwrap();
    let delay = match kind(&state.name) {
        Kind::Lever => 0,
        Kind::Button(ticks) if !powered(state) => ticks,
        _ => return (id, 0),
    };
    (
        change(registry, state, "powered", boolean(!powered(state))),
        delay,
    )
}

pub(crate) fn receiver(
    registry: &RegistrySnapshot,
    id: u32,
    has_signal: bool,
    tick: bool,
) -> (u32, u8) {
    let state = registry.block_state(id).unwrap();
    let lit = prop(state, "lit") == "true";
    match kind(&state.name) {
        Kind::Hopper if !tick && prop(state, "enabled") == boolean(has_signal) => {
            return (change(registry, state, "enabled", boolean(!has_signal)), 0);
        }
        Kind::Lamp if lit != has_signal => {
            if lit && !tick {
                return (id, 4);
            }
            if lit || !tick {
                return (with_light(registry, state, has_signal), 0);
            }
        }
        Kind::Bulb if !tick && powered(state) != has_signal => {
            let props = [
                ("lit", boolean(lit ^ has_signal)),
                ("powered", boolean(has_signal)),
            ];
            return (registry.block_state_id(&state.name, &props).unwrap(), 0);
        }
        Kind::Button(_) if tick && powered(state) => {
            return (change(registry, state, "powered", "false"), 0);
        }
        _ => {}
    }
    (id, 0)
}

/// A block entity has a single output. Frames instead depend on which
/// side of the cell the comparator is looking at.
pub(crate) trait Analog {
    fn block(&self, pos: Pos) -> Option<u8>;
    // The comparator reads a record even after its song has stopped.
    fn playing(&self, _pos: Pos) -> Option<bool> {
        Some(false)
    }
    // Opener power is independent of a chest's comparator inventory signal.
    fn openers(&self, _pos: Pos) -> u8 {
        0
    }
    fn frame(&self, _pos: Pos, _face: usize) -> Option<u8> {
        None
    }
}

impl<F: Fn(Pos) -> Option<u8>> Analog for F {
    fn block(&self, pos: Pos) -> Option<u8> {
        self(pos)
    }
}

pub(crate) struct AnalogInputs<'a> {
    pub block: &'a dyn Fn(Pos) -> Option<u8>,
    pub frame: &'a dyn Fn(Pos, usize) -> Option<u8>,
    pub openers: &'a dyn Fn(Pos) -> u8,
    pub playing: &'a dyn Fn(Pos) -> Option<bool>,
}

impl Analog for AnalogInputs<'_> {
    fn block(&self, pos: Pos) -> Option<u8> {
        (self.block)(pos)
    }

    fn frame(&self, pos: Pos, face: usize) -> Option<u8> {
        (self.frame)(pos, face)
    }
    fn playing(&self, pos: Pos) -> Option<bool> {
        (self.playing)(pos)
    }
    fn openers(&self, pos: Pos) -> u8 {
        (self.openers)(pos)
    }
}

pub(crate) struct Signals<'a> {
    pub registry: &'a RegistrySnapshot,
    pub read: &'a dyn Fn(Pos) -> Option<u32>,
    pub analog: &'a dyn Analog,
    pub disabled: bool,
}

impl Signals<'_> {
    fn state(&self, pos: Pos) -> Option<&BlockState> {
        self.registry.block_state((self.read)(pos)?)
    }

    fn conductor(&self, pos: Pos) -> bool {
        (self.read)(pos)
            .and_then(|id| self.registry.block_metadata(id))
            .is_some_and(|s| s.redstone_conductor)
    }

    fn sturdy(&self, pos: Pos, face: usize) -> bool {
        (self.read)(pos)
            .and_then(|id| self.registry.block_metadata(id))
            .is_some_and(|s| s.sturdy_faces & (1 << face) != 0)
    }

    fn supports_wire(&self, pos: Pos) -> bool {
        self.sturdy(pos, 1)
            || self
                .state(pos)
                .is_some_and(|s| s.name == "minecraft:hopper")
    }

    fn supports_top(&self, id: u32, center: bool) -> Option<bool> {
        let meta = self.registry.block_metadata(id)?;
        let name = &self.registry.block_state(id)?.name;
        Some(top_support(name, meta.rigid_support_faces, meta.center_support_faces, center))
    }

    pub fn supported(&self, pos: Pos, state: &BlockState) -> Option<bool> {
        let face = match kind(&state.name) {
            Kind::Wire | Kind::Repeater | Kind::Comparator | Kind::Plate(_) | Kind::Rail => 1,
            Kind::Lever | Kind::Button(_) | Kind::Hook => direction(state),
            Kind::Torch => torch::facing(state),
            Kind::Bell => return bell::supported(self, pos, state),
            Kind::Door if door::upper(state) => {
                return Some(self.state(offset(pos, 0))?.name == state.name);
            }
            Kind::Door => 1,
            _ => return Some(true),
        };
        let base = offset(pos, face ^ 1);
        let id = (self.read)(base)?;
        Some(if state.name == "minecraft:redstone_torch" {
            self.registry.block_metadata(id)?.center_support_faces & (1 << 1) != 0
        } else if matches!(
            kind(&state.name),
            Kind::Repeater | Kind::Comparator | Kind::Rail
        ) {
            self.supports_top(id, false)?
        } else if matches!(kind(&state.name), Kind::Plate(_)) {
            self.supports_top(id, true)?
        } else if state.name == DUST {
            self.supports_wire(base)
        } else {
            self.sturdy(base, face)
        })
    }

    fn wire(&self, pos: Pos) -> Option<&BlockState> {
        self.state(pos).filter(|s| s.name == DUST)
    }

    fn connections(&self, pos: Pos, dot: bool) -> [&'static str; 4] {
        let up = !self.conductor(offset(pos, 1));
        let mut sides = ["none"; 4];
        for (index, side) in sides.iter_mut().enumerate() {
            let d = index + 2;
            let next = offset(pos, d);
            let Some(id) = (self.read)(next) else {
                continue;
            };
            let state = self.registry.block_state(id).unwrap();
            if up
                && (self.supports_wire(next) || state.name.ends_with("_trapdoor"))
                && self.wire(offset(next, 1)).is_some()
            {
                *side = if self.sturdy(next, d ^ 1) {
                    "up"
                } else {
                    "side"
                };
                continue;
            }
            let source = match state.name.as_str() {
                DUST => true,
                "minecraft:repeater" => repeater::connects(state, d),
                "minecraft:observer" => direction(state) == d,
                _ => self.registry.block_metadata(id).unwrap().signal_source,
            };
            if source || (!self.conductor(next) && self.wire(offset(next, 0)).is_some()) {
                *side = "side";
            }
        }
        let ns = sides[0] != "none" || sides[1] != "none";
        let ew = sides[2] != "none" || sides[3] != "none";
        if dot && !ns && !ew {
            return sides;
        }
        for (i, side) in sides.iter_mut().enumerate() {
            if *side == "none" && if i < 2 { !ew } else { !ns } {
                *side = "side";
            }
        }
        sides
    }

    /// Recalculate an existing shape, or request dot/cross on right click.
    #[cfg(test)]
    pub fn dust(&self, pos: Pos, id: u32, toggle: bool, placement: bool) -> u32 {
        let shape = self.shape(pos, id, toggle, placement);
        change(
            self.registry,
            self.registry.block_state(shape).unwrap(),
            "power",
            LEVELS[self.target(pos) as usize],
        )
    }

    pub fn shape(&self, pos: Pos, id: u32, toggle: bool, placement: bool) -> u32 {
        let state = self.registry.block_state(id).unwrap();
        let degree = NAMES[2..]
            .iter()
            .filter(|k| prop(state, k) != "none")
            .count();
        if toggle && !matches!(degree, 0 | 4) {
            return id;
        }
        let dot = !placement && if toggle { degree == 4 } else { degree == 0 };
        let [north, south, west, east] = self.connections(pos, dot);
        let power = number(state);
        self.registry
            .block_state_id(
                DUST,
                &[
                    ("north", north),
                    ("south", south),
                    ("west", west),
                    ("east", east),
                    ("power", LEVELS[power as usize]),
                ],
            )
            .unwrap()
    }

    fn output(&self, pos: Pos, d: usize, direct: bool, wires: bool) -> u8 {
        let Some(state) = self.state(pos) else {
            return 0;
        };
        match kind(&state.name) {
            Kind::Block if !direct => 15,
            Kind::Target | Kind::Daylight if !direct => number(state),
            Kind::Sensor
                if (!direct || d == 1)
                    && (state.name != "minecraft:calibrated_sculk_sensor"
                        || d != direction(state)) =>
            {
                number(state)
            }
            // A lectern emits weak power on every side. Direction.UP is a
            // query from the block below, the only strongly powered side.
            Kind::Lectern if powered(state) && (!direct || d == 1) => 15,
            Kind::Rail if state.name == rail::DETECTOR && powered(state) && (!direct || d == 1) => {
                15
            }
            Kind::Plate(plate) if !direct || d == 1 => plate.current(state),
            Kind::TrappedChest if !direct || d == 1 => self.analog.openers(pos),
            Kind::Jukebox if !direct && prop(state, "has_record") == "true" => {
                15 * u8::from(self.analog.playing(pos).unwrap_or(false))
            }
            Kind::Repeater | Kind::Observer if powered(state) && direction(state) == d => 15,
            Kind::Comparator if powered(state) && direction(state) == d => {
                self.analog.block(pos).unwrap_or(0)
            }
            Kind::Torch => torch::output(state, d, direct),
            Kind::Lever | Kind::Button(_) | Kind::LightningRod | Kind::Hook
                if powered(state) && (!direct || direction(state) == d) =>
            {
                15
            }
            Kind::Wire if wires && d != 0 => {
                let power = number(state);
                if power == 0 || d == 1 {
                    return power;
                }
                let dot = NAMES[2..].iter().all(|n| prop(state, n) == "none");
                if self.connections(pos, dot)[(d ^ 1) - 2] == "none" {
                    0
                } else {
                    power
                }
            }
            _ => 0,
        }
    }

    fn direct_to(&self, at: Pos, wires: bool) -> u8 {
        if self.disabled {
            return 0;
        }
        let mut best = 0;
        for d in 0..6 {
            best = best.max(self.output(offset(at, d), d, true, wires));
            if best == 15 {
                break;
            }
        }
        best
    }

    fn signal(&self, at: Pos, d: usize, wires: bool) -> u8 {
        if self.disabled {
            return 0;
        }
        let out = self.output(at, d, false, wires);
        if out < 15 && self.conductor(at) {
            out.max(self.direct_to(at, wires))
        } else {
            out
        }
    }

    pub(crate) fn calibration(&self, at: Pos, state: &BlockState) -> Option<u8> {
        let back = direction(state) ^ 1;
        self.checked(|s| s.signal(offset(at, back), back, true))
    }

    pub fn best(&self, at: Pos, wires: bool) -> u8 {
        if self.disabled {
            return 0;
        }
        let mut best = 0;
        for d in 0..6 {
            best = best.max(self.signal(offset(at, d), d, wires));
            if best == 15 {
                break;
            }
        }
        best
    }

    fn target(&self, at: Pos) -> u8 {
        let power = self.best(at, false);
        if power == 15 {
            return power;
        }
        let mut incoming = 0;
        let up = !self.conductor(offset(at, 1));
        for d in 2..6 {
            let adjacent = offset(at, d);
            let solid = self.conductor(adjacent);
            incoming = incoming.max(self.wire(adjacent).map_or(0, number));
            if !solid || up {
                incoming = incoming.max(
                    self.wire(offset(adjacent, usize::from(solid)))
                        .map_or(0, number),
                );
            }
        }
        power.max(incoming.saturating_sub(1))
    }
}

// The cauldron collision rim does not provide a placement face.
fn top_support(name: &str, rigid: u8, center: u8, allow_center: bool) -> bool {
    !matches!(
        name,
        "minecraft:cauldron" | "minecraft:water_cauldron"
            | "minecraft:powder_snow_cauldron" | "minecraft:lava_cauldron"
    ) && (rigid & 2 != 0 || allow_center && center & 2 != 0)
}

#[test]
fn cauldron_rims_reject_both_rigid_and_pressure_plate_support() {
    for name in [
        "minecraft:cauldron", "minecraft:water_cauldron",
        "minecraft:powder_snow_cauldron", "minecraft:lava_cauldron",
    ] {
        assert!(!top_support(name, 2, 2, false));
        assert!(!top_support(name, 2, 2, true));
    }
    assert!(top_support("minecraft:stone", 2, 2, false));
    assert!(top_support("minecraft:oak_fence", 0, 2, true));
    assert!(!top_support("minecraft:oak_fence", 0, 2, false));
}

#[test]
fn cauldron_placement_checks_cover_diodes_rails_and_plates() -> std::io::Result<()> {
    let registry = RegistrySnapshot::load(crate::assets_path::resolve(crate::registry::VANILLA_SNAPSHOT))?;
    for (base, expected) in [("minecraft:stone", true), ("minecraft:water_cauldron", false)] {
        let id = registry.default_block_state(base).unwrap();
        let signals = Signals {
            registry: &registry,
            read: &|p| (p == [0, 63, 0]).then_some(id),
            analog: &|_: Pos| Some(0u8),
            disabled: false,
        };
        for name in [
            "minecraft:repeater", "minecraft:comparator", "minecraft:rail",
            "minecraft:powered_rail", "minecraft:stone_pressure_plate",
            "minecraft:light_weighted_pressure_plate",
        ] {
            let state = registry.block_state(registry.default_block_state(name).unwrap()).unwrap();
            assert_eq!(signals.supported([0, 64, 0], state), Some(expected), "{name}");
        }
    }
    Ok(())
}
