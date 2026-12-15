//! Legacy chat formatting and pagination.

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum ChatColor {
    Black = b'0',
    DarkBlue = b'1',
    DarkGreen = b'2',
    DarkAqua = b'3',
    DarkRed = b'4',
    DarkPurple = b'5',
    Gold = b'6',
    Gray = b'7',
    DarkGray = b'8',
    Blue = b'9',
    Green = b'a',
    Aqua = b'b',
    Red = b'c',
    LightPurple = b'd',
    Yellow = b'e',
    White = b'f',
    Magic = b'k',
    Bold = b'l',
    Strikethrough = b'm',
    Underline = b'n',
    Italic = b'o',
    Reset = b'r',
}

impl ChatColor {
    pub const COLOR_CHAR: char = '§';
    pub const ALL: [Self; 22] = [
        Self::Black,
        Self::DarkBlue,
        Self::DarkGreen,
        Self::DarkAqua,
        Self::DarkRed,
        Self::DarkPurple,
        Self::Gold,
        Self::Gray,
        Self::DarkGray,
        Self::Blue,
        Self::Green,
        Self::Aqua,
        Self::Red,
        Self::LightPurple,
        Self::Yellow,
        Self::White,
        Self::Magic,
        Self::Bold,
        Self::Strikethrough,
        Self::Underline,
        Self::Italic,
        Self::Reset,
    ];

    pub const fn code(self) -> char {
        self as u8 as char
    }
    pub const fn is_format(self) -> bool {
        matches!(self.code(), 'k'..='o')
    }
    pub const fn is_color(self) -> bool {
        matches!(self.code(), '0'..='9' | 'a'..='f')
    }

    pub fn by_char(code: char) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.code() == code)
    }

    fn is_legacy_code(code: char) -> bool {
        matches!(code.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r' | 'x')
    }

    pub fn translate_alternate_color_codes(alternate: char, input: &str) -> String {
        let mut chars: Vec<_> = input.chars().collect();
        for index in 0..chars.len().saturating_sub(1) {
            if chars[index] == alternate && Self::is_legacy_code(chars[index + 1]) {
                chars[index] = Self::COLOR_CHAR;
                chars[index + 1] = chars[index + 1].to_ascii_lowercase();
            }
        }
        chars.into_iter().collect()
    }

    pub fn strip_color(input: &str) -> String {
        let mut chars = input.chars().peekable();
        let mut result = String::new();
        while let Some(ch) = chars.next() {
            if ch == Self::COLOR_CHAR
                && chars.peek().is_some_and(|&code| Self::is_legacy_code(code))
            {
                chars.next();
            } else {
                result.push(ch);
            }
        }
        result
    }

    pub fn last_colors(input: &str) -> String {
        let chars: Vec<_> = input.chars().collect();
        let mut at = chars.len();
        let mut suffix = String::new();
        while at > 0 {
            at -= 1;
            if chars[at] != Self::COLOR_CHAR {
                continue;
            }
            if at >= 12 {
                let candidate = &chars[at - 12..];
                if candidate.len() >= 14
                    && candidate[0] == Self::COLOR_CHAR
                    && candidate[1] == 'x'
                    && candidate[2..14]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .all(|pair| pair[0] == Self::COLOR_CHAR && pair[1].is_ascii_hexdigit())
                {
                    let hex: String = candidate[..14].iter().collect();
                    suffix.insert_str(0, &hex);
                    break;
                }
            }
            if let Some(color) = chars.get(at + 1).and_then(|&code| Self::by_char(code)) {
                suffix.insert_str(0, &color.to_string());
                if color.is_color() || color == Self::Reset {
                    break;
                }
            }
        }
        suffix
    }
}

impl std::fmt::Display for ChatColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", Self::COLOR_CHAR, self.code())
    }
}

pub struct StringUtil;

impl StringUtil {
    pub fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
        fn uppercase(ch: char) -> char {
            let mut chars = ch.to_uppercase();
            let first = chars.next().unwrap_or(ch);
            if chars.next().is_some() { ch } else { first }
        }
        fn lowercase(ch: char) -> char {
            if ch == 'İ' {
                'i'
            } else {
                ch.to_lowercase().next().unwrap_or(ch)
            }
        }
        let mut chars = text.chars();
        prefix.chars().all(|expected| {
            chars.next().is_some_and(|actual| {
                actual == expected || lowercase(uppercase(actual)) == lowercase(uppercase(expected))
            })
        })
    }

    pub fn copy_partial_matches<T: AsRef<str>>(
        prefix: &str,
        inputs: impl IntoIterator<Item = T>,
        output: &mut impl Extend<T>,
    ) {
        output.extend(
            inputs
                .into_iter()
                .filter(|input| Self::starts_with_ignore_case(input.as_ref(), prefix)),
        );
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatPage {
    pub lines: Vec<String>,
    pub page_number: usize,
    pub total_pages: usize,
}

pub struct ChatPaginator;

impl ChatPaginator {
    pub const GUARANTEED_NO_WRAP_CHAT_PAGE_WIDTH: usize = 55;
    pub const AVERAGE_CHAT_PAGE_WIDTH: usize = 65;
    pub const OPEN_CHAT_PAGE_HEIGHT: usize = 20;
    pub const CLOSED_CHAT_PAGE_HEIGHT: usize = 10;
    pub const UNBOUNDED_PAGE_WIDTH: usize = i32::MAX as usize;
    pub const UNBOUNDED_PAGE_HEIGHT: usize = i32::MAX as usize;

    pub fn paginate(input: Option<&str>, page: usize) -> Option<ChatPage> {
        Self::paginate_with_size(
            input,
            page,
            Self::GUARANTEED_NO_WRAP_CHAT_PAGE_WIDTH,
            Self::CLOSED_CHAT_PAGE_HEIGHT,
        )
    }

    pub fn paginate_with_size(
        input: Option<&str>,
        page: usize,
        width: usize,
        height: usize,
    ) -> Option<ChatPage> {
        if page == 0 || width == 0 || height == 0 {
            return None;
        }
        let lines = Self::word_wrap(input, width);
        let total_pages = lines.len().div_ceil(height);
        let page_number = page.min(total_pages);
        let start = page_number.saturating_sub(1) * height;
        let lines = lines.into_iter().skip(start).take(height).collect();
        Some(ChatPage {
            lines,
            page_number,
            total_pages,
        })
    }

    pub fn word_wrap(input: Option<&str>, width: usize) -> Vec<String> {
        let input = input.unwrap_or_default();
        if width == 0 || (input.encode_utf16().count() <= width && !input.contains('\n')) {
            return vec![input.to_owned()];
        }
        let mut chars = input.chars().chain(std::iter::once(' '));
        let mut word = String::new();
        let mut line = String::new();
        let mut lines = Vec::new();
        let mut color_chars = 0;
        while let Some(ch) = chars.next() {
            if ch == ChatColor::COLOR_CHAR {
                let color = chars.next().and_then(ChatColor::by_char);
                match color {
                    Some(color) => {
                        word.push(ChatColor::COLOR_CHAR);
                        word.push(color.code());
                    }
                    None => word.push_str("null"),
                }
                color_chars += 2;
                continue;
            }
            if ch != ' ' && ch != '\n' {
                word.push(ch);
                continue;
            }
            let word_width = word.encode_utf16().count();
            let measured_width =
                (line.encode_utf16().count() + 1 + word_width).saturating_sub(color_chars);
            if line.is_empty() && word_width > width {
                lines.extend(split_word(&word, width));
            } else if measured_width > width {
                for part in split_word(&word, width) {
                    lines.push(std::mem::replace(&mut line, part));
                }
                color_chars = 0;
            } else {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&word);
                if measured_width == width {
                    lines.push(std::mem::take(&mut line));
                    color_chars = 0;
                }
            }
            word.clear();
            if ch == '\n' {
                lines.push(std::mem::take(&mut line));
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        for index in 1..lines.len() {
            let color = ChatColor::last_colors(&lines[index - 1]);
            lines[index].insert_str(0, &color);
        }
        lines
    }
}

fn split_word(word: &str, width: usize) -> Vec<String> {
    if word.is_empty() {
        return vec![String::new()];
    }
    let mut parts = Vec::new();
    let mut start = 0;
    let mut count = 0;
    for (index, ch) in word.char_indices() {
        if count == width {
            parts.push(word[start..index].to_owned());
            start = index;
            count = 0;
        }
        // Java's fixed-width lookbehind stops matching after the first segment
        // containing a line terminator or a supplementary code point.
        if ch.len_utf16() == 2 || matches!(ch, '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            break;
        }
        count += 1;
    }
    parts.push(word[start..].to_owned());
    parts
}
