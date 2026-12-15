#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style(Vec<Comment>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comment {
    Literal(String),
    WordWrap(String),
    BlankLine,
    EnumDoc(Vec<(String, String)>),
    EndLine,
}

impl Style {
    pub fn wrap(parts: &[&str]) -> Self {
        let mut style = Self::default();
        style.word_wrap(parts).end_line();
        style
    }

    pub fn literal(&mut self, text: impl Into<String>) -> &mut Self {
        self.0.push(Comment::Literal(text.into()));
        self
    }

    pub fn word_wrap(&mut self, parts: &[&str]) -> &mut Self {
        self.0.push(Comment::WordWrap(parts.join(" ")));
        self
    }

    pub fn blank(&mut self) -> &mut Self {
        self.0.push(Comment::BlankLine);
        self
    }

    pub fn define_enum(&mut self, values: impl IntoIterator<Item = (String, String)>) -> &mut Self {
        self.0.push(Comment::EnumDoc(values.into_iter().collect()));
        self
    }

    pub fn end_line(&mut self) -> &mut Self {
        self.0.push(Comment::EndLine);
        self
    }

    pub fn append(&mut self, other: Self) -> &mut Self {
        self.0.extend(other.0);
        self
    }

    pub fn compile(&self, limit: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for instruction in &self.0 {
            match instruction {
                Comment::Literal(text) => line.push_str(text),
                Comment::WordWrap(text) => {
                    for word in text.split_ascii_whitespace() {
                        if !line.is_empty() {
                            if line.encode_utf16().count() + 1 + word.encode_utf16().count() > limit
                            {
                                flush(&mut lines, &mut line);
                            } else {
                                line.push(' ');
                            }
                        }
                        line.push_str(word);
                    }
                }
                Comment::BlankLine => {
                    flush(&mut lines, &mut line);
                    lines.push(String::new());
                }
                Comment::EnumDoc(values) => {
                    flush(&mut lines, &mut line);
                    lines.push("Possible values(can be lowercase):".into());
                    lines.extend(
                        values
                            .iter()
                            .map(|(name, desc)| format!(" - {name} - {desc}")),
                    );
                }
                Comment::EndLine => flush(&mut lines, &mut line),
            }
        }
        flush(&mut lines, &mut line);
        lines
    }
}

fn flush(lines: &mut Vec<String>, line: &mut String) {
    if !line.is_empty() {
        lines.push(std::mem::take(line));
    }
}
