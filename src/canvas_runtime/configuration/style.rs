use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style(Vec<Comment>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comment {
    Literal(String),
    WordWrap(String),
    BlankLine,
    EnumDoc(Vec<(String, String)>),
    DeferredEnumDoc(EnumDescriptor),
    EndLine,
}

type EnumRows = Vec<(String, String)>;

/// An enum descriptor that is evaluated each time the style is compiled.
#[derive(Clone)]
pub struct EnumDescriptor(Arc<dyn Fn() -> EnumRows + Send + Sync>);

impl fmt::Debug for EnumDescriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnumDescriptor").finish_non_exhaustive()
    }
}

impl PartialEq for EnumDescriptor {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for EnumDescriptor {}

impl Style {
    pub fn create() -> Self {
        Self::default()
    }

    pub fn wrap(parts: &[&str]) -> Self {
        let mut style = Self::create();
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

    pub fn define_enum_with<E: Send + Sync + 'static>(
        &mut self,
        values: impl IntoIterator<Item = (String, E)>,
        describe: impl Fn(&E) -> String + Send + Sync + 'static,
    ) -> &mut Self {
        let values: Vec<_> = values.into_iter().collect();
        let descriptor = EnumDescriptor(Arc::new(move || {
            values
                .iter()
                .map(|(name, value)| (name.clone(), describe(value)))
                .collect()
        }));
        self.0.push(Comment::DeferredEnumDoc(descriptor));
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

    pub fn compile(&self, limit: impl TryInto<usize>) -> Vec<String> {
        let limit = limit.try_into().unwrap_or(0);
        let mut lines = Vec::new();
        let mut line = String::new();
        for instruction in &self.0 {
            match instruction {
                Comment::Literal(text) => line.push_str(text),
                Comment::WordWrap(text) => {
                    for word in text
                        .split(|ch| matches!(ch, ' ' | '\t'..='\r'))
                        .filter(|word| !word.is_empty())
                    {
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
                    compile_enum(values, &mut lines);
                }
                Comment::DeferredEnumDoc(descriptor) => {
                    flush(&mut lines, &mut line);
                    compile_enum(&(descriptor.0)(), &mut lines);
                }
                Comment::EndLine => flush(&mut lines, &mut line),
            }
        }
        flush(&mut lines, &mut line);
        lines
    }
}

fn compile_enum(values: &[(String, String)], lines: &mut Vec<String>) {
    lines.push("Possible values(can be lowercase):".into());
    lines.extend(
        values
            .iter()
            .map(|(name, desc)| format!(" - {name} - {desc}")),
    );
}

fn flush(lines: &mut Vec<String>, line: &mut String) {
    if !line.is_empty() {
        lines.push(std::mem::take(line));
    }
}
