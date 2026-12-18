use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub(super) struct Pattern(Expr);

#[derive(Clone, Debug)]
enum Expr {
    Atom(Atom),
    Sequence(Vec<Self>),
    Choice(Vec<Self>),
    Repeat(Box<Self>, usize, Option<usize>),
    LookAround(Box<Self>, LookDirection, bool),
}

#[derive(Clone, Debug)]
enum LookDirection {
    Ahead,
    Behind,
}

#[derive(Clone, Debug)]
enum Atom {
    Char(char, bool),
    Dot(bool),
    PathChar,
    Class(CharClass),
    Start(bool),
    End { multiline: bool, absolute: bool },
    LineBreak,
    WordBoundary(bool),
}

#[derive(Clone, Debug, Default)]
struct CharClass {
    terms: Vec<ClassTerm>,
    negated: bool,
    insensitive: bool,
    path_segment: bool,
}

#[derive(Clone, Debug)]
enum ClassTerm {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
    HorizontalSpace(bool),
    VerticalSpace(bool),
}

impl ClassTerm {
    fn matches(&self, c: char) -> bool {
        match *self {
            Self::Range(lo, hi) => (lo..=hi).contains(&c),
            Self::Digit(positive) => c.is_ascii_digit() == positive,
            Self::Word(positive) => word(c) == positive,
            Self::Space(positive) => {
                matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r') == positive
            }
            Self::HorizontalSpace(positive) => {
                matches!(
                    c,
                    ' ' | '\t' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'
                        ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
                ) == positive
            }
            Self::VerticalSpace(positive) => {
                (line_break(c) || matches!(c, '\x0b' | '\x0c')) == positive
            }
        }
    }
}

impl CharClass {
    fn matches(&self, c: char) -> bool {
        (!self.path_segment || c != '/')
            && (self.terms.iter().any(|term| {
                term.matches(c)
                    || (self.insensitive
                        && (term.matches(c.to_ascii_lowercase())
                            || term.matches(c.to_ascii_uppercase())))
            }) != self.negated)
    }
}

fn line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}
fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

impl Atom {
    fn step(&self, text: &[char], i: usize) -> Option<usize> {
        let current = text.get(i).copied();
        let previous = i.checked_sub(1).and_then(|j| text.get(j).copied());
        match *self {
            Self::Start(multiline) => {
                let after_line_break = previous.is_some_and(line_break)
                    && !(previous == Some('\r') && current == Some('\n'));
                (i == 0 || (multiline && i < text.len() && after_line_break)).then_some(i)
            }
            Self::End {
                multiline,
                absolute,
            } => {
                let before_line_break = current.is_some_and(line_break)
                    && !(previous == Some('\r') && current == Some('\n'));
                let final_line_break = i + 1 == text.len() || text.get(i..) == Some(&['\r', '\n']);
                (i == text.len()
                    || (!absolute && before_line_break && (multiline || final_line_break)))
                    .then_some(i)
            }
            Self::LineBreak => {
                if text.get(i..i + 2) == Some(&['\r', '\n']) {
                    Some(i + 2)
                } else {
                    current
                        .filter(|&c| ClassTerm::VerticalSpace(true).matches(c))
                        .map(|_| i + 1)
                }
            }
            Self::WordBoundary(positive) => {
                ((previous.is_some_and(word) != current.is_some_and(word)) == positive).then_some(i)
            }
            Self::Char(expected, insensitive) => current
                .filter(|c| *c == expected || (insensitive && c.eq_ignore_ascii_case(&expected)))
                .map(|_| i + 1),
            Self::Dot(all) => current.filter(|&c| all || !line_break(c)).map(|_| i + 1),
            Self::PathChar => current.filter(|&c| c != '/').map(|_| i + 1),
            Self::Class(ref class) => current.filter(|&c| class.matches(c)).map(|_| i + 1),
        }
    }
}

impl Expr {
    fn endpoints(
        &self,
        text: &[char],
        initial: BTreeSet<usize>,
        budget: &mut usize,
    ) -> Option<BTreeSet<usize>> {
        if initial.is_empty() {
            return Some(initial);
        }
        *budget = budget.checked_sub(initial.len())?;
        let result = match self {
            Self::Atom(atom) => initial
                .into_iter()
                .filter_map(|i| atom.step(text, i))
                .collect(),
            Self::Sequence(items) => items.iter().try_fold(initial, |positions, expr| {
                expr.endpoints(text, positions, budget)
            })?,
            Self::Choice(items) => {
                let mut result = BTreeSet::new();
                for expr in items {
                    result.extend(expr.endpoints(text, initial.clone(), budget)?);
                }
                result
            }
            Self::LookAround(expr, direction, positive) => {
                let mut result = BTreeSet::new();
                for i in initial {
                    let matched = match direction {
                        LookDirection::Ahead => {
                            !expr.endpoints(text, [i].into(), budget)?.is_empty()
                        }
                        LookDirection::Behind => {
                            let mut matched = false;
                            for start in (0..=i).rev() {
                                if expr.endpoints(text, [start].into(), budget)?.contains(&i) {
                                    matched = true;
                                    break;
                                }
                            }
                            matched
                        }
                    };
                    if matched == *positive {
                        result.insert(i);
                    }
                }
                result
            }
            Self::Repeat(expr, minimum, maximum) => {
                let mut positions = initial;
                let mut result = BTreeSet::new();
                let mut count = 0;
                loop {
                    if count >= *minimum {
                        result.extend(positions.iter().copied());
                    }
                    if positions.is_empty() || Some(count) == *maximum {
                        break;
                    }
                    let next = expr.endpoints(text, positions.clone(), budget)?;
                    if next == positions {
                        if count < *minimum {
                            result.extend(next);
                        }
                        break;
                    }
                    positions = next;
                    count += 1;
                }
                result
            }
        };
        Some(result)
    }
}

#[derive(Clone, Copy, Default)]
struct Flags {
    insensitive: bool,
    dot_all: bool,
    multiline: bool,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    flags: Flags,
}

impl Pattern {
    fn parser(text: &str) -> Option<Parser> {
        // Bounds expression depth and the work spent on hostile configuration.
        if text.len() > 4096 {
            return None;
        }
        Some(Parser {
            chars: text.chars().collect(),
            pos: 0,
            flags: Flags::default(),
        })
    }

    pub(super) fn regex(text: &str) -> Option<Self> {
        let mut parser = Self::parser(text)?;
        let expr = parser.regex_choice(0)?;
        (parser.peek().is_none()).then_some(Self(expr))
    }

    pub(super) fn glob(text: &str) -> Option<Self> {
        let mut parser = Self::parser(text)?;
        let expr = parser.glob_sequence(false)?;
        (parser.peek().is_none()).then_some(Self(expr))
    }

    pub(super) fn matches(&self, text: &str) -> bool {
        let text: Vec<_> = text.chars().collect();
        let mut budget = 1_000_000;
        self.0
            .endpoints(&text, [0].into(), &mut budget)
            .is_some_and(|ends| ends.contains(&text.len()))
    }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let value = self.peek()?;
        self.pos += 1;
        Some(value)
    }

    fn take(&mut self, token: char) -> bool {
        if self.peek() != Some(token) {
            return false;
        }
        self.pos += 1;
        true
    }

    fn regex_choice(&mut self, depth: usize) -> Option<Expr> {
        if depth > 64 {
            return None;
        }
        let mut branches = Vec::new();
        loop {
            let mut sequence = Vec::new();
            while self.peek().is_some_and(|c| c != ')' && c != '|') {
                sequence.push(self.regex_item(depth)?);
            }
            branches.push(Expr::Sequence(sequence));
            if !self.take('|') {
                break;
            }
        }
        Some(Expr::Choice(branches))
    }

    fn regex_item(&mut self, depth: usize) -> Option<Expr> {
        let token = self.next()?;
        let quoted = token == '\\' && self.peek() == Some('Q');
        let expr = match token {
            '(' => self.regex_group(depth)?,
            '[' => Expr::Atom(Atom::Class(self.character_class(false)?)),
            '.' => Expr::Atom(Atom::Dot(self.flags.dot_all)),
            '^' => Expr::Atom(Atom::Start(self.flags.multiline)),
            '$' => Expr::Atom(Atom::End {
                multiline: self.flags.multiline,
                absolute: false,
            }),
            '\\' => self.escape()?,
            '*' | '+' | '?' | '{' => return None,
            literal => Expr::Atom(Atom::Char(literal, self.flags.insensitive)),
        };
        let (min, max) = match self.peek() {
            Some('*') => {
                self.next();
                (0, None)
            }
            Some('+') => {
                self.next();
                (1, None)
            }
            Some('?') => {
                self.next();
                (0, Some(1))
            }
            Some('{') => {
                self.next();
                let min = self.number()?;
                let max = if self.take(',') {
                    self.number()
                } else {
                    Some(min)
                };
                if !self.take('}') || max.is_some_and(|max| max < min) {
                    return None;
                }
                (min, max)
            }
            _ => return Some(expr),
        };
        // Greedy and reluctant repetitions accept the same set of complete paths.
        self.take('?');
        // Reject possessive syntax until atomic matching is available.
        if self.peek() == Some('+') {
            return None;
        }
        if quoted {
            let Expr::Sequence(mut atoms) = expr else {
                return None;
            };
            let last = Box::new(atoms.pop()?);
            atoms.push(Expr::Repeat(last, min, max));
            return Some(Expr::Sequence(atoms));
        }
        Some(Expr::Repeat(Box::new(expr), min, max))
    }

    fn regex_group(&mut self, depth: usize) -> Option<Expr> {
        let saved_flags = self.flags;
        let mut look = None;
        if self.take('?') && !self.take(':') {
            if self.take('=') {
                look = Some((LookDirection::Ahead, true));
            } else if self.take('!') {
                look = Some((LookDirection::Ahead, false));
            } else if self.take('<') {
                let positive = match self.next()? {
                    '=' => true,
                    '!' => false,
                    _ => return None,
                };
                look = Some((LookDirection::Behind, positive));
            } else {
                let mut enabled = true;
                let mut flag_count = 0;
                while let Some(flag) = self.peek() {
                    match flag {
                        '-' if enabled => enabled = false,
                        'i' => self.flags.insensitive = enabled,
                        's' => self.flags.dot_all = enabled,
                        'm' => self.flags.multiline = enabled,
                        _ => break,
                    }
                    self.next();
                    if flag != '-' {
                        flag_count += 1;
                    }
                }
                if flag_count == 0 {
                    return None;
                }
                if self.take(')') {
                    return Some(Expr::Sequence(vec![]));
                }
                if !self.take(':') {
                    return None;
                }
            }
        }
        let group = self.regex_choice(depth + 1)?;
        self.flags = saved_flags;
        if !self.take(')') {
            return None;
        }
        Some(match look {
            Some((direction, positive)) => Expr::LookAround(Box::new(group), direction, positive),
            None => group,
        })
    }

    fn number(&mut self) -> Option<usize> {
        let mut count = self.peek()?.to_digit(10)? as usize;
        self.next();
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            count = count.checked_mul(10)?.checked_add(digit as usize)?;
            self.next();
        }
        Some(count)
    }

    fn escape(&mut self) -> Option<Expr> {
        let code = self.next()?;
        let atom = match code {
            'A' => Atom::Start(false),
            'z' | 'Z' => Atom::End {
                multiline: false,
                absolute: code == 'z',
            },
            'R' => Atom::LineBreak,
            'b' | 'B' => Atom::WordBoundary(code == 'b'),
            'Q' => {
                let mut seq = Vec::new();
                while let Some(c) = self.next() {
                    if c == '\\' && self.take('E') {
                        break;
                    }
                    seq.push(Expr::Atom(Atom::Char(c, self.flags.insensitive)));
                }
                return Some(Expr::Sequence(seq));
            }
            code => match self.escape_term(code)? {
                ClassTerm::Range(c, _) => Atom::Char(c, self.flags.insensitive),
                term => Atom::Class(CharClass {
                    terms: vec![term],
                    ..CharClass::default()
                }),
            },
        };
        Some(Expr::Atom(atom))
    }

    fn escape_term(&mut self, code: char) -> Option<ClassTerm> {
        let c = match code {
            'd' | 'D' => return Some(ClassTerm::Digit(code == 'd')),
            'w' | 'W' => return Some(ClassTerm::Word(code == 'w')),
            's' | 'S' => return Some(ClassTerm::Space(code == 's')),
            'h' | 'H' => return Some(ClassTerm::HorizontalSpace(code == 'h')),
            'v' | 'V' => return Some(ClassTerm::VerticalSpace(code == 'v')),
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            'f' => '\x0c',
            'a' => '\x07',
            'e' => '\x1b',
            'x' | 'u' => {
                let digits = if code == 'x' { 2 } else { 4 };
                let mut value = 0;
                for _ in 0..digits {
                    value = value * 16 + self.next()?.to_digit(16)?;
                }
                char::from_u32(value)?
            }
            c if !c.is_ascii_alphanumeric() => c,
            _ => return None,
        };
        Some(ClassTerm::Range(c, c))
    }

    fn class_term(&mut self, glob: bool) -> Option<ClassTerm> {
        let c = self.next()?;
        if !glob && c == '\\' {
            let code = self.next()?;
            self.escape_term(code)
        } else if (glob && c == '/')
            || (!glob && (c == '[' || (c == '&' && self.peek() == Some('&'))))
        {
            None
        } else {
            Some(ClassTerm::Range(c, c))
        }
    }

    fn character_class(&mut self, glob: bool) -> Option<CharClass> {
        let mut class = CharClass {
            negated: self.take(if glob { '!' } else { '^' }),
            insensitive: self.flags.insensitive,
            path_segment: glob,
            ..CharClass::default()
        };
        if glob && self.peek() == Some(']') {
            return None;
        }
        loop {
            if !class.terms.is_empty() && self.take(']') {
                return Some(class);
            }
            let item = self.class_term(glob)?;
            if self.peek() == Some('-') && self.chars.get(self.pos + 1) != Some(&']') {
                self.next();
                let (ClassTerm::Range(start, _), ClassTerm::Range(end, _)) =
                    (item, self.class_term(glob)?)
                else {
                    return None;
                };
                if start > end {
                    return None;
                }
                class.terms.push(ClassTerm::Range(start, end));
            } else {
                class.terms.push(item);
            }
        }
    }

    fn glob_sequence(&mut self, group: bool) -> Option<Expr> {
        let mut seq = Vec::new();
        while let Some(c) = self.peek() {
            if group && matches!(c, ',' | '}') {
                break;
            }
            self.next();
            let expr = match c {
                '*' => {
                    let atom = if self.take('*') {
                        Atom::Dot(false)
                    } else {
                        Atom::PathChar
                    };
                    Expr::Repeat(Box::new(Expr::Atom(atom)), 0, None)
                }
                '?' => Expr::Atom(Atom::PathChar),
                '[' => Expr::Atom(Atom::Class(self.character_class(true)?)),
                '\\' => Expr::Atom(Atom::Char(self.next()?, false)),
                '{' if !group => {
                    let mut choices = Vec::new();
                    loop {
                        choices.push(self.glob_sequence(true)?);
                        if self.take('}') {
                            break;
                        }
                        if !self.take(',') {
                            return None;
                        }
                    }
                    Expr::Choice(choices)
                }
                '{' => return None,
                _ => Expr::Atom(Atom::Char(c, false)),
            };
            seq.push(expr);
        }
        Some(Expr::Sequence(seq))
    }
}
