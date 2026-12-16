use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;

/// Brigadier positions are UTF-16 code unit offsets.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct StringRange {
    pub start: usize,
    pub end: usize,
}

impl StringRange {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

impl fmt::Display for StringRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StringRange{{start={}, end={}}}", self.start, self.end)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Suggestion {
    pub range: StringRange,
    pub text: String,
    pub tooltip: Option<String>,
    integer: Option<i32>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IntegerSuggestion(Suggestion);

impl IntegerSuggestion {
    pub fn new(range: StringRange, value: i32, tooltip: Option<String>) -> Self {
        Self(Suggestion {
            range,
            text: value.to_string(),
            tooltip,
            integer: Some(value),
        })
    }

    pub fn value(&self) -> i32 {
        self.0.integer.unwrap()
    }

    pub fn as_suggestion(&self) -> &Suggestion {
        &self.0
    }
}

impl From<IntegerSuggestion> for Suggestion {
    fn from(value: IntegerSuggestion) -> Self {
        value.0
    }
}

impl fmt::Display for IntegerSuggestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Display for Suggestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(value) = self.integer {
            write!(f, "IntegerSuggestion{{value={value}, ")?;
        } else {
            f.write_str("Suggestion{")?;
        }
        write!(
            f,
            "range={}, text='{}', tooltip='{}'}}",
            self.range,
            self.text,
            self.tooltip.as_deref().unwrap_or("null")
        )
    }
}

impl Suggestion {
    pub fn new(range: StringRange, text: impl Into<String>, tooltip: Option<String>) -> Self {
        Self {
            range,
            text: text.into(),
            tooltip,
            integer: None,
        }
    }

    pub fn apply(&self, input: &str) -> Option<String> {
        let input: Vec<_> = input.encode_utf16().collect();
        Some(String::from_utf16_lossy(&self.apply_utf16(&input)?))
    }

    /// Preserves isolated surrogates produced when a range splits a surrogate pair.
    pub fn apply_utf16(&self, input: &[u16]) -> Option<Vec<u16>> {
        let mut result = input.get(..self.range.start)?.to_vec();
        result.extend(self.text.encode_utf16());
        if self.range.end < input.len() {
            result.extend(&input[self.range.end..]);
        }
        Some(result)
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        match (self.integer, other.integer) {
            (Some(left), Some(right)) => left.cmp(&right),
            _ => self.text.encode_utf16().cmp(other.text.encode_utf16()),
        }
    }

    pub fn compare_ignore_case(&self, other: &Self) -> Ordering {
        if self.integer.is_some() {
            return self.compare(other);
        }
        self.text
            .chars()
            .map(simple_fold)
            .cmp(other.text.chars().map(simple_fold))
    }

    /// Java dispatches equality on the receiver, so mixed subtypes can compare
    /// asymmetrically. Rust's equality remains symmetric for use in collections.
    pub fn java_equals(&self, other: &Self) -> bool {
        (self.integer.is_none() || self.integer == other.integer)
            && self.range == other.range
            && self.text == other.text
            && self.tooltip == other.tooltip
    }

    pub fn java_hash_code(&self) -> i32 {
        let range = java_hash([self.range.start as i32, self.range.end as i32]);
        let suggestion = java_hash([
            range,
            java_string_hash(&self.text),
            self.tooltip.as_deref().map_or(0, java_string_hash),
        ]);
        self.integer
            .map_or(suggestion, |value| java_hash([suggestion, value]))
    }

    pub fn expand(&self, command: &str, range: StringRange) -> Option<Self> {
        if range == self.range {
            return Some(self.clone());
        }
        let command: Vec<_> = command.encode_utf16().collect();
        let expanded = self.expand_text_utf16(&command, range)?;
        Some(Self::new(
            range,
            String::from_utf16_lossy(&expanded),
            self.tooltip.clone(),
        ))
    }

    /// Returns the expanded replacement text as Java UTF-16 code units.
    pub fn expand_text_utf16(&self, command: &[u16], range: StringRange) -> Option<Vec<u16>> {
        let mut expanded = Vec::new();
        if range.start < self.range.start {
            expanded.extend(command.get(range.start..self.range.start)?);
        }
        expanded.extend(self.text.encode_utf16());
        if range.end > self.range.end {
            expanded.extend(command.get(self.range.end..range.end)?);
        }
        Some(expanded)
    }
}

fn java_hash(values: impl IntoIterator<Item = i32>) -> i32 {
    values.into_iter().fold(1_i32, |hash, value| {
        hash.wrapping_mul(31).wrapping_add(value)
    })
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn simple_fold(c: char) -> char {
    // JDK 25 uses Unicode 16. These capitals acquired case mappings in
    // Unicode 17, so they retain their original code points in Brigadier.
    if matches!(c, '\u{a7ce}' | '\u{a7d2}' | '\u{a7d4}' | '\u{a7dd}' | '\u{a7e2}'
        | '\u{ab6c}'..='\u{ab6d}' | '\u{16ea0}'..='\u{16eb8}'
        | '\u{1df40}' | '\u{1df48}' | '\u{1df4a}' | '\u{1df4d}' | '\u{1df51}'
        | '\u{1df68}' | '\u{1df6a}' | '\u{1df6c}' | '\u{1df6e}' | '\u{1df72}'
        | '\u{1df74}' | '\u{1df76}' | '\u{1df78}' | '\u{1df7a}' | '\u{1df7c}' | '\u{1df7e}')
    {
        return c;
    }
    let upper = match c {
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
            char::from_u32(u32::from(c) + 8).unwrap()
        }
        '\u{1fb3}' => '\u{1fbc}',
        '\u{1fc3}' => '\u{1fcc}',
        '\u{1ff3}' => '\u{1ffc}',
        _ => {
            let mut uppercase = c.to_uppercase();
            let first = uppercase.next().unwrap();
            if uppercase.next().is_none() { first } else { c }
        }
    };
    if upper == '\u{130}' {
        'i'
    } else {
        upper.to_lowercase().next().unwrap()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Suggestions {
    pub range: StringRange,
    pub values: Vec<Suggestion>,
}

impl Suggestions {
    pub fn create(input: &str, suggestions: impl IntoIterator<Item = Suggestion>) -> Self {
        let suggestions: Vec<_> = suggestions.into_iter().collect();
        let Some(start) = suggestions.iter().map(|value| value.range.start).min() else {
            return Self::default();
        };
        let end = suggestions
            .iter()
            .map(|value| value.range.end)
            .max()
            .unwrap();
        let range = StringRange::new(start, end);
        let mut seen = HashSet::new();
        let mut values: Vec<_> = suggestions
            .into_iter()
            .filter_map(|value| value.expand(input, range))
            .filter(|value| seen.insert(value.clone()))
            .collect();
        if values.iter().any(|value| value.integer.is_some())
            && values.iter().any(|value| value.integer.is_none())
        {
            // Java's mixed comparisons can form cycles. Use stable insertion
            // ordering so Rust's total-order sort contract is respected.
            for index in 1..values.len() {
                let mut position = index;
                while position > 0
                    && values[position].compare_ignore_case(&values[position - 1]) == Ordering::Less
                {
                    values.swap(position, position - 1);
                    position -= 1;
                }
            }
        } else {
            values.sort_by(Suggestion::compare_ignore_case);
        }
        Self { range, values }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_comparison_uses_text_and_integer_pairs_use_value() {
        let range = StringRange::new(0, 1);
        let i = |value| IntegerSuggestion::new(range, value, None);
        assert_eq!(i(-2).value(), -2);
        let suggestions = Suggestions::create(
            "x",
            [
                i(10).into(),
                i(2).into(),
                Suggestion::new(range, "Beta", None),
                i(-2).into(),
                Suggestion::new(range, "alpha", None),
                Suggestion::new(range, "!", None),
            ],
        );
        let texts: Vec<_> = suggestions
            .values
            .iter()
            .map(|value| value.text.as_str())
            .collect();
        assert_eq!(texts, ["!", "-2", "2", "10", "alpha", "Beta"]);
        assert_eq!(suggestions.values[1].apply("xy").as_deref(), Some("-2y"));
        let text = Suggestion::new(range, "1", None);
        assert_eq!(i(10).as_suggestion().compare(&text), Ordering::Greater);
    }

    #[test]
    fn text_comparison_uses_java_case_mapping_and_utf16_natural_order() {
        let suggest = |text| Suggestion::new(StringRange::default(), text, None);
        assert_eq!(
            suggest("İ").compare_ignore_case(&suggest("i")),
            Ordering::Equal
        );
        assert_eq!(suggest("😀").compare(&suggest("\u{e000}")), Ordering::Less);
        assert_eq!(
            suggest("😀").compare_ignore_case(&suggest("\u{e000}")),
            Ordering::Greater
        );
        assert_eq!(
            suggest("\u{a7ce}").compare_ignore_case(&suggest("\u{a7cf}")),
            Ordering::Less
        );
    }

    #[test]
    fn expanding_integer_produces_text_and_positions_use_utf16() {
        let value = IntegerSuggestion::new(StringRange::new(2, 3), 2, None);
        let expanded = value
            .as_suggestion()
            .expand("😀x tail", StringRange::new(0, 3))
            .unwrap();
        assert_eq!(expanded.text, "😀2");
        assert_eq!(expanded.apply("😀x tail").as_deref(), Some("😀2 tail"));
        assert_eq!(expanded.compare(value.as_suggestion()), Ordering::Greater);
        assert_eq!(
            value
                .as_suggestion()
                .expand("", value.as_suggestion().range),
            Some(value.into())
        );
    }

    #[test]
    fn substring_operations_preserve_unpaired_utf16_units() {
        let input = [0xd83d, 0xde00, 120];
        let suggestion = Suggestion::new(StringRange::new(1, 2), "!", Some("tip".into()));
        assert_eq!(suggestion.apply_utf16(&input), Some(vec![0xd83d, 33, 120]));
        assert_eq!(
            suggestion.expand_text_utf16(&input, StringRange::new(0, 3)),
            Some(vec![0xd83d, 33, 120])
        );
        assert_eq!(
            suggestion.expand_text_utf16(&input, StringRange::new(0, 4)),
            None
        );
        assert_eq!(
            Suggestion::new(StringRange::new(4, 5), "", None).apply_utf16(&input),
            None
        );
        assert_eq!(
            Suggestion::new(StringRange::new(1, 8), "!", None).apply_utf16(&input),
            Some(vec![0xd83d, 33])
        );
    }

    #[test]
    fn java_equality_hash_and_display_include_range_and_tooltip() {
        let range = StringRange::new(0, 1);
        let text = Suggestion::new(range, "2", None);
        let integer = IntegerSuggestion::new(range, 2, None);
        assert!(text.java_equals(integer.as_suggestion()));
        assert!(!integer.as_suggestion().java_equals(&text));
        assert_eq!(text.java_hash_code(), 955_823);
        assert_eq!(integer.as_suggestion().java_hash_code(), 29_631_476);
        assert_eq!(
            text.to_string(),
            "Suggestion{range=StringRange{start=0, end=1}, text='2', tooltip='null'}"
        );
        assert_eq!(
            integer.to_string(),
            "IntegerSuggestion{value=2, range=StringRange{start=0, end=1}, text='2', tooltip='null'}"
        );
        assert!(!text.java_equals(&Suggestion::new(range, "2", Some("2".into()))));
    }
}
