use super::{YamlDocument, YamlEntry, YamlMapping, YamlValue};
use serde_saphyr::granit_parser::{Event, Parser, Span, StrInput};
use std::collections::HashMap;
use std::io;

pub(super) fn compose(source: &str) -> io::Result<Option<YamlDocument>> {
    let source = source.trim_start_matches('\u{feff}');
    let lines: Vec<_> = source.lines().collect();
    let prefix = lines
        .iter()
        .take_while(|line| comment_or_blank(line))
        .count();
    let header_end = lines[..prefix]
        .iter()
        .rposition(|line| line.trim().is_empty())
        .map_or(0, |index| index + 1);

    let mut composer = Composer {
        parser: Parser::new_from_str(source),
        lines: &lines,
        header_end,
        anchors: HashMap::new(),
        remaining: 100_000,
    };
    let (Event::StreamStart { .. }, _) = composer.next()? else {
        return Err(invalid("Expected YAML stream"));
    };
    match composer.next()? {
        (Event::StreamEnd { .. }, _) => {
            if !lines.iter().any(|line| line.trim_start().starts_with('#')) {
                return Ok(None);
            }
            return Ok(Some(YamlDocument {
                leading_comments: join_lines(&lines),
                comment_only: true,
                ..YamlDocument::new(YamlValue::Mapping(YamlMapping::default()))
            }));
        }
        (Event::DocumentStart { .. }, _) => {}
        _ => return Err(invalid("Expected YAML document")),
    }
    let (event, span) = composer.next()?;
    let root = composer.node(event, span, 0)?.value;
    if !matches!(composer.next()?.0, Event::DocumentEnd { .. }) {
        return Err(invalid("Expected end of YAML document"));
    }
    if !matches!(composer.next()?.0, Event::StreamEnd { .. }) {
        return Err(invalid("Expected a single YAML document"));
    }

    let suffix_start = lines
        .iter()
        .rposition(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map_or(lines.len(), |index| index + 1);

    Ok(Some(YamlDocument {
        root,
        leading_comments: join_lines(&lines[..header_end]),
        trailing_comments: join_lines(&lines[suffix_start..]),
        comment_only: false,
    }))
}

struct Composer<'a, 'lines> {
    parser: Parser<'a, StrInput<'a>>,
    lines: &'lines [&'a str],
    header_end: usize,
    anchors: HashMap<usize, Node>,
    remaining: usize,
}

#[derive(Clone)]
struct Node {
    value: YamlValue,
    scalar_key: Option<String>,
    end: Span,
    nodes: usize,
}

impl<'a> Composer<'a, '_> {
    fn next(&mut self) -> io::Result<(Event<'a>, Span)> {
        self.parser
            .next_event()
            .ok_or_else(|| invalid("Unexpected end of YAML"))?
            .map_err(|error| invalid(error.to_string()))
    }

    fn spend(&mut self, nodes: usize) -> io::Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(nodes)
            .ok_or_else(|| invalid("YAML node limit exceeded"))?;
        Ok(())
    }

    fn node(&mut self, event: Event<'a>, start: Span, depth: usize) -> io::Result<Node> {
        if depth >= 64 {
            return Err(invalid("YAML nesting limit exceeded"));
        }
        self.spend(1)?;
        let mut nodes = 1;
        let (value, scalar_key, anchor, end) = match event {
            Event::Scalar {
                value,
                style,
                anchor_id,
                tag,
                ..
            } => {
                let explicit_string = tag.is_some_and(|tag| tag.is_yaml_core_schema_tag("str"));
                let decoded = if style.is_plain() && !explicit_string {
                    plain(&value)
                } else {
                    YamlValue::String(value.to_string())
                };
                (decoded, Some(value.into_owned()), anchor_id, start)
            }
            Event::SequenceStart { anchor_id, .. } => {
                let mut values = Vec::new();
                let end = loop {
                    let (event, span) = self.next()?;
                    if matches!(event, Event::SequenceEnd { .. }) {
                        break span;
                    }
                    let node = self.node(event, span, depth + 1)?;
                    nodes += node.nodes;
                    values.push(node.value);
                };
                (YamlValue::Sequence(values), None, anchor_id, end)
            }
            Event::MappingStart { anchor_id, .. } => {
                let mut values = Vec::new();
                let end = loop {
                    let (event, span) = self.next()?;
                    if matches!(event, Event::MappingEnd { .. }) {
                        break span;
                    }
                    let key = self.node(event, span, depth + 1)?;
                    let (event, value_start) = self.next()?;
                    let value = self.node(event, value_start, depth + 1)?;
                    let inline = self.inline_comment(key.end, value.end);
                    nodes += key.nodes + value.nodes;
                    let mut entry = if let Some(name) = key.scalar_key {
                        YamlEntry::new(name, value.value)
                    } else {
                        YamlEntry::with_complex_key(key.value, value.value).map_err(invalid)?
                    };
                    entry.comments = self.block_comments(span);
                    entry.inline_comment = inline;
                    values.push(entry);
                };
                (
                    YamlValue::Mapping(YamlMapping(values)),
                    None,
                    anchor_id,
                    end,
                )
            }
            Event::Alias { anchor_id, .. } => {
                let nodes = self
                    .anchors
                    .get(&anchor_id)
                    .ok_or_else(|| invalid("Recursive or unresolved YAML alias"))?
                    .nodes;
                self.spend(nodes - 1)?;
                let mut alias = self.anchors[&anchor_id].clone();
                alias.end = start;
                return Ok(alias);
            }
            _ => return Err(invalid("Expected YAML node")),
        };
        let node = Node {
            value,
            scalar_key,
            end,
            nodes,
        };
        if anchor != 0 {
            self.spend(nodes)?;
            self.anchors.insert(anchor, node.clone());
        }
        Ok(node)
    }

    fn block_comments(&self, span: Span) -> Vec<String> {
        let index = span.start.line().saturating_sub(1).min(self.lines.len());
        if index <= self.header_end {
            return Vec::new();
        }
        let mut comments: Vec<_> = self.lines[self.header_end..index]
            .iter()
            .rev()
            .map_while(|line| {
                let text = line.trim_start();
                if line.len() - text.len() == span.start.col() {
                    text.strip_prefix('#')
                        .map(|text| text.strip_prefix(' ').unwrap_or(text).to_owned())
                } else {
                    None
                }
            })
            .collect();
        comments.reverse();
        comments
    }

    fn inline_comment(&self, key: Span, value: Span) -> Option<String> {
        let line = self.lines.get(key.end.line().checked_sub(1)?)?;
        let suffix = line.chars().skip(key.end.col()).collect::<String>();
        let after_key = suffix.trim_start().strip_prefix(':').unwrap_or_default();
        if after_key.trim_start().starts_with('#') {
            return Some(comment_suffix(after_key));
        }
        if key.end.line() == value.end.line() && value.end.col() > key.end.col() {
            let suffix = line.chars().skip(value.end.col()).collect::<String>();
            if suffix.trim_start().starts_with('#') {
                return Some(comment_suffix(&suffix));
            }
        }
        None
    }
}

fn comment_suffix(suffix: &str) -> String {
    if suffix.starts_with(char::is_whitespace) {
        suffix.into()
    } else {
        format!(" {suffix}")
    }
}

fn plain(text: &str) -> YamlValue {
    match text {
        "" => return YamlValue::Null,
        ".NaN" | ".nan" | ".NAN" => return YamlValue::Float(f64::NAN),
        ".Inf" | ".inf" | ".INF" | "+.Inf" | "+.inf" | "+.INF" => {
            return YamlValue::Float(f64::INFINITY);
        }
        "-.Inf" | "-.inf" | "-.INF" => return YamlValue::Float(f64::NEG_INFINITY),
        _ => {}
    }
    let options = serde_saphyr::options! { legacy_octal_numbers: true };
    match serde_saphyr::from_str_with_options::<serde_json::Value>(text, options) {
        Ok(serde_json::Value::Null) => YamlValue::Null,
        Ok(serde_json::Value::Bool(value)) => YamlValue::Bool(value),
        Ok(serde_json::Value::Number(value)) => value
            .as_i64()
            .map(YamlValue::Integer)
            .or_else(|| value.as_f64().map(YamlValue::Float))
            .unwrap_or_else(|| YamlValue::String(text.into())),
        _ => YamlValue::String(text.into()),
    }
}

fn comment_or_blank(line: &str) -> bool {
    line.trim().is_empty() || line.trim_start().starts_with('#')
}

fn join_lines(lines: &[&str]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

fn invalid(error: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.into())
}
