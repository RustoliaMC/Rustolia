//! Compile the reachable vanilla graph from serialized Java registry codecs.
//! Reject unsupported operators instead of falling back to another density.
use super::*;
use crate::climate::{Knot, Spline};
use crate::noise::{NormalNoise, Normalization};
use flate2::Crc;
use graph::{Id, Node};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const MAX_BYTES: usize = 1024 * 1024;
const MAX_DEPTH: usize = 64;

pub(super) fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

pub(super) fn int(v: &Value) -> io::Result<i32> {
    v.as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| invalid("expected integer"))
}

fn double(v: &Value) -> io::Result<f64> {
    v.as_f64()
        .filter(|n| n.abs() <= 1_000_000.)
        .ok_or_else(|| invalid("invalid terrain number"))
}

pub(super) fn anchor(v: &Value, settings: TerrainSettings) -> io::Result<i32> {
    let input = |v: &Value| {
        let n = int(v)?;
        if !(-4096..=4096).contains(&n) {
            return Err(invalid("invalid vertical anchor"));
        }
        Ok(n)
    };
    if let Some(n) = v.get("absolute") {
        return input(n);
    }
    if let Some(n) = v.get("above_bottom") {
        return Ok(settings.min_y + input(n)?);
    }
    if let Some(n) = v.get("below_top") {
        return Ok(settings.min_y + settings.height as i32 - 1 - input(n)?);
    }
    Err(invalid("unsupported vertical anchor"))
}

pub(super) fn float(v: &Value) -> io::Result<f32> {
    Ok(double(v)? as f32)
}

pub(super) fn list(v: &Value) -> io::Result<&[Value]> {
    v.as_array()
        .map(Vec::as_slice)
        .filter(|a| a.len() <= 128)
        .ok_or_else(|| invalid("invalid terrain list"))
}

pub(super) fn text(v: &Value) -> io::Result<&str> {
    v.as_str()
        .filter(|s| s.starts_with("minecraft:") && s.len() <= 256)
        .ok_or_else(|| invalid("invalid vanilla terrain identifier"))
}

pub(super) fn normal(v: &Value) -> io::Result<NormalNoise> {
    let count = v.get("octave_count").map(int).transpose()?.unwrap_or(1);
    if !(1..=32).contains(&count) || v.get("normalization").is_some() {
        return Err(invalid("unsupported vanilla octave parameters"));
    }
    let modifiers = if let Some(a) = v.get("amplitude_modifiers") {
        let values = list(a)?;
        if values.len() != count as usize {
            return Err(invalid("inconsistent octave count"));
        }
        values.iter().map(double).collect::<io::Result<Vec<_>>>()?
    } else {
        vec![1.; count as usize]
    };
    NormalNoise::new(
        int(&v["base_octave"])?,
        double(&v["base_amplitude"])?,
        &modifiers,
        Normalization::Enabled,
    )
    .map_err(|e| invalid(e.to_string()))
}

struct Builder<'a> {
    root: &'a Value,
    names: HashMap<&'a str, Option<Id>>,
    program: Program,
}

impl<'a> Builder<'a> {
    fn compile(root: &'a Value, name: &str) -> io::Result<Arc<Program>> {
        let settings = &root["settings"][name];
        let nether = name == "minecraft:nether";
        let end = name == "minecraft:end";
        let legacy = nether || end;
        let (min_y, height, sea_level, block, fluid) = if nether {
            (0, 128, 32, "minecraft:netherrack", "minecraft:lava")
        } else if end {
            (0, 128, 0, "minecraft:end_stone", "minecraft:air")
        } else {
            (-64, 384, 63, "minecraft:stone", "minecraft:water")
        };
        if settings["noise"]["min_y"] != min_y
            || settings["noise"]["height"] != height
            || settings["sea_level"] != sea_level
            || settings["legacy_random_source"] != legacy
            || settings["default_block"] != block
            || settings["default_fluid"] != fluid
        {
            return Err(invalid(format!("unsupported terrain settings {name}")));
        }
        let mut builder = Self {
            root,
            names: HashMap::new(),
            program: Program {
                settings: TerrainSettings {
                    min_y,
                    height,
                    sea_level,
                },
                nodes: vec![],
                info: vec![],
                noises: vec![],
                blended: vec![],
                density: 0,
                surface: 0,
                aquifer: None,
                ore_start: 0,
                ores: None,
            },
        };
        let router = &settings["noise_router"];
        builder.program.density = builder.expr(&router["final_density"], 0)?;
        builder.program.surface = builder.expr(&router["chunk_surface_level"], 0)?;
        if !legacy {
            let config = &settings["aquifers"];
            builder.program.aquifer = Some(aquifer::Config {
                barrier: builder.expr(&config["barrier"], 0)?,
                flooded: builder.expr(&config["fluid_level_floodedness"], 0)?,
                spread: builder.expr(&config["fluid_level_spread"], 0)?,
                lava: builder.expr(&config["lava"], 0)?,
                exclusion: builder.expr(&config["exclusion"], 0)?,
                surface: builder.expr(&config["surface_level"], 0)?,
            });
        }
        builder.program.ore_start = builder.program.nodes.len();
        if !legacy && root.get("rules").is_some() {
            let mut ore = |name: &str| {
                let v = &root["rules"][name];
                Ok::<_, io::Error>([
                    builder.expr(&v["density"], 0)?,
                    builder.expr(&v["richness"], 0)?,
                    builder.expr(&v["filler_gap"], 0)?,
                ])
            };
            builder.program.ores = Some([
                ore("minecraft:overworld/copper_ore_vein")?,
                ore("minecraft:overworld/iron_ore_vein")?,
            ]);
        }
        Ok(Arc::new(builder.program))
    }

    fn noise(&mut self, v: &Value) -> io::Result<usize> {
        let name = text(&v["noise"])?;
        let noises = &mut self.program.noises;
        if let Some(id) = noises.iter().position(|(n, _)| n == name) {
            return Ok(id);
        }
        if noises.len() >= 128 {
            return Err(invalid("too many named noises"));
        }
        noises.push((name.to_owned(), normal(&self.root["noises"][name])?));
        Ok(noises.len() - 1)
    }

    fn spline(&mut self, v: &'a Value, depth: usize) -> io::Result<Spline> {
        if depth > MAX_DEPTH {
            return Err(invalid("too many nested spline coordinates"));
        }
        if v.is_number() {
            return Ok(Spline::Constant(float(v)?));
        }
        let axis = self.expr(&v["coordinate"], depth + 1)?;
        let mut knots = Vec::new();
        for point in list(&v["points"])? {
            let location = float(&point["location"])?;
            if knots.last().is_some_and(|k: &Knot| k.location >= location) {
                return Err(invalid("terrain spline points not ordered"));
            }
            knots.push(Knot {
                location,
                derivative: float(&point["derivative"])?,
                value: self.spline(&point["value"], depth + 1)?,
            });
        }
        if knots.is_empty() {
            return Err(invalid("empty terrain spline"));
        }
        Ok(Spline::Curve { axis, knots })
    }

    fn expr(&mut self, v: &'a Value, depth: usize) -> io::Result<Id> {
        if depth > MAX_DEPTH || self.program.nodes.len() >= 2048 {
            return Err(invalid("oversized density graph"));
        }
        let depth = depth + 1;
        if v.is_string() {
            let name = text(v)?;
            if let Some(id) = self.names.get(name) {
                return id.ok_or_else(|| invalid("cyclic terrain reference"));
            }
            self.names.insert(name, None);
            let id = self.expr(&self.root["functions"][name], depth)?;
            self.names.insert(name, Some(id));
            return Ok(id);
        }
        let node = if v.is_number() {
            Node::Constant(float(v)?)
        } else {
            self.operation(v, depth)?
        };
        let id = self.program.nodes.len();
        let info = node
            .info(&self.program.info)
            .filter(|info| info.depth <= MAX_DEPTH)
            .ok_or_else(|| invalid("unsupported nested terrain graph"))?;
        self.program.info.push(info);
        self.program.nodes.push(node);
        Ok(id)
    }

    fn operation(&mut self, v: &'a Value, depth: usize) -> io::Result<Node> {
        let input = &v["input"];
        let op = &text(&v["type"])?["minecraft:".len()..];
        Ok(match op {
            "cache" | "blend_density" => {
                Node::Unary(self.expr(input, depth)?, std::convert::identity)
            }
            "end_outer_islands" if self.program.settings.sea_level == 0 => Node::OuterIslands,
            "distance_to_point"
                if v["metric"] == "euclidean" && v["point"] == serde_json::json!([0, 0, 0]) =>
            {
                Node::Distance
            }
            "slice" if v["axis"] == "y" && v["coordinate"] == 0 => {
                Node::Slice(self.expr(input, depth)?)
            }
            "blend_alpha" => Node::Constant(1.),
            "blend_offset" | "beardifier" => Node::Constant(0.),
            "abs" | "square" | "cube" | "negate" | "quarter_negative" | "half_negative"
            | "squeeze" => Node::Unary(
                self.expr(input, depth)?,
                match op {
                    "abs" => f32::abs,
                    "square" => |x| x * x,
                    "cube" => |x| x * x * x,
                    "negate" => |x| -x,
                    "quarter_negative" => |x| if x < 0. { x * 0.25 } else { x },
                    "half_negative" => |x| if x < 0. { x * 0.5 } else { x },
                    _ => |x| {
                        let x = x.clamp(-1., 1.);
                        x / 2. - x * x * x / 24.
                    },
                },
            ),
            "add" | "sub" | "mul" | "div" | "min" | "max" => Node::Binary(
                self.expr(&v["left"], depth)?,
                self.expr(&v["right"], depth)?,
                match op {
                    "add" => |x, y| x + y,
                    "sub" => |x, y| x - y,
                    "mul" => |x, y| x * y,
                    "div" => |x, y| x / y,
                    "min" => f32::min,
                    _ => f32::max,
                },
            ),
            "gradient" => {
                let (lo, hi) = (int(&v["from_coordinate"])?, int(&v["to_coordinate"])?);
                if v["axis"] != "y"
                    || lo >= hi
                    || lo < -4096
                    || hi > 4096
                    || v.get("tiling").is_some()
                {
                    return Err(invalid("unsupported terrain gradient"));
                }
                let start = float(&v["from_value"])?;
                Node::Gradient(
                    lo,
                    hi,
                    start,
                    (float(&v["to_value"])? - start) / (hi - lo) as f32,
                )
            }
            "clamp" => {
                let (lo, hi) = (float(&v["min"])?, float(&v["max"])?);
                if lo > hi {
                    return Err(invalid("reversed clamp bounds"));
                }
                Node::Clamp(self.expr(input, depth)?, lo, hi)
            }
            "lerp" => Node::Lerp(
                self.expr(&v["alpha"], depth)?,
                self.expr(&v["first"], depth)?,
                self.expr(&v["second"], depth)?,
            ),
            "range_choice" => Node::Range(
                self.expr(input, depth)?,
                float(&v["min_inclusive"])?,
                float(&v["max_exclusive"])?,
                self.expr(&v["when_in_range"], depth)?,
                self.expr(&v["when_out_of_range"], depth)?,
            ),
            "interval_select" => {
                let thresholds = list(&v["thresholds"])?
                    .iter()
                    .map(float)
                    .collect::<io::Result<Vec<_>>>()?;
                let options = list(&v["functions"])?;
                if options.len() != thresholds.len() + 1
                    || thresholds.windows(2).any(|w| w[0] >= w[1])
                {
                    return Err(invalid("invalid interval selection"));
                }
                let choices = options
                    .iter()
                    .map(|f| self.expr(f, depth))
                    .collect::<io::Result<Vec<_>>>()?;
                Node::Select(self.expr(input, depth)?, thresholds, choices)
            }
            "noise" => {
                let mut shifts = [None; 3];
                for (shift, name) in shifts.iter_mut().zip(["shift_x", "shift_y", "shift_z"]) {
                    *shift = v.get(name).map(|node| self.expr(node, depth)).transpose()?;
                }
                Node::Noise(
                    self.noise(v)?,
                    double(&v["xz_scale"])?,
                    double(&v["y_scale"])?,
                    shifts,
                )
            }
            "shift_a" | "shift_b" => Node::Shift(self.noise(v)?, op == "shift_b"),
            "old_blended_noise" => {
                let config = [
                    double(&v["xz_scale"])?,
                    double(&v["y_scale"])?,
                    double(&v["xz_factor"])?,
                    double(&v["y_factor"])?,
                    double(&v["smear_scale_multiplier"])?,
                ];
                if config
                    .iter()
                    .any(|&scale| !(0.001..=1000.).contains(&scale))
                    || !self.program.blended.is_empty()
                {
                    return Err(invalid("invalid blended noise"));
                }
                self.program.blended.push(config);
                Node::Blended(0)
            }
            "spline" => Node::Curve(self.spline(&v["spline"], depth)?),
            "interpolated" => {
                let (width, height) = (int(&v["cell_size_xz"])?, int(&v["cell_size_y"])?);
                if !matches!((width, height), (4, 8) | (8, 4) | (16, 1)) {
                    return Err(invalid("unsupported terrain interpolation grid"));
                }
                Node::Interpolate(self.expr(input, depth)?, width, height)
            }
            "find_top_surface" => {
                let lower = int(&v["lower_bound"])?;
                let height = int(&v["cell_height"])?;
                if lower != -64 || height != 8 {
                    return Err(invalid("invalid surface search bounds"));
                }
                Node::FindSurface(
                    self.expr(&v["density"], depth)?,
                    self.expr(&v["upper_bound"], depth)?,
                    lower,
                    height,
                )
            }
            _ => return Err(invalid(format!("unsupported terrain operator {op}"))),
        })
    }
}

pub(super) fn read_snapshot(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    read_bounded(path, MAX_BYTES)
}

pub(super) fn read_bounded(path: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn decode_snapshot(bytes: &[u8], magic: &[u8; 4]) -> io::Result<Value> {
    decode_snapshot_version(bytes, magic, 1)
}

pub(super) fn decode_snapshot_version(
    bytes: &[u8],
    magic: &[u8; 4],
    version: u32,
) -> io::Result<Value> {
    serde_json::from_slice(snapshot_payload(bytes, magic, version)?)
        .map_err(|e| invalid(e.to_string()))
}

pub(super) fn snapshot_payload<'a>(
    bytes: &'a [u8],
    magic: &[u8; 4],
    version: u32,
) -> io::Result<&'a [u8]> {
    bounded_payload(bytes, magic, version, MAX_BYTES)
}

pub(super) fn bounded_payload<'a>(
    bytes: &'a [u8],
    magic: &[u8; 4],
    version: u32,
    limit: usize,
) -> io::Result<&'a [u8]> {
    if !(20..=limit).contains(&bytes.len())
        || &bytes[..4] != magic
        || bytes[4..8] != version.to_be_bytes()
        || bytes[8..12] != 777u32.to_be_bytes()
        || bytes[12..16] != crate::chunk::DATA_VERSION.to_be_bytes()
    {
        return Err(invalid("incompatible vanilla worldgen snapshot"));
    }
    let (body, checksum) = bytes.split_last_chunk::<4>().unwrap();
    let mut crc = Crc::new();
    crc.update(body);
    if crc.sum() != u32::from_be_bytes(*checksum) {
        return Err(invalid("worldgen checksum mismatch"));
    }
    Ok(&body[16..])
}

impl Terrain {
    pub(crate) fn density_holders(path: &Path) -> io::Result<Value> {
        let mut root = decode_snapshot(&read_snapshot(path)?, b"RTRN")?;
        Ok(root
            .get_mut("functions")
            .ok_or_else(|| invalid("missing terrain functions"))?
            .take())
    }

    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_bytes(&read_snapshot(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        let root = decode_snapshot(bytes, b"RTRN")?;
        Ok(Self {
            programs: [
                Builder::compile(&root, "minecraft:nether")?,
                Builder::compile(&root, "minecraft:overworld")?,
                Builder::compile(&root, "minecraft:large_biomes")?,
                Builder::compile(&root, "minecraft:amplified")?,
                Builder::compile(&root, "minecraft:end")?,
            ],
            source: Arc::new(root),
        })
    }
}
