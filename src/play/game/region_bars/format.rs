//! RegionizedTpsBar and RegionizedRamBar component construction. Canvas
//! deserializes the static MiniMessage runs separately around each metric.
use crate::config::RegionBars;
use crate::nbt::{Compound, Tag};
use std::cell::RefCell;

#[cfg(test)]
mod comparison;
mod text;

enum Segment {
    Static(Tag),
    Value(usize),
}

#[derive(Default)]
struct Format {
    raw: String,
    segments: Vec<Segment>,
}

thread_local! {
    static TPS: RefCell<Format> = RefCell::default();
    static RAM: RefCell<Format> = RefCell::default();
}

impl Format {
    fn compile(raw: &str, fallback: impl FnOnce() -> String, values: &[(&str, Tag)]) -> Self {
        let normalized = if raw.chars().all(|c| {
            matches!(c, '\u{1c}'..='\u{1f}')
                || c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}')
        }) {
            fallback()
        } else {
            values.iter().fold(raw.to_owned(), |input, (key, _)| {
                input.replace(&format!("%{key}%"), &format!("<{key}>"))
            })
        };
        let mut segments = Vec::new();
        let mut start = 0;
        for (i, _) in normalized.match_indices('<') {
            let tail = &normalized[i + 1..];
            if let Some((index, (key, _))) = values
                .iter()
                .enumerate()
                .find(|(_, (key, _))| tail.strip_prefix(*key).is_some_and(|s| s.starts_with('>')))
            {
                if i > start {
                    segments.push(Segment::Static(text::parse(&normalized[start..i])));
                }
                segments.push(Segment::Value(index));
                start = i + key.len() + 2;
            }
        }
        if start < normalized.len() {
            segments.push(Segment::Static(text::parse(&normalized[start..])));
        }
        Self {
            raw: raw.to_owned(),
            segments,
        }
    }

    fn render(
        &mut self,
        raw: &str,
        fallback: impl FnOnce() -> String,
        values: &[(&str, Tag)],
    ) -> Tag {
        if self.segments.is_empty() || self.raw != raw {
            *self = Self::compile(raw, fallback, values);
        }
        let extra = self
            .segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Static(Tag::String(s)) if s.as_utf16().is_empty() => None,
                Segment::Static(value) => Some(value.clone()),
                Segment::Value(i) => Some(values[*i].1.clone()),
            })
            .collect::<Vec<_>>();
        if extra.is_empty() {
            return Tag::String("".into());
        }
        Tag::Compound(
            [
                ("extra", Tag::List(extra)),
                ("text", Tag::String("".into())),
            ]
            .into_iter()
            .collect(),
        )
    }
}

// CommandUtil interpolates hue in doubles before Adventure converts to
// float HSV and truncates each channel. Stay in Java's operation order.
fn color(value: f64, max: f64, stops: &[(f64, f64)]) -> String {
    let value = value.abs().min(max);
    let mut last = (0., 140.);
    let mut hue = 0.;
    for &(position, angle) in stops {
        let end = max * position;
        if value <= end {
            hue = angle + (last.1 - angle) / (last.0 - end) * (value - end);
            break;
        }
        last = (end, angle);
    }
    let h = (hue / 360.) as f32 * 6.;
    let f = h.fract();
    let v = 0.8_f32;
    let s = 0.85_f32;
    let p = v * (1. - s);
    let q = v * (1. - s * f);
    let t = v * (1. - s * (1. - f));
    let [r, g, b] = match h as i32 {
        0 => [v, t, p],
        1 => [q, v, p],
        _ => [p, v, t],
    }
    .map(|c| (c * 255.) as u8);
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn tps_color(value: f64, rate: f32) -> String {
    color(
        f64::from(rate) - value,
        rate.into(),
        &[(0.1, 70.), (0.25, 30.), (0.5, 10.), (1., 0.)],
    )
}

fn mspt_color(value: f64, rate: f32) -> String {
    color(
        value,
        f64::from(1000. / rate),
        &[(0.3, 130.), (0.5, 90.), (0.7, 30.), (0.8, 15.), (1., 0.)],
    )
}

fn utilization_color(percent: f64, rate: f32) -> String {
    // TickRegionScheduler.tickTimeNanosFromRate calls Math.round(float).
    let nanos = (1_000_000_000.0 / rate).round() as i32;
    mspt_color(percent / 100. * f64::from(nanos as f32 / 1_000_000.), rate)
}

// DecimalFormat patterns #,##0, #,##0.0 and #,##0.00, US decimal symbols.
fn number(value: f64, decimals: usize) -> String {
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

fn label(text: String, color: &str) -> Tag {
    Tag::Compound(
        [
            ("color", Tag::String(color.into())),
            ("text", Tag::String(text.into())),
        ]
        .into_iter()
        .collect(),
    )
}

pub(super) fn tps(
    raw: &str,
    tps: f64,
    mspt: f64,
    utilisation: f64,
    players: usize,
    sprinting: bool,
    tick_rate: f64,
) -> (Tag, f32) {
    let rate = tick_rate as f32;
    let percent = utilisation * 100.;
    let [speed, time, load, count] = if sprinting {
        std::array::from_fn(|_| "light_purple".to_owned())
    } else {
        [
            tps_color(tps, rate),
            mspt_color(mspt, rate),
            utilization_color(percent, rate),
            tps_color(rate.into(), rate),
        ]
    };
    let mut util = Compound::new();
    util.insert("color", Tag::String(load.as_str().into()));
    util.insert("extra", Tag::List(vec![label("%".into(), &load)]));
    util.insert("text", Tag::String(number(percent, 1).into()));
    let values = [
        ("tps", label(number(tps, 2), &speed)),
        ("mspt", label(number(mspt, 2), &time)),
        ("util", Tag::Compound(util)),
        ("players", label(number(players as f64, 0), &count)),
    ];
    let title = TPS.with_borrow_mut(|format| {
        format.render(raw, || RegionBars::default().tps_bar_format, &values)
    });
    (title, percent as f32 / 100.)
}

pub(super) fn ram(raw: &str, used_bytes: u64, max_bytes: u64, tick_rate: f64) -> (Tag, f32) {
    let used = used_bytes as f64 / 1_048_576.;
    let max = max_bytes as f64 / 1_048_576.;
    let percent = if max > 0. { used / max * 100. } else { 0. };
    let color = utilization_color(percent, tick_rate as f32);
    let values = [
        ("used", label(number(used, 1) + " MiB", &color)),
        ("xmx", label(number(max, 1) + " MiB", &color)),
        ("percent", label(number(percent, 1), &color)),
    ];
    let title = RAM.with_borrow_mut(|format| {
        format.render(raw, || RegionBars::default().ram_bar_format, &values)
    });
    (title, (percent / 100.).clamp(0., 1.) as f32)
}
