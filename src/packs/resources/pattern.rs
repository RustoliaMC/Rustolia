use std::{
    collections::{BTreeSet, HashMap},
    io,
    iter::Peekable,
    str::Chars,
};

use crate::packs::invalid;

/// A regular expression over the ASCII alphabet used by resource identifiers.
#[derive(Clone, Debug)]
pub struct FilterPattern(Expression);

#[derive(Clone, Debug)]
enum Expression {
    Start,
    End,
    WordBoundary(bool),
    LookAhead(Box<Self>, bool),
    LookBehind(Box<Self>, bool),
    Class([bool; 128]),
    Sequence(Vec<Self>),
    Alternatives(Vec<Self>),
    Repeat(Box<Self>, usize, Option<usize>),
}

type Matches = BTreeSet<usize>;
type Memo = HashMap<(usize, usize), Matches>;

impl FilterPattern {
    pub fn new(pattern: &str) -> io::Result<Self> {
        let mut chars = pattern.chars().peekable();
        let parsed = expression(&mut chars, 0)?;
        if chars.next().is_some() {
            return Err(invalid("unmatched filter regex group"));
        }
        Ok(Self(parsed))
    }

    pub fn is_match(&self, value: &str) -> bool {
        let mut memo = Memo::new();
        (0..=value.len()).any(|start| !self.0.ends(value.as_bytes(), start, &mut memo).is_empty())
    }
}

impl Expression {
    fn ends(&self, input: &[u8], start: usize, memo: &mut Memo) -> Matches {
        let key = (std::ptr::from_ref(self) as usize, start);
        if let Some(ends) = memo.get(&key) {
            return ends.clone();
        }
        let ends = match self {
            Self::Start if start == 0 => BTreeSet::from([start]),
            Self::End if start == input.len() => BTreeSet::from([start]),
            Self::Class(class)
                if input.get(start).and_then(|b| class.get(usize::from(*b))) == Some(&true) =>
            {
                BTreeSet::from([start + 1])
            }
            Self::WordBoundary(positive) => {
                let left = start
                    .checked_sub(1)
                    .and_then(|previous| input.get(previous))
                    .is_some_and(word_byte);
                let right = input.get(start).is_some_and(word_byte);
                assertion((left != right) == *positive, start)
            }
            Self::LookAhead(term, positive) => {
                assertion(term.ends(input, start, memo).is_empty() != *positive, start)
            }
            Self::LookBehind(term, positive) => {
                let found =
                    (0..=start).any(|previous| term.ends(input, previous, memo).contains(&start));
                assertion(found == *positive, start)
            }
            Self::Alternatives(choices) => choices
                .iter()
                .flat_map(|choice| choice.ends(input, start, memo))
                .collect(),
            Self::Sequence(terms) => {
                terms
                    .iter()
                    .fold(BTreeSet::from([start]), |positions, term| {
                        positions
                            .into_iter()
                            .flat_map(|position| term.ends(input, position, memo))
                            .collect()
                    })
            }
            Self::Repeat(term, minimum, maximum) => {
                let mut positions = BTreeSet::from([start]);
                let mut result = Matches::new();
                // Each successful iteration advances, or can stay in place for a nullable term.
                for count in 0..=maximum.unwrap_or(usize::MAX) {
                    if count >= *minimum {
                        result.extend(&positions);
                    }
                    if positions.is_empty() || Some(count) == *maximum {
                        break;
                    }
                    let next: Matches = positions
                        .iter()
                        .flat_map(|&position| term.ends(input, position, memo))
                        .collect();
                    if next == positions {
                        result.extend(next);
                        break;
                    }
                    positions = next;
                }
                result
            }
            _ => Matches::new(),
        };
        memo.insert(key, ends.clone());
        ends
    }
}

fn word_byte(b: &u8) -> bool {
    b.is_ascii_alphanumeric() || *b == b'_'
}

fn assertion(matched: bool, position: usize) -> Matches {
    if matched {
        Matches::from([position])
    } else {
        Matches::new()
    }
}

fn expression(chars: &mut Peekable<Chars<'_>>, depth: usize) -> io::Result<Expression> {
    if depth > 64 {
        return Err(invalid("filter regex nesting is too deep"));
    }
    let mut choices = Vec::new();
    let mut terms = Vec::new();
    while let Some(&next) = chars.peek() {
        if next == ')' {
            break;
        }
        chars.next();
        if next == '|' {
            choices.push(Expression::Sequence(std::mem::take(&mut terms)));
            continue;
        }
        let atom = match next {
            '^' => Expression::Start,
            '$' => Expression::End,
            '.' => Expression::Class(ascii_class(|b| b != b'\n' && b != b'\r')),
            '[' => Expression::Class(character_class(chars)?),
            '(' => group(chars, depth)?,
            '\\' => escaped(chars)?,
            '*' | '+' | '?' | '{' => {
                return Err(invalid("filter regex quantifier without an atom"));
            }
            literal => Expression::Class(literal_class(literal)),
        };
        let range = match chars.peek() {
            Some('*') => {
                chars.next();
                Some((0, None))
            }
            Some('+') => {
                chars.next();
                Some((1, None))
            }
            Some('?') => {
                chars.next();
                Some((0, Some(1)))
            }
            Some('{') => {
                chars.next();
                Some(repeat_range(chars)?)
            }
            _ => None,
        };
        if let Some((min, max)) = range {
            if chars.peek() == Some(&'?') {
                chars.next();
            }
            terms.push(Expression::Repeat(Box::new(atom), min, max));
        } else {
            terms.push(atom);
        }
    }
    if choices.is_empty() {
        return Ok(Expression::Sequence(terms));
    }
    choices.push(Expression::Sequence(terms));
    Ok(Expression::Alternatives(choices))
}

fn group(chars: &mut Peekable<Chars<'_>>, depth: usize) -> io::Result<Expression> {
    let mut lookaround = None;
    if chars.next_if_eq(&'?').is_some() {
        let behind = chars.next_if_eq(&'<').is_some();
        match chars.next() {
            Some(':') if !behind => {}
            Some(sign @ ('=' | '!')) => lookaround = Some((behind, sign == '=')),
            _ => return Err(invalid("unsupported filter regex group")),
        }
    }
    let inner = expression(chars, depth + 1)?;
    if chars.next() != Some(')') {
        return Err(invalid("unclosed filter regex group"));
    }
    Ok(match lookaround {
        Some((true, positive)) => Expression::LookBehind(Box::new(inner), positive),
        Some((false, positive)) => Expression::LookAhead(Box::new(inner), positive),
        None => inner,
    })
}

fn repeat_range(chars: &mut Peekable<Chars<'_>>) -> io::Result<(usize, Option<usize>)> {
    fn count(chars: &mut Peekable<Chars<'_>>) -> io::Result<usize> {
        let mut digits = String::new();
        while let Some(digit) = chars.next_if(char::is_ascii_digit) {
            digits.push(digit);
        }
        digits
            .parse()
            .map_err(|_| invalid("invalid filter regex repetition count"))
    }
    let min = count(chars)?;
    let max = if chars.peek() == Some(&',') {
        chars.next();
        if chars.peek() == Some(&'}') {
            None
        } else {
            Some(count(chars)?)
        }
    } else {
        Some(min)
    };
    if chars.next() != Some('}') || max.is_some_and(|max| max < min) {
        return Err(invalid("invalid filter regex repetition range"));
    }
    Ok((min, max))
}

fn ascii_class(test: impl Fn(u8) -> bool) -> [bool; 128] {
    std::array::from_fn(|index| test(index as u8))
}

fn literal_class(c: char) -> [bool; 128] {
    ascii_class(|b| char::from(b) == c)
}

fn escaped(chars: &mut Peekable<Chars<'_>>) -> io::Result<Expression> {
    let c = chars
        .next()
        .ok_or_else(|| invalid("trailing filter regex escape"))?;
    let class = match c {
        'A' => return Ok(Expression::Start),
        'z' | 'Z' => return Ok(Expression::End),
        'b' | 'B' => return Ok(Expression::WordBoundary(c == 'b')),
        'd' | 'D' => ascii_class(|b| b.is_ascii_digit() == (c == 'd')),
        'w' | 'W' => ascii_class(|b| (b.is_ascii_alphanumeric() || b == b'_') == (c == 'w')),
        's' | 'S' => ascii_class(|b| (b.is_ascii_whitespace() || b == 0x0b) == (c == 's')),
        'n' => literal_class('\n'),
        'r' => literal_class('\r'),
        't' => literal_class('\t'),
        'x' | 'u' => {
            let width = if c == 'x' { 2 } else { 4 };
            let digits: String = chars.take(width).collect();
            if digits.len() != width {
                return Err(invalid("short filter regex hex escape"));
            }
            let value = u32::from_str_radix(&digits, 16)
                .map_err(|_| invalid("invalid filter regex hex escape"))?;
            ascii_class(|b| u32::from(b) == value)
        }
        literal if !literal.is_ascii_alphanumeric() => literal_class(literal),
        _ => return Err(invalid("unsupported filter regex escape")),
    };
    Ok(Expression::Class(class))
}

fn character_class(chars: &mut Peekable<Chars<'_>>) -> io::Result<[bool; 128]> {
    let negate = chars.next_if_eq(&'^').is_some();
    let mut class = [negate; 128];
    let mut first = true;
    while let Some(c) = chars.next() {
        if c == ']' && !first {
            return Ok(class);
        }
        first = false;
        let mut item = class_item(c, chars)?;
        if chars.peek() == Some(&'-') {
            let mut lookahead = chars.clone();
            lookahead.next();
            if let Some(end) = lookahead.next_if(|&c| c != ']') {
                let end = class_item(end, &mut lookahead)?;
                let lower = class_literal(&item)?;
                let upper = class_literal(&end)?;
                if lower > upper {
                    return Err(invalid("reversed filter regex character range"));
                }
                item = ascii_class(|b| (lower..=upper).contains(&b));
                *chars = lookahead;
            }
        }
        for (index, included) in item.into_iter().enumerate() {
            if included {
                class[index] = !negate;
            }
        }
    }
    Err(invalid("unclosed filter regex character class"))
}

fn class_item(c: char, chars: &mut Peekable<Chars<'_>>) -> io::Result<[bool; 128]> {
    if c == '\\' {
        if let Expression::Class(class) = escaped(chars)? {
            return Ok(class);
        }
        return Err(invalid("invalid filter regex class escape"));
    }
    if c == '[' || (c == '&' && chars.peek() == Some(&'&')) {
        return Err(invalid("unsupported nested filter regex character class"));
    }
    Ok(literal_class(c))
}

fn class_literal(class: &[bool; 128]) -> io::Result<u8> {
    let mut included = class.iter().enumerate().filter(|(_, included)| **included);
    match (included.next(), included.next()) {
        (Some((index, _)), None) => Ok(index as u8),
        _ => Err(invalid("invalid filter regex character range endpoint")),
    }
}
