//! Paper's stripAnsi formatter removes ESC + '[' + ASCII digits/semicolons
//! followed by one other character, limited to the newly formatted suffix.

pub fn strip_ansi(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut remaining = text;
    while let Some(start) = remaining.find("\u{1b}[") {
        result.push_str(&remaining[..start]);
        let after = &remaining[start + 2..];
        let arguments = after.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == ';');
        let Some(terminator) = arguments.chars().next() else {
            result.push_str(&remaining[start..]);
            return result;
        };
        remaining = &arguments[terminator.len_utf8()..];
    }
    result.push_str(remaining);
    result
}

pub struct StripAnsiConverter<F>(F);

impl<F> StripAnsiConverter<F> {
    pub fn new<T>(options: &[T], parse: impl FnOnce(&T) -> F) -> Option<Self> {
        let [option] = options else { return None };
        Some(Self(parse(option)))
    }

    pub fn format<E>(&self, event: &E, output: &mut String)
    where
        F: Fn(&E, &mut String),
    {
        let mut suffix = String::new();
        self.0(event, &mut suffix);
        output.push_str(&strip_ansi(&suffix));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_exact_java_pattern_and_keeps_unterminated_suffix() {
        assert_eq!(
            strip_ansi("a\u{1b}[31;1mred\u{1b}[0m\u{1b}[27"),
            "ared\u{1b}[27"
        );
        assert_eq!(strip_ansi("\u{1b}[?25l"), "25l");
        assert_eq!(strip_ansi("\u{1b}]0;x\u{7}"), "\u{1b}]0;x\u{7}");
        let converter = StripAnsiConverter::new(&["%m"], |_| {
            |event: &&str, out: &mut String| out.push_str(event)
        })
        .unwrap();
        let mut output = String::from("\u{1b}[32m");
        converter.format(&"\u{1b}[31mmessage", &mut output);
        assert_eq!(output, "\u{1b}[32mmessage");
    }
}
