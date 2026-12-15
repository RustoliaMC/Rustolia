use std::cmp::Ordering;
use std::collections::HashSet;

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
        let mut input: Vec<_> = input.encode_utf16().collect();
        input.get(self.range.start..self.range.end)?;
        input.splice(self.range.start..self.range.end, self.text.encode_utf16());
        Some(String::from_utf16_lossy(&input))
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        self.compare_with(other, |a, b| a.encode_utf16().cmp(b.encode_utf16()))
    }

    pub fn compare_ignore_case(&self, other: &Self) -> Ordering {
        self.compare_with(other, |a, b| {
            a.chars().map(simple_fold).cmp(b.chars().map(simple_fold))
        })
    }

    fn compare_with(&self, other: &Self, text: impl FnOnce(&str, &str) -> Ordering) -> Ordering {
        match (self.integer, other.integer) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => text(&self.text, &other.text),
        }
    }

    pub fn expand(&self, command: &str, range: StringRange) -> Option<Self> {
        if range == self.range {
            return Some(self.clone());
        }
        let command: Vec<_> = command.encode_utf16().collect();
        let mut expanded = Vec::new();
        if range.start < self.range.start {
            expanded.extend(command.get(range.start..self.range.start)?);
        }
        expanded.extend(self.text.encode_utf16());
        if range.end > self.range.end {
            expanded.extend(command.get(self.range.end..range.end)?);
        }
        Some(Self::new(
            range,
            String::from_utf16_lossy(&expanded),
            self.tooltip.clone(),
        ))
    }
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
    let mut uppercase = c.to_uppercase();
    let first = uppercase.next().unwrap();
    let upper = if uppercase.next().is_none() { first } else { c };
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
        values.sort_by(Suggestion::compare_ignore_case);
        Self { range, values }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_sort_is_numeric_then_case_insensitive_text() {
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
            ],
        );
        let texts: Vec<_> = suggestions
            .values
            .iter()
            .map(|value| value.text.as_str())
            .collect();
        assert_eq!(texts, ["-2", "2", "10", "alpha", "Beta"]);
        assert_eq!(suggestions.values[0].apply("xy").as_deref(), Some("-2y"));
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
    }
}
