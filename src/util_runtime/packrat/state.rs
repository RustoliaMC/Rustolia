use crate::command_args::{Reader, SyntaxError};
use std::{
    any::Any,
    collections::HashMap,
    fmt,
    marker::PhantomData,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_ATOM: AtomicUsize = AtomicUsize::new(0);

pub struct Atom<T> {
    id: usize,
    name: Rc<str>,
    value: PhantomData<fn() -> T>,
}

impl<T> Atom<T> {
    pub fn new(name: impl Into<Rc<str>>) -> Self {
        Self {
            id: NEXT_ATOM.fetch_add(1, Ordering::Relaxed),
            name: name.into(),
            value: PhantomData,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl<T> Clone for Atom<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            name: self.name.clone(),
            value: PhantomData,
        }
    }
}

impl<T> fmt::Display for Atom<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}>", self.name)
    }
}

type Value = Rc<dyn Any>;
type Frame = Vec<(usize, Option<Value>)>;

pub struct Scope {
    frames: Vec<Frame>,
    pub(super) depth: i32,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            frames: vec![Vec::new()],
            depth: 0,
        }
    }
}

impl Scope {
    fn frame(&self) -> &Frame {
        self.frames.last().unwrap()
    }

    fn frame_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().unwrap()
    }

    pub fn push_frame(&mut self) {
        self.frames.push(Vec::new());
    }

    pub fn pop_frame(&mut self) {
        assert!(!self.has_only_single_frame());
        self.frames.pop();
    }

    pub fn split_frame(&mut self) {
        self.frames
            .push(self.frame().iter().map(|(id, _)| (*id, None)).collect());
    }

    pub fn clear_frame_values(&mut self) {
        for (_, value) in self.frame_mut() {
            *value = None;
        }
    }

    pub fn merge_frame(&mut self) {
        assert!(!self.has_only_single_frame());
        let branch = self.frames.pop().unwrap();
        let frame = self.frame_mut();
        for (index, (id, value)) in branch.into_iter().enumerate() {
            match frame.get_mut(index) {
                Some((old_id, old_value)) if *old_id == id => {
                    if value.is_some() {
                        *old_value = value;
                    }
                }
                Some(slot) => *slot = (id, value),
                None => frame.push((id, value)),
            }
        }
    }

    fn put_value<T>(&mut self, atom: &Atom<T>, value: Option<Value>) {
        let frame = self.frame_mut();
        if let Some((_, old)) = frame.iter_mut().rev().find(|(id, _)| *id == atom.id) {
            *old = value;
        } else {
            frame.push((atom.id, value));
        }
    }

    pub fn put<T: 'static>(&mut self, atom: &Atom<T>, value: T) {
        self.put_shared(atom, Rc::new(value));
    }

    pub(super) fn put_shared<T: 'static>(&mut self, atom: &Atom<T>, value: Rc<T>) {
        self.put_value(atom, Some(value));
    }

    pub fn put_empty<T>(&mut self, atom: &Atom<T>) {
        self.put_value(atom, None);
    }

    /// The outer option distinguishes a missing binding from an empty slot.
    pub fn binding<T: 'static>(&self, atom: &Atom<T>) -> Option<Option<&T>> {
        self.frame()
            .iter()
            .rev()
            .find(|(id, _)| *id == atom.id)
            .map(|(_, value)| value.as_ref().map(|value| value.downcast_ref().unwrap()))
    }

    pub fn get<T: 'static>(&self, atom: &Atom<T>) -> Option<&T> {
        self.binding(atom).flatten()
    }

    pub fn get_or_throw<T: 'static>(&self, atom: &Atom<T>) -> Option<&T> {
        self.binding(atom)
            .unwrap_or_else(|| panic!("No value for atom {atom}"))
    }

    pub fn get_or_default<'a, T: 'static>(
        &'a self,
        atom: &Atom<T>,
        fallback: &'a T,
    ) -> Option<&'a T> {
        self.binding(atom).unwrap_or(Some(fallback))
    }

    pub fn any_binding<T: 'static>(&self, atoms: &[&Atom<T>]) -> Option<Option<&T>> {
        self.frame()
            .iter()
            .rev()
            .find(|(id, _)| atoms.iter().any(|atom| atom.id == *id))
            .map(|(_, value)| value.as_ref().map(|value| value.downcast_ref().unwrap()))
    }

    pub fn get_any<T: 'static>(&self, atoms: &[&Atom<T>]) -> Option<&T> {
        self.any_binding(atoms).flatten()
    }

    pub fn get_any_or_throw<T: 'static>(&self, atoms: &[&Atom<T>]) -> Option<&T> {
        self.any_binding(atoms).expect("No value for atoms")
    }

    pub fn has_only_single_frame(&self) -> bool {
        self.frames.len() == 1
    }
}

#[derive(Default)]
pub enum Control {
    #[default]
    Unbound,
    Bound {
        cut: bool,
    },
}

impl Control {
    pub fn cut(&mut self) {
        if let Self::Bound { cut } = self {
            *cut = true;
        }
    }

    pub fn has_cut(&self) -> bool {
        matches!(self, Self::Bound { cut: true })
    }
}

#[derive(Clone)]
pub struct DelayedException {
    pub key: &'static str,
    pub arguments: Vec<String>,
}

impl DelayedException {
    pub fn new(key: &'static str, arguments: Vec<String>) -> Self {
        Self { key, arguments }
    }

    pub fn create(&self, input: &str, cursor: usize) -> SyntaxError {
        SyntaxError {
            key: self.key,
            arguments: self.arguments.clone(),
            cursor: Some(cursor),
            input: Some(input.into()),
        }
    }
}

#[derive(Clone)]
pub enum ErrorReason {
    Delayed(DelayedException),
    Syntax(SyntaxError),
    Message(String),
}

impl From<DelayedException> for ErrorReason {
    fn from(value: DelayedException) -> Self {
        Self::Delayed(value)
    }
}

impl From<SyntaxError> for ErrorReason {
    fn from(value: SyntaxError) -> Self {
        Self::Syntax(value)
    }
}

type Suggest = dyn Fn(&ParseState<'_, '_>) -> Vec<String>;

#[derive(Clone, Default)]
pub enum SuggestionSupplier {
    #[default]
    Empty,
    Values(Rc<Suggest>),
    Resources(Rc<dyn Fn() -> Vec<String>>),
}

impl SuggestionSupplier {
    pub fn possible_values(&self, state: &ParseState<'_, '_>) -> Vec<String> {
        match self {
            Self::Empty => Vec::new(),
            Self::Values(suggest) => suggest(state),
            Self::Resources(suggest) => suggest(),
        }
    }
}

#[derive(Clone)]
pub struct ErrorEntry {
    /// Byte offset for restoring the input reader.
    pub offset: usize,
    /// Java UTF-16 cursor used by command consumers.
    pub cursor: usize,
    pub suggestions: SuggestionSupplier,
    pub reason: ErrorReason,
}

#[derive(Default)]
pub struct ErrorCollector {
    discard: bool,
    cursor: Option<usize>,
    entries: Vec<ErrorEntry>,
}

impl ErrorCollector {
    pub fn nop() -> Self {
        Self {
            discard: true,
            ..Self::default()
        }
    }

    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    pub fn entries(&self) -> &[ErrorEntry] {
        &self.entries
    }

    pub fn finish(&mut self, cursor: usize) {
        if !self.discard && self.cursor.is_none_or(|previous| cursor > previous) {
            self.cursor = Some(cursor);
            self.entries.clear();
        }
    }

    pub fn store(&mut self, entry: ErrorEntry) {
        self.finish(entry.cursor);
        if self.cursor == Some(entry.cursor) {
            self.entries.push(entry);
        }
    }
}

pub trait Rule<T> {
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<T>;
}

impl<T, F> Rule<T> for F
where
    F: Fn(&mut ParseState<'_, '_>) -> Option<T>,
{
    fn parse(&self, state: &mut ParseState<'_, '_>) -> Option<T> {
        self(state)
    }
}

pub struct NamedRule<T> {
    name: Atom<T>,
}

impl<T> Clone for NamedRule<T> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
        }
    }
}

impl<T> NamedRule<T> {
    pub fn name(&self) -> &Atom<T> {
        &self.name
    }
}

type ErasedRule = dyn Fn(&mut ParseState<'_, '_>) -> Option<Value>;

struct RuleEntry {
    name: Rc<str>,
    rule: Option<Rc<ErasedRule>>,
}

#[derive(Default)]
pub struct Dictionary {
    entries: HashMap<usize, RuleEntry>,
}

impl Dictionary {
    pub fn forward<T>(&mut self, atom: &Atom<T>) -> NamedRule<T> {
        self.entries.entry(atom.id).or_insert_with(|| RuleEntry {
            name: atom.name.clone(),
            rule: None,
        });
        NamedRule { name: atom.clone() }
    }

    pub fn get_or_throw<T>(&self, atom: &Atom<T>) -> NamedRule<T> {
        assert!(self.entries.contains_key(&atom.id), "No rule called {atom}");
        NamedRule { name: atom.clone() }
    }

    pub fn put<T: 'static>(
        &mut self,
        atom: &Atom<T>,
        rule: impl Rule<T> + 'static,
    ) -> NamedRule<T> {
        let named = self.forward(atom);
        let entry = self.entries.get_mut(&atom.id).unwrap();
        assert!(entry.rule.is_none(), "Trying to override rule: {atom}");
        entry.rule = Some(Rc::new(move |state| {
            rule.parse(state).map(|value| Rc::new(value) as Value)
        }));
        named
    }

    pub fn check_all_bound(&self) -> Result<(), Vec<String>> {
        let mut unbound: Vec<_> = self
            .entries
            .values()
            .filter(|entry| entry.rule.is_none())
            .map(|entry| entry.name.to_string())
            .collect();
        unbound.sort();
        if unbound.is_empty() {
            Ok(())
        } else {
            Err(unbound)
        }
    }
}

#[derive(Clone)]
enum CacheEntry {
    Negative,
    Positive { end: usize, value: Value },
}

pub struct CachedParseState<'input, 'grammar> {
    input: Reader<'input>,
    dictionary: &'grammar Dictionary,
    cache: HashMap<(usize, usize), CacheEntry>,
    scope: Scope,
    errors: ErrorCollector,
    silent: bool,
}

pub type ParseState<'input, 'grammar> = CachedParseState<'input, 'grammar>;

impl<'input, 'grammar> CachedParseState<'input, 'grammar> {
    pub fn new(input: Reader<'input>, dictionary: &'grammar Dictionary) -> Self {
        Self::with_errors(input, dictionary, ErrorCollector::default())
    }

    pub fn with_errors(
        input: Reader<'input>,
        dictionary: &'grammar Dictionary,
        errors: ErrorCollector,
    ) -> Self {
        Self {
            input,
            dictionary,
            cache: HashMap::new(),
            scope: Scope::default(),
            errors,
            silent: false,
        }
    }

    pub fn input(&self) -> &Reader<'input> {
        &self.input
    }

    pub fn input_mut(&mut self) -> &mut Reader<'input> {
        &mut self.input
    }

    pub fn mark(&self) -> usize {
        self.input.offset()
    }

    pub fn restore(&mut self, offset: usize) {
        self.input.reset(offset);
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn scope_mut(&mut self) -> &mut Scope {
        &mut self.scope
    }

    pub fn errors(&self) -> &ErrorCollector {
        &self.errors
    }

    pub fn store(
        &mut self,
        offset: usize,
        suggestions: SuggestionSupplier,
        reason: impl Into<ErrorReason>,
    ) {
        if !self.silent {
            let cursor = self.input.input()[..offset].encode_utf16().count();
            self.errors.store(ErrorEntry {
                offset,
                cursor,
                suggestions,
                reason: reason.into(),
            });
        }
    }

    pub fn quietly<T>(&mut self, operation: impl FnOnce(&mut Self) -> T) -> T {
        let previous = std::mem::replace(&mut self.silent, true);
        let result = operation(self);
        self.silent = previous;
        result
    }

    pub fn parse<T: 'static>(&mut self, rule: &NamedRule<T>) -> Option<Rc<T>> {
        let key = (self.mark(), rule.name.id);
        match self.cache.get(&key).cloned() {
            Some(CacheEntry::Negative) => return None,
            Some(CacheEntry::Positive { end, value }) => {
                self.restore(end);
                return Some(value.downcast().unwrap());
            }
            None => {}
        }

        let parser = self
            .dictionary
            .entries
            .get(&rule.name.id)
            .and_then(|entry| entry.rule.clone())
            .unwrap_or_else(|| panic!("Unbound rule {}", rule.name));
        // Java's silent view delegates named rules to the original state.
        let previous = std::mem::replace(&mut self.silent, false);
        let value = parser(self);
        self.silent = previous;
        let entry = match &value {
            Some(value) => CacheEntry::Positive {
                end: self.mark(),
                value: value.clone(),
            },
            None => CacheEntry::Negative,
        };
        self.cache.insert(key, entry);
        value.map(|value| value.downcast().unwrap())
    }

    pub fn parse_top_rule<T: 'static>(&mut self, rule: &NamedRule<T>) -> Option<Rc<T>> {
        let result = self.parse(rule);
        if result.is_some() && !self.silent {
            self.errors.finish(self.input.cursor());
        }
        assert!(self.scope.has_only_single_frame(), "Malformed scope");
        result
    }
}
