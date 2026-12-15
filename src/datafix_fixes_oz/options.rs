use super::{Dynamic as D, FixOptions, tables};

pub(super) fn background(tag: &mut D) {
    if let Some(opacity) = tag.get("chatOpacity").and_then(D::as_str) {
        let alpha = opacity
            .trim()
            .parse::<f64>()
            .map_or(0.5, |v| (0.9 * v + 0.1) / 2.0);
        let value = if alpha.is_infinite() {
            if alpha.is_sign_negative() {
                "-Infinity".into()
            } else {
                "Infinity".into()
            }
        } else if alpha != 0.0 && !(0.001..10_000_000.0).contains(&alpha.abs()) && alpha.is_finite()
        {
            let scientific = format!("{alpha:E}");
            let (mantissa, exponent) = scientific.split_once('E').unwrap_or((&scientific, "0"));
            if mantissa.contains('.') {
                scientific
            } else {
                format!("{mantissa}.0E{exponent}")
            }
        } else if alpha.is_finite() && alpha.fract() == 0.0 {
            format!("{alpha:.1}")
        } else {
            alpha.to_string()
        };
        tag.set("textBackgroundOpacity", value.into());
    }
}

pub(super) fn ambient(tag: &mut D) {
    tag.update("ao", |v| {
        v.edit_string(|s| {
            match s {
                "0" => "false",
                "1" | "2" => "true",
                _ => s,
            }
            .into()
        })
    });
}

pub(super) fn fancy(tag: &mut D) {
    tag.rename_with("fancyGraphics", "graphicsMode", |v| {
        *v = if v.as_str().unwrap_or("true") == "true" {
            "1"
        } else {
            "0"
        }
        .into();
    });
}

pub(super) fn graphics_split(tag: &mut D, opts: &FixOptions<'_>) {
    let defaults = [
        ("cutoutLeaves", ["false", "true", "true"]),
        ("weatherRadius", ["5", "10", "10"]),
        ("vignette", ["false", "true", "true"]),
        ("improvedTransparency", ["false", "false", "true"]),
    ];
    let index = match tag.string("graphicsMode") {
        "0" => 0,
        "2" => 2,
        _ => 1,
    };
    if let Some((field, values)) = opts.graphics_split {
        tag.set(field, values[index].into());
    } else {
        for (field, values) in defaults {
            tag.set(field, values[index].into());
        }
    }
}

pub(super) fn lwjgl(tag: &mut D) {
    key_bindings(tag, |value| {
        let code = value.parse::<i32>().ok()?;
        Some(match code {
            -100 => "key.mouse.left".into(),
            -99 => "key.mouse.right".into(),
            -98 => "key.mouse.middle".into(),
            n if n < 0 => format!("key.mouse.{}", n + 101),
            n => tables::lwjgl_key(n).into(),
        })
    });
}

pub(super) fn key_translation(tag: &mut D) {
    key_bindings(tag, |value| {
        if value.starts_with("key.mouse") || value.starts_with("scancode.") {
            return None;
        }
        value.get(4..).map(|key| format!("key.keyboard.{key}"))
    });
}

fn key_bindings(tag: &mut D, f: impl Fn(&str) -> Option<String>) {
    if let Some(map) = tag.as_map_mut() {
        for (key, value) in map {
            if key.starts_with("key_")
                && let Some(new) = value.as_str().and_then(&f)
            {
                *value = new.into();
            }
        }
    }
}

pub(super) fn blurriness(tag: &mut D) {
    tag.update("menuBackgroundBlurriness", |v| {
        let n = v
            .as_str()
            .unwrap_or("0.5")
            .trim()
            .parse::<f32>()
            .map_or(5, |n| (f64::from(n * 10.0) + 0.5).floor() as i32);
        *v = n.to_string().into();
    });
}

pub(super) fn music(tag: &mut D) {
    tag.rename_with("showNowPlayingToast", "musicToast", |v| {
        *v = if v.as_str().unwrap_or("false") == "false" {
            "never"
        } else {
            "pause_and_toast"
        }
        .into();
    });
}

pub(super) fn programmer_art(tag: &mut D) {
    for field in ["resourcePacks", "incompatibleResourcePacks"] {
        tag.update(field, |v| {
            v.edit_string(|s| s.replace("\"programer_art\"", "\"programmer_art\""))
        });
    }
}

pub(super) fn rename(tag: &mut D, opts: &FixOptions<'_>) {
    let (from, to) = opts
        .fields
        .unwrap_or(("key_key.swapHands", "key_key.swapOffhand"));
    tag.rename(from, to);
}
