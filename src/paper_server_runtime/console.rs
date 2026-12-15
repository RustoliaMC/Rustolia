use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandNode {
    pub range: Range<usize>,
    pub literal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLine<'a> {
    pub line: &'a str,
    pub cursor: usize,
    pub word_index: usize,
    pub word_cursor: usize,
    pub words: Vec<&'a str>,
}

pub fn parse_line<'a>(
    line: &'a str,
    cursor: usize,
    nodes: &[CommandNode],
    consumed: usize,
) -> Option<ParsedLine<'a>> {
    if !line.is_char_boundary(cursor) {
        return None;
    }
    let mut words = Vec::new();
    let mut current = None;
    for node in nodes {
        let word = line.get(node.range.clone())?;
        if current.is_none() && (node.range.start..=node.range.end).contains(&cursor) {
            current = Some((words.len(), cursor - node.range.start));
        }
        words.push(word);
    }
    let remaining = line.get(consumed..)?;
    if !remaining.is_empty() {
        let blank = remaining.chars().all(char::is_whitespace);
        current.get_or_insert((
            words.len(),
            if blank {
                0
            } else {
                cursor.saturating_sub(consumed)
            },
        ));
        words.push(if blank { "" } else { remaining });
    }
    let (word_index, word_cursor) = current.unwrap_or_else(|| {
        words.push("");
        (words.len() - 1, 0)
    });
    Some(ParsedLine {
        line,
        cursor,
        word_index,
        word_cursor,
        words,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    Cyan,
    Yellow,
    Green,
    Magenta,
    Blue,
    Red,
}

pub fn highlight<'a>(
    line: &'a str,
    loaded: bool,
    last_context: &[CommandNode],
) -> Option<Vec<(&'a str, Style)>> {
    if !loaded {
        return Some(vec![(line, Style::Red)]);
    }
    let mut spans = Vec::new();
    let mut end = 0;
    let colors = [
        Style::Cyan,
        Style::Yellow,
        Style::Green,
        Style::Magenta,
        Style::Blue,
    ];
    let mut next = colors.into_iter().cycle();
    for node in last_context {
        if node.range.start >= line.len() {
            break;
        }
        let gap = line.get(end..node.range.start)?;
        if !gap.is_empty() {
            spans.push((gap, Style::Plain));
        }
        end = node.range.end.min(line.len());
        let text = line.get(node.range.start..end)?;
        spans.push((
            text,
            if node.literal {
                Style::Plain
            } else {
                next.next()?
            },
        ));
    }
    if end < line.len() {
        spans.push((line.get(end..)?, Style::Red));
    }
    Some(spans)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate<T> {
    pub text: String,
    pub tooltip: Option<T>,
}

pub struct Suggestion<T> {
    pub start: usize,
    pub candidate: Candidate<T>,
}

pub fn complete<T: Clone>(
    line: &str,
    start: usize,
    loaded: bool,
    brigadier: &[Suggestion<T>],
    existing: &[Candidate<T>],
) -> Vec<Candidate<T>> {
    if !loaded {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for suggestion in brigadier
        .iter()
        .filter(|suggestion| !suggestion.candidate.text.is_empty())
    {
        if let Some(prefix) = line.get(start..suggestion.start) {
            candidates.push(Candidate {
                text: format!("{prefix}{}", suggestion.candidate.text),
                tooltip: suggestion.candidate.tooltip.clone(),
            });
        }
    }
    candidates.extend(
        existing
            .iter()
            .filter(|candidate| {
                !candidate.text.is_empty()
                    && !brigadier
                        .iter()
                        .any(|suggestion| suggestion.candidate.text == candidate.text)
            })
            .cloned(),
    );
    candidates
}

pub trait ConsoleHost {
    fn is_running(&self) -> bool;
    fn is_stopped(&self) -> bool;
    fn handle_input(&mut self, line: &str);
    fn illegal_input(&mut self, character: char);
    fn halt(&mut self, wait: bool);
}

pub struct PaperConsole;

impl PaperConsole {
    pub fn is_running(host: &impl ConsoleHost) -> bool {
        !host.is_stopped() && host.is_running()
    }

    pub fn run_command(host: &mut impl ConsoleHost, input: &str) {
        // Java String.lines splits on CR, LF, and CRLF.
        for line in input.split(['\r', '\n']).filter(|line| !line.is_empty()) {
            match line
                .chars()
                .find(|&c| c < ' ' || matches!(c, '§' | '\u{7f}'))
            {
                Some(character) => host.illegal_input(character),
                None => host.handle_input(line),
            }
        }
    }

    pub fn shutdown(host: &mut impl ConsoleHost) {
        host.halt(false);
    }
}

pub fn preserve_brigadier_candidates<T>(group: &[T], is_brigadier: impl FnMut(&T) -> bool) -> bool {
    group.iter().all(is_brigadier)
}
