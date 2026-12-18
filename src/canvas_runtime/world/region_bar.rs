//! Region-owned resource bar formatting, cadence, and player display dispatch.

use crate::chat::{Component, ComponentContents, TextColor};
use crate::config::RegionBars;
use crate::paper_components_moonrise::adventure::MiniMessage;
use crate::player_data::{BarPlacement, RegionBar};
use crate::scheduler::RegionMetrics;
use crate::tick::TickRate;

pub const SPRINTING_COLOR: u32 = 0xff55ff;
pub const TPS_KEYS: &[&str] = &["tps", "mspt", "util", "players"];
const REGION_TPS_KEYS: &[&str] = &["tps", "mspt", "util", "players", "chunks", "entities"];
pub const RAM_KEYS: &[&str] = &["used", "xmx", "percent"];
pub(crate) const UPDATE_INTERVAL_NS: i64 = 1_000_000_000;
const BYTES_PER_MIB: f64 = 1024.0 * 1024.0;

pub type BarFrame = (Component, f32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Static(Box<Component>),
    Dynamic(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatEntry {
    raw: String,
    segments: Vec<Segment>,
}

impl FormatEntry {
    pub fn compile(raw: Option<&str>, default: &str, keys: &[&str]) -> Self {
        let raw = effective_raw(raw);
        let normalized = if raw.is_empty() {
            default.to_owned()
        } else {
            keys.iter().fold(raw.to_owned(), |input, key| {
                input.replace(&format!("%{key}%"), &format!("<{key}>"))
            })
        };
        let tags: Vec<_> = keys.iter().map(|key| format!("<{key}>")).collect();
        let mut segments = Vec::new();
        let mut remaining = normalized.as_str();
        while !remaining.is_empty() {
            let hit = tags
                .iter()
                .enumerate()
                .filter_map(|(key, tag)| remaining.find(tag).map(|index| (index, key)))
                .min();
            let Some((index, key)) = hit else {
                segments.push(Segment::Static(Box::new(parse_static(remaining))));
                break;
            };
            if index != 0 {
                segments.push(Segment::Static(Box::new(parse_static(&remaining[..index]))));
            }
            segments.push(Segment::Dynamic(keys[key].to_owned()));
            remaining = &remaining[index + tags[key].len()..];
        }
        Self {
            raw: raw.to_owned(),
            segments,
        }
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn render(&self, values: &[(&str, Component)]) -> Component {
        let mut out = Component::empty();
        for segment in &self.segments {
            let component = match segment {
                Segment::Static(component) => component.as_ref(),
                Segment::Dynamic(key) => {
                    let Some((_, component)) =
                        values.iter().find(|(name, _)| *name == key.as_str())
                    else {
                        continue;
                    };
                    component
                }
            };
            if component.try_collapse_to_string() != Some("") {
                out.append(component.clone());
            }
        }
        out
    }
}

fn effective_raw(raw: Option<&str>) -> &str {
    raw.filter(|text| {
        !text.chars().all(|c| {
            matches!(c, '\t'..='\r' | '\u{1c}'..=' ' | '\u{1680}' | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
        })
    })
    .unwrap_or_default()
}

#[derive(Default)]
struct FormatCache(Option<FormatEntry>);

impl FormatCache {
    fn get(
        &mut self,
        raw: Option<&str>,
        default: impl FnOnce() -> String,
        keys: &[&str],
    ) -> &FormatEntry {
        let raw = effective_raw(raw);
        if self.0.as_ref().is_none_or(|entry| entry.raw() != raw) {
            let default = if raw.is_empty() {
                default()
            } else {
                String::new()
            };
            self.0 = Some(FormatEntry::compile(Some(raw), &default, keys));
        }
        self.0.as_ref().expect("initialized format")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Tps,
    Ram,
}

pub trait RegionBarDisplay {
    fn set_display(&mut self, component: &Component);
    fn set_progress(&mut self, progress: f32);
    fn tick(&mut self);
}

pub trait RegionBarHost {
    fn region_bar_config(&self) -> &RegionBars;

    /// Visits only players currently owned by this region, in local-player order.
    fn for_each_local_display(
        &mut self,
        kind: BarKind,
        update: &mut dyn FnMut(&mut dyn RegionBarDisplay),
    );
}

pub struct RegionResourceBar {
    next_tick: i64,
}

impl RegionResourceBar {
    pub fn new(now_ns: i64) -> Self {
        Self { next_tick: now_ns }
    }

    pub fn tick<H: RegionBarHost>(
        &mut self,
        kind: BarKind,
        world: &mut H,
        mut nano_time: impl FnMut() -> i64,
        build: impl FnOnce(&H) -> BarFrame,
    ) -> bool {
        let config = world.region_bar_config();
        let enabled = match kind {
            BarKind::Tps => config.enable_tps_bar,
            BarKind::Ram => config.enable_ram_bar,
        };
        if !enabled || self.next_tick > nano_time() {
            return false;
        }
        let started = nano_time();
        let frame = build(world);
        Self::update_player_displays_and_tick(world, kind, &frame);
        self.next_tick = started.wrapping_add(UPDATE_INTERVAL_NS);
        true
    }

    pub fn update_player_displays_and_tick(
        world: &mut impl RegionBarHost,
        kind: BarKind,
        (display, progress): &BarFrame,
    ) {
        world.for_each_local_display(kind, &mut |local| {
            local.set_display(display);
            local.set_progress(*progress);
            local.tick();
        });
    }
}

pub trait RegionBarOutput {
    fn add_boss_viewer(&mut self, name: &Component, progress: f32);
    fn remove_boss_viewer(&mut self);
    fn set_boss_name(&mut self, name: &Component);
    fn set_boss_progress(&mut self, progress: f32);
    fn send_action_bar(&mut self, display: &Component);
}

pub struct DisplayManager<O> {
    output: O,
    entry: RegionBar,
    display: Component,
    progress: f32,
    boss_name: Component,
    boss_progress: f32,
    dirty: bool,
}

impl<O: RegionBarOutput> DisplayManager<O> {
    pub fn new(output: O) -> Self {
        let waiting = Component::literal("Waiting for region update...");
        Self {
            output,
            entry: RegionBar::default(),
            display: waiting.clone(),
            progress: 0.0,
            boss_name: waiting,
            boss_progress: 0.0,
            dirty: true,
        }
    }

    pub fn enable(&mut self) {
        self.entry.enabled = true;
        self.dirty = true;
    }

    pub fn disable(&mut self) {
        self.entry.enabled = false;
        self.dirty = true;
    }

    pub fn update_from_entry(&mut self, entry: RegionBar) {
        self.entry = entry;
        self.dirty = true;
    }

    pub fn serialize_display(&self) -> RegionBar {
        self.entry
    }

    pub fn into_output(self) -> O {
        self.output
    }
}

impl<O: RegionBarOutput> RegionBarDisplay for DisplayManager<O> {
    fn set_display(&mut self, component: &Component) {
        self.display.clone_from(component);
    }

    fn set_progress(&mut self, progress: f32) {
        self.progress = progress;
    }

    fn tick(&mut self) {
        if self.dirty {
            if self.entry.enabled && self.entry.placement == BarPlacement::BossBar {
                self.output
                    .add_boss_viewer(&self.boss_name, self.boss_progress);
            } else {
                self.output.remove_boss_viewer();
            }
            self.dirty = false;
        }
        if !self.entry.enabled {
            return;
        }
        match self.entry.placement {
            BarPlacement::BossBar => {
                self.output.set_boss_name(&self.display);
                self.boss_name.clone_from(&self.display);
                self.output.set_boss_progress(self.progress);
                self.boss_progress = self.progress;
            }
            BarPlacement::ActionBar => self.output.send_action_bar(&self.display),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TpsSample {
    pub tps: f64,
    pub average_tick_ns: f64,
    pub utilisation: f64,
    pub players: i32,
    pub sprinting: bool,
    pub rate: TickRate,
}

#[derive(Clone, Copy, Debug)]
pub struct RegionBarSample {
    pub metrics: RegionMetrics,
    pub chunks: usize,
    pub tracked_entities: usize,
}

pub struct RegionizedTpsBar {
    resource: RegionResourceBar,
    format: FormatCache,
    region_format: FormatCache,
}

impl RegionizedTpsBar {
    pub fn new(now_ns: i64) -> Self {
        Self {
            resource: RegionResourceBar::new(now_ns),
            format: FormatCache::default(),
            region_format: FormatCache::default(),
        }
    }

    pub fn tick<H: RegionBarHost>(
        &mut self,
        world: &mut H,
        nano_time: impl FnMut() -> i64,
        sample: impl FnOnce(&H) -> TpsSample,
    ) -> bool {
        self.resource.tick(BarKind::Tps, world, nano_time, |world| {
            let sample = sample(world);
            let raw = &world.region_bar_config().tps_bar_format;
            build_tps(&mut self.format, Some(raw), sample, None)
        })
    }

    pub fn build_component(&mut self, raw: Option<&str>, sample: TpsSample) -> BarFrame {
        build_tps(&mut self.format, raw, sample, None)
    }

    /// Render a scheduler snapshot without locking or scheduling work on the region.
    pub fn build_region_component(
        &mut self,
        raw: Option<&str>,
        region: RegionBarSample,
    ) -> BarFrame {
        let metrics = region.metrics;
        build_tps(
            &mut self.region_format,
            raw,
            TpsSample {
                tps: metrics.tps,
                average_tick_ns: metrics.average_tick_ns,
                utilisation: metrics.utilisation,
                players: i32::try_from(metrics.players).unwrap_or(i32::MAX),
                sprinting: metrics.sprinting,
                rate: metrics.tick_rate,
            },
            Some((region.chunks, region.tracked_entities)),
        )
    }
}

fn build_tps(
    cache: &mut FormatCache,
    raw: Option<&str>,
    sample: TpsSample,
    population: Option<(usize, usize)>,
) -> BarFrame {
    let TpsSample {
        tps,
        average_tick_ns,
        utilisation,
        players,
        sprinting,
        rate,
    } = sample;
    let percent = utilisation * 100.0;
    let mspt = average_tick_ns / 1.0e6;
    let [speed_color, time_color, load_color, player_color] = if sprinting {
        let color =
            TextColor::named("light_purple").unwrap_or(TextColor::from_rgb(SPRINTING_COLOR));
        [color; 4]
    } else {
        [
            tps_color(tps, rate),
            mspt_color(mspt, rate),
            utilisation_color(percent / 100.0, rate),
            tps_color(f64::from(rate.tps()), rate),
        ]
    };
    let mut util = number(percent, 1, load_color);
    util.append(Component::literal("%").with_color(load_color));
    let mut values = [
        ("tps", number(tps, 2, speed_color)),
        ("mspt", number(mspt, 2, time_color)),
        ("util", util),
        ("players", number(f64::from(players), 0, player_color)),
        ("chunks", Component::empty()),
        ("entities", Component::empty()),
    ];
    if let Some((chunks, entities)) = population {
        values[4].1 = number(chunks as f64, 0, player_color);
        values[5].1 = number(entities as f64, 0, player_color);
    }
    let keys = if population.is_some() {
        REGION_TPS_KEYS
    } else {
        TPS_KEYS
    };
    let entry = cache.get(raw, || RegionBars::default().tps_bar_format, keys);
    (entry.render(&values), percent as f32 / 100.0)
}

#[derive(Clone, Copy, Debug)]
pub struct RamSample {
    pub used_bytes: i64,
    pub max_bytes: i64,
    pub rate: TickRate,
}

impl RamSample {
    pub fn from_memory(total_bytes: i64, free_bytes: i64, max_bytes: i64, rate: TickRate) -> Self {
        Self {
            used_bytes: total_bytes.wrapping_sub(free_bytes),
            max_bytes,
            rate,
        }
    }
}

pub struct RegionizedRamBar {
    resource: RegionResourceBar,
    format: FormatCache,
}

impl RegionizedRamBar {
    pub fn new(now_ns: i64) -> Self {
        Self {
            resource: RegionResourceBar::new(now_ns),
            format: FormatCache::default(),
        }
    }

    pub fn tick<H: RegionBarHost>(
        &mut self,
        world: &mut H,
        nano_time: impl FnMut() -> i64,
        sample: impl FnOnce(&H) -> RamSample,
    ) -> bool {
        self.resource.tick(BarKind::Ram, world, nano_time, |world| {
            let sample = sample(world);
            let raw = &world.region_bar_config().ram_bar_format;
            build_ram(&mut self.format, Some(raw), sample)
        })
    }

    pub fn build_component(&mut self, raw: Option<&str>, sample: RamSample) -> BarFrame {
        build_ram(&mut self.format, raw, sample)
    }
}

fn build_ram(cache: &mut FormatCache, raw: Option<&str>, sample: RamSample) -> BarFrame {
    let used = sample.used_bytes as f64 / BYTES_PER_MIB;
    let max = sample.max_bytes as f64 / BYTES_PER_MIB;
    let percent = if max <= 0.0 { 0.0 } else { used / max * 100.0 };
    let color = utilisation_color(percent / 100.0, sample.rate);
    let values = [
        (
            "used",
            Component::literal(decimal(used, 1) + " MiB").with_color(color),
        ),
        (
            "xmx",
            Component::literal(decimal(max, 1) + " MiB").with_color(color),
        ),
        ("percent", number(percent, 1, color)),
    ];
    let entry = cache.get(raw, || RegionBars::default().ram_bar_format, RAM_KEYS);
    (
        entry.render(&values),
        (percent / 100.0).clamp(0.0, 1.0) as f32,
    )
}

fn number(value: f64, decimals: usize, color: TextColor) -> Component {
    Component::literal(decimal(value, decimals)).with_color(color)
}

fn decimal(value: f64, decimals: usize) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-∞"
        } else {
            "∞"
        }
        .into();
    }
    let raw = format!("{value:.decimals$}");
    let whole = raw.find('.').unwrap_or(raw.len());
    let mut grouped = String::with_capacity(raw.len() + whole / 3);
    for (index, c) in raw.char_indices() {
        if index > usize::from(raw.starts_with('-'))
            && index < whole
            && (whole - index).is_multiple_of(3)
        {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped
}

fn tps_color(tps: f64, rate: TickRate) -> TextColor {
    let rate = f64::from(rate.tps());
    metric_color(
        rate - tps,
        rate,
        &[(0.1, 70.0), (0.25, 30.0), (0.5, 10.0), (1.0, 0.0)],
    )
}

fn mspt_color(mspt: f64, rate: TickRate) -> TextColor {
    metric_color(
        mspt,
        f64::from(1000.0_f32 / rate.tps()),
        &[
            (0.3, 130.0),
            (0.5, 90.0),
            (0.7, 30.0),
            (0.8, 15.0),
            (1.0, 0.0),
        ],
    )
}

fn utilisation_color(util: f64, rate: TickRate) -> TextColor {
    mspt_color(
        util * f64::from(rate.interval_ns() as f32 / 1_000_000.0),
        rate,
    )
}

fn metric_color(value: f64, limit: f64, stops: &[(f64, f64)]) -> TextColor {
    let value = if value.is_nan() {
        value
    } else {
        value.abs().min(limit)
    };
    let mut left = (0.0, 140.0);
    let mut hue = f64::NAN;
    for (index, &(stop, angle)) in stops.iter().enumerate() {
        let right = limit * stop;
        if value <= right || index + 1 == stops.len() {
            hue = angle + (left.1 - angle) / (left.0 - right) * (value - right);
            break;
        }
        left = (right, angle);
    }
    let hue = (hue / 360.0) as f32 * 6.0;
    let fraction = hue.fract();
    let (v, s) = (0.8_f32, 0.85_f32);
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * fraction);
    let t = v * (1.0 - s * (1.0 - fraction));
    let [r, g, b] = match hue as i32 {
        0 => [v, t, p],
        1 => [q, v, p],
        _ => [p, v, t],
    }
    .map(|channel| (channel * 255.0) as u32);
    TextColor::from_rgb((r << 16) | (g << 8) | b)
}

fn parse_static(input: &str) -> Component {
    let mut prefix = "__region_bar_gradient_".to_owned();
    let lower = input.to_ascii_lowercase();
    while lower.contains(&prefix) {
        prefix.push('_');
    }
    parse_fragment(input, &prefix, 0).unwrap_or_else(|()| Component::literal(input))
}

fn parse_fragment(input: &str, prefix: &str, depth: usize) -> Result<Component, ()> {
    if depth >= 64 {
        return Err(());
    }
    let mut gradients = Vec::new();
    let mut text = String::new();
    let mut unprocessed = 0;
    let mut cursor = 0;
    while let Some((start, end, tag)) = next_tag(input, &mut cursor) {
        let mut args = tag.trim_end_matches('/').split(':');
        let name = args.next().unwrap_or_default().to_ascii_lowercase();
        match name.as_str() {
            "gradient" => {
                let (colors, phase) = gradient_colors(args)?;
                let mut nesting = 1;
                let mut body_end = input.len();
                let mut tail = input.len();
                if tag.ends_with('/') {
                    body_end = end;
                    tail = end;
                } else {
                    while let Some((open, close, nested_tag)) = next_tag(input, &mut cursor) {
                        if nested_tag.eq_ignore_ascii_case("/gradient") {
                            nesting -= 1;
                            if nesting == 0 {
                                body_end = open;
                                tail = close;
                                break;
                            }
                        } else if !nested_tag.ends_with('/')
                            && nested_tag
                                .split(':')
                                .next()
                                .is_some_and(|name| name.eq_ignore_ascii_case("gradient"))
                        {
                            nesting += 1;
                        }
                    }
                }
                let mut body = parse_fragment(&input[end..body_end], prefix, depth + 1)?;
                let length = body.iter().map(component_units).sum::<usize>();
                let mut index = 0;
                paint_gradient(&mut body, &colors, phase, length, &mut index, false);
                text.push_str(&input[unprocessed..start]);
                text.push('<');
                text.push_str(prefix);
                text.push_str(&gradients.len().to_string());
                text.push('>');
                gradients.push(body);
                unprocessed = tail;
            }
            "color" | "colour" | "c" => {
                parse_color(args.next().ok_or(())?).ok_or(())?;
            }
            name if name.starts_with('#') => {
                parse_color(name).ok_or(())?;
            }
            _ => {}
        }
    }
    text.push_str(&input[unprocessed..]);
    let mut component =
        MiniMessage::deserialize_with(&text, &|name: &str, _args: &[&str]| -> Option<Component> {
            let index = name.strip_prefix(prefix)?.parse::<usize>().ok()?;
            gradients.get(index).cloned()
        });
    if component.siblings.len() == 1 && component.style.is_empty() {
        Ok(component.siblings.pop().expect("one child"))
    } else {
        Ok(component)
    }
}

fn next_tag<'a>(input: &'a str, cursor: &mut usize) -> Option<(usize, usize, &'a str)> {
    let mut open = None;
    let mut quote = None;
    let mut escaped = false;
    for (offset, ch) in input[*cursor..].char_indices() {
        let index = *cursor + offset;
        if std::mem::take(&mut escaped) {
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            }
        } else if open.is_some() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch == '<' {
            open = Some(index);
        } else if ch == '>'
            && let Some(start) = open
        {
            *cursor = index + 1;
            return Some((start, *cursor, &input[start + 1..index]));
        }
    }
    *cursor = input.len();
    None
}

fn parse_color(value: &str) -> Option<TextColor> {
    let value = value.to_ascii_lowercase();
    if value.starts_with('#') && value.len() != 7 {
        return None;
    }
    value.parse().ok()
}

fn gradient_colors<'a>(args: impl Iterator<Item = &'a str>) -> Result<(Vec<TextColor>, f32), ()> {
    let mut args = args.collect::<Vec<_>>();
    let phase = args.last().and_then(|arg| arg.parse::<f32>().ok());
    if phase.is_some() {
        args.pop();
    }
    let phase = phase.unwrap_or(0.0);
    if args.len() < 2 || !(-1.0..=1.0).contains(&phase) {
        return Err(());
    }
    let mut colors = args
        .iter()
        .map(|arg| parse_color(arg).ok_or(()))
        .collect::<Result<Vec<_>, _>>()?;
    if phase < 0.0 {
        colors.reverse();
    }
    Ok((colors, phase.abs()))
}

fn component_units(component: &Component) -> usize {
    match &component.contents {
        ComponentContents::Plain(text) => text.text().chars().count(),
        _ => 1,
    }
}

fn paint_gradient(
    component: &mut Component,
    colors: &[TextColor],
    phase: f32,
    length: usize,
    index: &mut usize,
    inherited_color: bool,
) {
    let explicit_color = inherited_color || component.style.color.is_some();
    let units = component_units(component);
    let mut children = std::mem::take(&mut component.siblings);
    if explicit_color || units == 0 {
        *index += units;
    } else if let ComponentContents::Plain(text) = &component.contents {
        let styled = text
            .text()
            .chars()
            .map(|ch| {
                let color = gradient_color(colors, phase, *index, length);
                *index += 1;
                Component::literal(ch.to_string()).with_color(color)
            })
            .collect();
        component.contents = Component::empty().contents;
        component.siblings = styled;
    } else {
        component.style.color = Some(gradient_color(colors, phase, *index, length));
        *index += units;
    }
    for child in &mut children {
        paint_gradient(child, colors, phase, length, index, explicit_color);
    }
    component.siblings.extend(children);
}

fn gradient_color(colors: &[TextColor], phase: f32, index: usize, length: usize) -> TextColor {
    let steps = (colors.len() - 1) as f32;
    let position = index as f32 * (steps / length.saturating_sub(1).max(1) as f32) + phase * steps;
    let floor = position.floor();
    let low = colors[floor as usize % colors.len()].rgb();
    let high = colors[position.ceil() as usize % colors.len()].rgb();
    let fraction = position - floor;
    let channel = |shift: u32| {
        let a = ((low >> shift) & 255) as f32;
        let b = ((high >> shift) & 255) as f32;
        (a + fraction * (b - a)).round() as u32
    };
    TextColor::from_rgb(channel(16) << 16 | channel(8) << 8 | channel(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Style, TextEnvironment};
    use std::cell::{Cell, RefCell};
    use std::ops::ControlFlow;
    use std::rc::Rc;

    fn sample() -> TpsSample {
        TpsSample {
            tps: 18.0,
            average_tick_ns: 25_000_000.0,
            utilisation: 0.5,
            players: 12_345,
            sprinting: false,
            rate: TickRate::default(),
        }
    }

    fn runs(component: &Component) -> Vec<(String, Option<u32>, Option<bool>)> {
        let mut found = Vec::new();
        let _: ControlFlow<()> = component.visit_styled(
            &TextEnvironment::default(),
            &Style::EMPTY,
            &mut |style, text| {
                if !text.is_empty() {
                    found.push((text.into(), style.color.map(TextColor::rgb), style.bold));
                }
                ControlFlow::Continue(())
            },
        );
        found
    }

    #[test]
    fn format_normalizes_only_exact_keys_and_compiles_static_runs_separately() {
        let format = FormatEntry::compile(
            Some("<red>pre%tps%</red><unknown>%TPS%<players><util>"),
            "unused",
            TPS_KEYS,
        );
        assert!(matches!(
            format.segments(),
            [Segment::Static(_), Segment::Dynamic(tps), Segment::Static(_), Segment::Dynamic(players), Segment::Dynamic(util)]
                if tps == "tps" && players == "players" && util == "util"
        ));
        let title = format.render(&[
            ("tps", Component::literal("20")),
            ("players", Component::literal("1")),
            ("util", Component::literal("50%")),
        ]);
        assert_eq!(title.get_string(), "pre20</red><unknown>%TPS%150%");
        assert_eq!(runs(&title)[0], ("pre".into(), Some(0xff5555), None));
        assert_eq!(runs(&title)[1], ("20".into(), None, None));
        assert!(matches!(
            FormatEntry::compile(Some("\\<tps>"), "", TPS_KEYS).segments(),
            [Segment::Static(_), Segment::Dynamic(_)]
        ));
    }

    #[test]
    fn cache_reuses_blank_and_empty_formats_and_recompiles_changed_raw_text() {
        let mut cache = FormatCache::default();
        let builds = Cell::new(0);
        let default = || {
            builds.set(builds.get() + 1);
            String::new()
        };
        assert!(cache.get(None, default, TPS_KEYS).segments().is_empty());
        assert!(
            cache
                .get(Some(" \u{1c}\t"), default, TPS_KEYS)
                .segments()
                .is_empty()
        );
        assert_eq!(builds.get(), 1);
        assert_eq!(cache.get(Some("%tps%"), default, TPS_KEYS).raw(), "%tps%");
        assert_eq!(cache.get(Some("<tps>"), default, TPS_KEYS).raw(), "<tps>");
        assert_eq!(builds.get(), 1);
        assert!(cache.get(Some(""), default, TPS_KEYS).segments().is_empty());
        assert_eq!(builds.get(), 2);
        assert_eq!(
            cache
                .get(Some("\u{a0}"), default, TPS_KEYS)
                .render(&[])
                .get_string(),
            "\u{a0}"
        );
    }

    #[test]
    fn static_minimessage_applies_gradients_and_falls_back_on_bad_tag_arguments() {
        let content = parse_static("<gradient:blue:aqua><b>ABC</b></gradient><#123456>D</#123456>");
        assert_eq!(content.get_string(), "ABCD");
        assert_eq!(
            runs(&content),
            [
                ("A".into(), Some(0x5555ff), Some(true)),
                ("B".into(), Some(0x55aaff), Some(true)),
                ("C".into(), Some(0x55ffff), Some(true)),
                ("D".into(), Some(0x123456), None),
            ]
        );
        assert_eq!(
            parse_static("<red><color:oops>x").get_string(),
            "<red><color:oops>x"
        );
        assert_eq!(
            parse_static("<gradient:blue:nope>X</gradient>").get_string(),
            "<gradient:blue:nope>X</gradient>"
        );
        assert_eq!(
            parse_static("\\<red> literal </b> <unknown>").get_string(),
            "<red> literal </b> <unknown>"
        );
        assert_eq!(runs(&parse_static("<red>end"))[0].1, Some(0xff5555));
    }

    #[test]
    fn tps_bar_formats_healthy_and_overloaded_region_snapshots() {
        let mut cache = FormatCache::default();
        let raw = Some("<tps> TPS | %mspt% MSPT | <chunks> chunks | <entities> entities");
        let healthy = TpsSample {
            tps: 20.0,
            average_tick_ns: 12_500_000.0,
            utilisation: 0.25,
            ..sample()
        };
        let (title, progress) = build_tps(&mut cache, raw, healthy, Some((1_024, 58)));
        assert_eq!(
            title.get_string(),
            "20.00 TPS | 12.50 MSPT | 1,024 chunks | 58 entities"
        );
        assert_eq!(progress, 0.25);
        assert_eq!(runs(&title)[0].1, Some(0x1ecc58));

        let overloaded = TpsSample {
            tps: 12.5,
            average_tick_ns: 70_000_000.0,
            utilisation: 0.875,
            ..healthy
        };
        let (title, progress) = build_tps(&mut cache, raw, overloaded, Some((96, 0)));
        assert_eq!(
            title.get_string(),
            "12.50 TPS | 70.00 MSPT | 96 chunks | 0 entities"
        );
        assert_eq!(progress, 0.875);
        let styled = runs(&title);
        assert_eq!(styled[0].1, Some(tps_color(12.5, overloaded.rate).rgb()));
        assert_ne!(styled[0].1, Some(0x1ecc58));
        assert_eq!(
            styled
                .iter()
                .find(|(text, _, _)| text == "70.00")
                .unwrap()
                .1,
            Some(mspt_color(70.0, overloaded.rate).rgb())
        );
    }

    #[test]
    fn tps_formats_metrics_and_preserves_sprinting_and_unclamped_progress() {
        let mut bar = RegionizedTpsBar::new(0);
        let (title, progress) =
            bar.build_component(Some("%tps%|<mspt>|%util%|<players>"), sample());
        assert_eq!(title.get_string(), "18.00|25.00|50.0%|12,345");
        assert_eq!(progress, 0.5);
        assert_eq!(
            runs(&title)
                .into_iter()
                .filter_map(|(_, color, _)| color)
                .collect::<Vec<_>>(),
            [0xafcc1e, 0x75cc1e, 0x75cc1e, 0x75cc1e, 0x1ecc58]
        );

        let fast = TpsSample {
            tps: 1234.125,
            utilisation: 1.25,
            sprinting: true,
            ..sample()
        };
        let (title, progress) = bar.build_component(Some("<tps>|<mspt>|<util>|<players>"), fast);
        assert_eq!(title.get_string(), "1,234.12|25.00|125.0%|12,345");
        assert_eq!(progress, 1.25);
        assert!(
            runs(&title)
                .into_iter()
                .filter_map(|(_, color, _)| color)
                .all(|color| color == SPRINTING_COLOR)
        );
        let (title, _) = bar.build_component(None, sample());
        assert_eq!(
            title.get_string(),
            "TPS: 18.00  -  MSPT: 25.00  -  Util: 50.0%  -  Players: 12,345"
        );
        assert_eq!(runs(&title)[0], ("T".into(), Some(0x5555ff), Some(true)));
    }

    #[test]
    fn command_colors_follow_every_threshold_and_actual_tick_interval() {
        let rate = TickRate::default();
        let tps = [
            (20.0, 0x1ecc58),
            (18.0, 0xafcc1e),
            (15.0, 0xcc751e),
            (10.0, 0xcc3b1e),
            (0.0, 0xcc1e1e),
        ];
        for (value, rgb) in tps {
            assert_eq!(tps_color(value, rate).rgb(), rgb);
        }
        assert_eq!(tps_color(22.0, rate), tps_color(18.0, rate));
        let mspt = [
            (0.0, 0x1ecc58),
            (15.0, 0x1ecc3b),
            (25.0, 0x75cc1e),
            (35.0, 0xcc751e),
            (40.0, 0xcc491e),
            (50.0, 0xcc1e1e),
        ];
        for (value, rgb) in mspt {
            assert_eq!(mspt_color(value, rate).rgb(), rgb);
        }
        let slower = TickRate::new(0.01).unwrap();
        assert_eq!(
            utilisation_color(1.0, slower),
            mspt_color(f64::from(slower.interval_ns() as f32 / 1e6), slower)
        );
        assert_ne!(
            utilisation_color(1.0, slower),
            mspt_color(100_000.0, slower)
        );
        assert_eq!(decimal(f64::INFINITY, 2), "∞");
        assert_eq!(decimal(f64::NEG_INFINITY, 2), "-∞");
        assert_eq!(decimal(f64::NAN, 2), "NaN");
        assert_eq!(decimal(-0.0, 1), "-0.0");
    }

    #[test]
    fn ram_formats_mib_and_percent_and_clamps_only_progress() {
        let mut bar = RegionizedRamBar::new(0);
        let mib = 1024 * 1024;
        let rate = TickRate::default();
        let ram = RamSample::from_memory(1537 * mib, mib, 3072 * mib, rate);
        let (title, progress) = bar.build_component(Some("%used%/<xmx> %percent%"), ram);
        assert_eq!(title.get_string(), "1,536.0 MiB/3,072.0 MiB 50.0");
        assert_eq!(progress, 0.5);
        assert!(
            runs(&title)
                .iter()
                .filter_map(|(_, color, _)| *color)
                .all(|color| color == 0x75cc1e)
        );
        for (used, max, text, progress) in [
            (2, 1, "200.0", 1.0),
            (-1, 2, "-50.0", 0.0),
            (2, 0, "0.0", 0.0),
            (2, -1, "0.0", 0.0),
        ] {
            let frame = bar.build_component(
                Some("<percent>"),
                RamSample {
                    used_bytes: used,
                    max_bytes: max,
                    rate,
                },
            );
            assert_eq!(frame.0.get_string(), text);
            assert_eq!(frame.1, progress);
        }
        let (title, _) = bar.build_component(Some("\t "), ram);
        assert_eq!(title.get_string(), "RAM: 1,536.0 MiB/3,072.0 MiB (50.0%)");
    }

    #[derive(Clone)]
    struct Display {
        name: &'static str,
        events: Rc<RefCell<Vec<String>>>,
    }

    impl RegionBarDisplay for Display {
        fn set_display(&mut self, component: &Component) {
            self.events.borrow_mut().push(format!(
                "{}:display={}",
                self.name,
                component.get_string()
            ));
        }

        fn set_progress(&mut self, progress: f32) {
            self.events
                .borrow_mut()
                .push(format!("{}:progress={progress}", self.name));
        }

        fn tick(&mut self) {
            self.events.borrow_mut().push(format!("{}:tick", self.name));
        }
    }

    struct Host {
        config: RegionBars,
        players: Vec<Display>,
        visited: Vec<BarKind>,
    }

    impl RegionBarHost for Host {
        fn region_bar_config(&self) -> &RegionBars {
            &self.config
        }

        fn for_each_local_display(
            &mut self,
            kind: BarKind,
            update: &mut dyn FnMut(&mut dyn RegionBarDisplay),
        ) {
            self.visited.push(kind);
            for display in &mut self.players {
                update(display);
            }
        }
    }

    #[test]
    fn region_gates_before_sampling_and_ticks_local_displays_in_order() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut host = Host {
            config: RegionBars {
                enable_tps_bar: false,
                tps_bar_format: "<tps>".into(),
                ram_bar_format: "<percent>".into(),
                ..RegionBars::default()
            },
            players: ["first", "second"]
                .into_iter()
                .map(|name| Display {
                    name,
                    events: Rc::clone(&events),
                })
                .collect(),
            visited: Vec::new(),
        };
        let mut bar = RegionizedTpsBar::new(10);
        assert!(!bar.tick(
            &mut host,
            || panic!("disabled clock"),
            |_| panic!("disabled sample")
        ));
        host.config.enable_tps_bar = true;
        assert!(!bar.tick(&mut host, || 9, |_| panic!("not due")));
        let mut clock = [10, 20].into_iter();
        assert!(bar.tick(&mut host, || clock.next().unwrap(), |_| sample()));
        assert!(!bar.tick(
            &mut host,
            || UPDATE_INTERVAL_NS + 19,
            |_| panic!("started at 20")
        ));
        assert!(bar.tick(&mut host, || UPDATE_INTERVAL_NS + 20, |_| sample()));

        let mut ram = RegionizedRamBar::new(0);
        assert!(ram.tick(
            &mut host,
            || 0,
            |_| RamSample {
                used_bytes: 1,
                max_bytes: 4,
                rate: TickRate::default(),
            }
        ));
        assert_eq!(host.visited, [BarKind::Tps, BarKind::Tps, BarKind::Ram]);
        assert_eq!(
            &events.borrow()[..6],
            [
                "first:display=18.00",
                "first:progress=0.5",
                "first:tick",
                "second:display=18.00",
                "second:progress=0.5",
                "second:tick",
            ]
        );
        assert_eq!(
            &events.borrow()[12..15],
            ["first:display=25.0", "first:progress=0.25", "first:tick"]
        );
    }

    #[derive(Default)]
    struct Output(Vec<String>);

    impl RegionBarOutput for Output {
        fn add_boss_viewer(&mut self, name: &Component, progress: f32) {
            self.0.push(format!("add:{}:{progress}", name.get_string()));
        }
        fn remove_boss_viewer(&mut self) {
            self.0.push("remove".into());
        }
        fn set_boss_name(&mut self, name: &Component) {
            self.0.push(format!("name:{}", name.get_string()));
        }
        fn set_boss_progress(&mut self, progress: f32) {
            self.0.push(format!("progress:{progress}"));
        }
        fn send_action_bar(&mut self, display: &Component) {
            self.0.push(format!("action:{}", display.get_string()));
        }
    }

    #[test]
    fn display_manager_syncs_placement_before_display_and_keeps_previous_boss_state() {
        let mut manager = DisplayManager::new(Output::default());
        manager.tick();
        manager.tick();
        manager.enable();
        manager.set_display(&Component::literal("first"));
        manager.set_progress(0.25);
        manager.tick();
        manager.update_from_entry(RegionBar {
            enabled: true,
            placement: BarPlacement::ActionBar,
        });
        manager.set_display(&Component::literal("second"));
        manager.tick();
        manager.tick();
        manager.update_from_entry(RegionBar {
            enabled: true,
            placement: BarPlacement::BossBar,
        });
        manager.set_progress(0.5);
        manager.tick();
        manager.disable();
        manager.tick();
        assert_eq!(manager.serialize_display(), RegionBar::default());
        assert_eq!(
            manager.into_output().0,
            [
                "remove",
                "add:Waiting for region update...:0",
                "name:first",
                "progress:0.25",
                "remove",
                "action:second",
                "action:second",
                "add:first:0.25",
                "name:second",
                "progress:0.5",
                "remove",
            ]
        );
    }
}
