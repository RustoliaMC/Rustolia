/// Canvas numeric comparison modes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Type {
    GreaterThan,
    GreaterThanOrEqualTo,
    Between,
    Equal,
    LessThan,
    LessThanOrEqualTo,
}

#[derive(Clone, Copy, Debug)]
pub struct NumberComparison<'a> {
    kind: Type,
    bounds: &'a [f32],
}

impl<'a> NumberComparison<'a> {
    pub const fn new(kind: Type, bounds: &'a [f32]) -> Self {
        Self { kind, bounds }
    }

    pub fn validate(self, value: Option<f32>) -> Result<(), String> {
        let value = value.ok_or("Value must not be null")?;
        if self.kind == Type::Between {
            let [min, max, ..] = self.bounds else {
                return Err("BETWEEN requires two bounds, only one was provided".into());
            };
            if value < *min || value > *max {
                return Err(format!(
                    "Expected value between {} and {}, got {}",
                    java_float(*min),
                    java_float(*max),
                    java_float(value)
                ));
            }
            return Ok(());
        }

        let [bound, ..] = self.bounds else {
            return Err("Index 0 out of bounds for length 0".into());
        };
        // Java tests these rejection predicates directly. Inverting an
        // acceptance predicate would change the treatment of NaN.
        let (reject, operator) = match self.kind {
            Type::GreaterThan => (value <= *bound, ">"),
            Type::GreaterThanOrEqualTo => (value < *bound, ">="),
            Type::Equal => (value != *bound, "=="),
            Type::LessThan => (value >= *bound, "<"),
            Type::LessThanOrEqualTo => (value > *bound, "<="),
            Type::Between => unreachable!(),
        };
        if reject {
            return Err(format!(
                "Expected value {operator} {}, got {}",
                java_float(*bound),
                java_float(value)
            ));
        }
        Ok(())
    }
}

fn java_float(value: f32) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity".into()
        } else {
            "Infinity".into()
        };
    }
    if value == 0.0 {
        return format!("{value:.1}");
    }

    // Java prefers the closest round-tripping decimal, considering two
    // significant digits even when a single digit would round-trip.
    let shortest = format!("{value:e}");
    let (significand, _) = shortest.split_once('e').unwrap();
    let digits = significand.bytes().filter(u8::is_ascii_digit).count();
    let nearest = format!("{:.*e}", digits.max(2) - 1, f64::from(value));
    let decimal = if nearest.parse::<f32>() == Ok(value) {
        nearest
    } else {
        // The round-trip interval can be asymmetric at a power of two.
        shortest
    };
    let (significand, exponent) = decimal.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let significand = significand.trim_end_matches('0').trim_end_matches('.');
    if !(-3..7).contains(&exponent) {
        return if significand.contains('.') {
            format!("{significand}E{exponent}")
        } else {
            format!("{significand}.0E{exponent}")
        };
    }
    let digits = significand.bytes().filter(u8::is_ascii_digit).count() as i32;
    let places = (digits - 1 - exponent).max(1) as usize;
    let decimal: f64 = decimal.parse().unwrap();
    format!("{decimal:.places$}")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StringType {
    SingleWord,
    GreedyPhrase,
    Identifier,
}

impl StringType {
    pub const fn examples(self) -> &'static [&'static str] {
        match self {
            Self::SingleWord => &["word", "words_with_underscores"],
            Self::GreedyPhrase => &["word", "words with spaces", "\"and symbols\""],
            Self::Identifier => &["minecraft:test", "just_the_key", "canvas:example"],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StringValidation {
    kind: StringType,
}

impl StringValidation {
    pub const fn new(kind: StringType) -> Self {
        Self { kind }
    }

    pub fn validate(self, value: Option<&str>) -> Result<(), String> {
        let value = value.ok_or("String cannot be null")?;
        match self.kind {
            StringType::SingleWord if value.is_empty() => {
                Err("Single word must not be empty".into())
            }
            StringType::SingleWord if value.contains(java_whitespace) => Err(format!(
                "Single word must not contain whitespace, got: \"{value}\""
            )),
            StringType::Identifier => validate_identifier(value),
            _ => Ok(()),
        }
    }
}

fn java_whitespace(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\u{1c}'..=' ' | '\u{1680}' | '\u{2000}'..='\u{2006}'
        | '\u{2008}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
}

fn validate_identifier(value: &str) -> Result<(), String> {
    const MAX_LENGTH: usize = i16::MAX as usize;
    if value.is_empty() || value.encode_utf16().take(MAX_LENGTH + 1).count() > MAX_LENGTH {
        return Err("Insufficient bounds".into());
    }

    let path = if let Some((namespace, path)) = value.split_once(':') {
        if path.contains(':') {
            return Err("Too many colons".into());
        }
        if namespace.is_empty() || !namespace.bytes().all(namespace_byte) {
            return Err(format!(
                "Non [a-z0-9_.-] character in namespace of identifier: {namespace}"
            ));
        }
        path
    } else {
        value
    };
    if path.is_empty() || !path.bytes().all(|b| b == b'/' || namespace_byte(b)) {
        return Err(format!(
            "Non [a-z0-9/._-] character in path of location: {}",
            normalize_space(path)
        ));
    }
    Ok(())
}

fn namespace_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
}

// StringUtils.normalizeSpace collapses Java whitespace, translates NBSP
// to ASCII space, and then applies Java String.trim.
fn normalize_space(value: &str) -> String {
    let mut normalized = String::new();
    let mut whitespace = false;
    for c in value.chars() {
        if java_whitespace(c) {
            whitespace = !normalized.is_empty();
        } else {
            if whitespace {
                normalized.push(' ');
                whitespace = false;
            }
            normalized.push(if c == '\u{a0}' { ' ' } else { c });
        }
    }
    normalized.trim_matches(|c| c <= ' ').to_owned()
}
