use super::Term;
use crate::command_args::{Reader, SyntaxError};
use std::{
    any::Any,
    cell::{Cell, OnceCell},
    collections::HashMap,
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    ops::{Deref, DerefMut},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::{Rc, Weak},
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
        Self::of(name)
    }

    pub fn of(name: impl Into<Rc<str>>) -> Self {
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

impl<T> PartialEq for Atom<T> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl<T> Eq for Atom<T> {}

impl<T> Hash for Atom<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}

impl<T> fmt::Display for Atom<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}>", self.name)
    }
}

type Value = Rc<dyn Any>;

#[derive(Clone)]
struct Binding {
    id: usize,
    name: Rc<str>,
    value: Option<Value>,
}

enum ScopeSlot {
    Frame { previous: usize },
    Binding(Binding),
}

pub struct Scope {
    stack: Vec<ScopeSlot>,
    marker: usize,
    pub(super) depth: i32,
}

impl Default for Scope {
    fn default() -> Self {
        let mut stack = Vec::with_capacity(64);
        stack.push(ScopeSlot::Frame { previous: 0 });
        Self {
            stack,
            marker: 0,
            depth: 0,
        }
    }
}

impl Scope {
    pub fn new() -> Self {
        Self::default()
    }

    fn frame(&self) -> impl DoubleEndedIterator<Item = &Binding> {
        self.stack[self.marker + 1..].iter().map(|slot| {
            let ScopeSlot::Binding(binding) = slot else {
                unreachable!("Unexpected frame marker");
            };
            binding
        })
    }

    fn previous_marker(&self) -> usize {
        assert!(
            !self.has_only_single_frame(),
            "Cannot remove the root frame"
        );
        match self.stack[self.marker] {
            ScopeSlot::Frame { previous } => previous,
            ScopeSlot::Binding(_) => unreachable!("Missing frame marker"),
        }
    }

    pub fn push_frame(&mut self) {
        let previous = self.marker;
        self.marker = self.stack.len();
        self.stack.push(ScopeSlot::Frame { previous });
    }

    pub fn pop_frame(&mut self) {
        let previous = self.previous_marker();
        self.stack.truncate(self.marker);
        self.marker = previous;
    }

    pub fn split_frame(&mut self) {
        let start = self.marker + 1;
        self.stack.reserve(self.stack.len() - start + 1);
        self.push_frame();
        for index in start..self.marker {
            let ScopeSlot::Binding(binding) = &self.stack[index] else {
                unreachable!("Unexpected frame marker");
            };
            self.stack.push(ScopeSlot::Binding(Binding {
                id: binding.id,
                name: binding.name.clone(),
                value: None,
            }));
        }
    }

    pub fn clear_frame_values(&mut self) {
        for slot in &mut self.stack[self.marker + 1..] {
            let ScopeSlot::Binding(binding) = slot else {
                unreachable!("Unexpected frame marker");
            };
            binding.value = None;
        }
    }

    pub fn merge_frame(&mut self) {
        let previous = self.previous_marker();
        let start = previous + 1;
        let count = self.stack.len() - self.marker - 1;
        for offset in 0..count {
            let ScopeSlot::Binding(new) = &self.stack[self.marker + 1 + offset] else {
                unreachable!("Unexpected frame marker");
            };
            let destination = &self.stack[start + offset];
            if new.value.is_some()
                || !matches!(destination, ScopeSlot::Binding(old) if old.id == new.id)
            {
                self.stack[start + offset] = ScopeSlot::Binding(new.clone());
            }
        }
        self.stack.truncate(start + count);
        self.marker = previous;
    }

    fn put_value<T>(&mut self, atom: &Atom<T>, value: Option<Value>) {
        for slot in self.stack[self.marker + 1..].iter_mut().rev() {
            if let ScopeSlot::Binding(binding) = slot
                && binding.id == atom.id
            {
                binding.value = value;
                return;
            }
        }
        self.stack.push(ScopeSlot::Binding(Binding {
            id: atom.id,
            name: atom.name.clone(),
            value,
        }));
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
        self.any_binding(&[atom])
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
            .rev()
            .find(|binding| atoms.iter().any(|atom| atom.id == binding.id))
            .map(|binding| {
                binding
                    .value
                    .as_ref()
                    .map(|value| value.downcast_ref().unwrap())
            })
    }

    pub fn get_any<T: 'static>(&self, atoms: &[&Atom<T>]) -> Option<&T> {
        self.any_binding(atoms).flatten()
    }

    pub fn get_any_or_throw<T: 'static>(&self, atoms: &[&Atom<T>]) -> Option<&T> {
        self.any_binding(atoms).unwrap_or_else(|| {
            let names: Vec<_> = atoms.iter().map(ToString::to_string).collect();
            panic!("No value for atoms [{}]", names.join(", "));
        })
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = (&str, Option<&dyn Any>)> {
        self.frame()
            .map(|binding| (binding.name.as_ref(), binding.value.as_deref()))
    }

    pub fn last_frame(&self) -> HashMap<&str, Option<&dyn Any>> {
        // The Java snapshot uses Atom's name equality, while stack lookups use identity.
        self.values().rev().collect()
    }

    pub fn has_only_single_frame(&self) -> bool {
        self.marker == 0
    }
}

#[derive(Default)]
pub enum Control {
    #[default]
    Unbound,
    Bound {
        cut: bool,
    },
    Pooled(Rc<Cell<bool>>),
}

impl Control {
    pub const UNBOUND: Self = Self::Unbound;

    pub fn cut(&mut self) {
        match self {
            Self::Unbound => {}
            Self::Bound { cut } => *cut = true,
            Self::Pooled(cut) => cut.set(true),
        }
    }

    pub fn has_cut(&self) -> bool {
        match self {
            Self::Unbound => false,
            Self::Bound { cut } => *cut,
            Self::Pooled(cut) => cut.get(),
        }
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

    pub fn simple(key: &'static str) -> Self {
        Self::new(key, Vec::new())
    }

    pub fn dynamic(key: &'static str, argument: impl Into<String>) -> Self {
        Self::new(key, vec![argument.into()])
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

impl From<String> for ErrorReason {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

impl From<&str> for ErrorReason {
    fn from(value: &str) -> Self {
        Self::Message(value.into())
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
    pub fn empty() -> Self {
        Self::Empty
    }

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
    pub fn longest_only() -> Self {
        Self::default()
    }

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

    pub fn store_reason(&mut self, offset: usize, cursor: usize, reason: impl Into<ErrorReason>) {
        self.store(ErrorEntry {
            offset,
            cursor,
            suggestions: SuggestionSupplier::empty(),
            reason: reason.into(),
        });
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

pub type SimpleRuleAction<T> = dyn Fn(&Scope) -> T;

impl<T: 'static> dyn Rule<T> {
    pub fn from_term(
        term: Term,
        action: impl Fn(&mut ParseState<'_, '_>) -> Option<T> + 'static,
    ) -> impl Rule<T> {
        move |state: &mut ParseState<'_, '_>| {
            let marker = state.scope.marker;
            let len = state.scope.stack.len();
            state.scope.push_frame();
            let result = catch_unwind(AssertUnwindSafe(|| {
                if term.parse(state, &mut Control::Unbound) {
                    action(state)
                } else {
                    None
                }
            }));
            match result {
                Ok(value) => {
                    state.scope.pop_frame();
                    value
                }
                Err(panic) => {
                    state.scope.stack.truncate(len);
                    state.scope.marker = marker;
                    resume_unwind(panic)
                }
            }
        }
    }

    pub fn from_simple_term(term: Term, action: impl Fn(&Scope) -> T + 'static) -> impl Rule<T> {
        Self::from_term(term, move |state| Some(action(state.scope())))
    }
}

pub struct NamedRule<T> {
    name: Atom<T>,
    // Terms may capture forward references to themselves. The dictionary owns the entries.
    entry: Weak<RuleEntry>,
}

impl<T> Clone for NamedRule<T> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            entry: self.entry.clone(),
        }
    }
}

impl<T: 'static> NamedRule<T> {
    pub fn value(&self) -> impl Rule<Rc<T>> + use<T> {
        let parser = self
            .entry
            .upgrade()
            .and_then(|entry| entry.rule.get().cloned())
            .unwrap_or_else(|| panic!("Unbound rule {}", self.name));
        move |state: &mut ParseState<'_, '_>| parser(state).map(|value| value.downcast().unwrap())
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
    rule: OnceCell<Rc<ErasedRule>>,
}

#[derive(Default)]
pub struct Dictionary {
    entries: HashMap<usize, Rc<RuleEntry>>,
}

impl Dictionary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn forward<T>(&mut self, atom: &Atom<T>) -> NamedRule<T> {
        let entry = self.entries.entry(atom.id).or_insert_with(|| {
            Rc::new(RuleEntry {
                name: atom.name.clone(),
                rule: OnceCell::new(),
            })
        });
        NamedRule {
            name: atom.clone(),
            entry: Rc::downgrade(entry),
        }
    }

    pub fn get_or_throw<T>(&self, atom: &Atom<T>) -> NamedRule<T> {
        let entry = self
            .entries
            .get(&atom.id)
            .unwrap_or_else(|| panic!("No rule called {atom}"));
        NamedRule {
            name: atom.clone(),
            entry: Rc::downgrade(entry),
        }
    }

    pub fn put<T: 'static>(
        &mut self,
        atom: &Atom<T>,
        rule: impl Rule<T> + 'static,
    ) -> NamedRule<T> {
        let named = self.forward(atom);
        let entry = &self.entries[&atom.id];
        let parser: Rc<ErasedRule> = Rc::new(move |state| {
            let marker = state.scope.marker;
            let len = state.scope.stack.len();
            match catch_unwind(AssertUnwindSafe(|| rule.parse(state))) {
                Ok(value) => value.map(|value| Rc::new(value) as Value),
                Err(panic) => {
                    state.scope.stack.truncate(len);
                    state.scope.marker = marker;
                    resume_unwind(panic)
                }
            }
        });
        assert!(
            entry.rule.set(parser).is_ok(),
            "Trying to override rule: {atom}"
        );
        named
    }

    pub fn check_all_bound(&self) -> Result<(), Vec<String>> {
        let mut unbound: Vec<_> = self
            .entries
            .values()
            .filter(|entry| entry.rule.get().is_none())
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

#[derive(Default)]
struct PositionCache {
    // Reserve an empty slot before evaluation, including for recursive calls at this mark.
    slots: HashMap<usize, Option<CacheEntry>>,
}

pub struct CachedParseState<'input, 'grammar> {
    input: Reader<'input>,
    _dictionary: &'grammar Dictionary,
    cache: Vec<Option<Box<PositionCache>>>,
    scope: Scope,
    errors: ErrorCollector,
    silent_errors: ErrorCollector,
    silent: bool,
    controls: Vec<Rc<Cell<bool>>>,
    control_depth: usize,
}

pub type ParseState<'input, 'grammar> = CachedParseState<'input, 'grammar>;

pub struct SilentParseState<'state, 'input, 'grammar> {
    state: &'state mut ParseState<'input, 'grammar>,
    previous: bool,
}

impl<'state, 'input, 'grammar> SilentParseState<'state, 'input, 'grammar> {
    fn new(state: &'state mut ParseState<'input, 'grammar>, silent: bool) -> Self {
        let previous = std::mem::replace(&mut state.silent, silent);
        Self { state, previous }
    }
}

impl<'input, 'grammar> Deref for SilentParseState<'_, 'input, 'grammar> {
    type Target = ParseState<'input, 'grammar>;

    fn deref(&self) -> &Self::Target {
        self.state
    }
}

impl DerefMut for SilentParseState<'_, '_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.state
    }
}

impl Drop for SilentParseState<'_, '_, '_> {
    fn drop(&mut self) {
        self.state.silent = self.previous;
    }
}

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
            _dictionary: dictionary,
            cache: std::iter::repeat_with(|| None).take(256).collect(),
            scope: Scope::default(),
            errors,
            silent_errors: ErrorCollector::nop(),
            silent: false,
            controls: Vec::with_capacity(16),
            control_depth: 0,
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
        self.error_collector()
    }

    pub fn error_collector(&self) -> &ErrorCollector {
        if self.silent {
            &self.silent_errors
        } else {
            &self.errors
        }
    }

    pub fn error_collector_mut(&mut self) -> &mut ErrorCollector {
        if self.silent {
            &mut self.silent_errors
        } else {
            &mut self.errors
        }
    }

    pub fn store(
        &mut self,
        offset: usize,
        suggestions: SuggestionSupplier,
        reason: impl Into<ErrorReason>,
    ) {
        if !self.error_collector().discard {
            let cursor = self.input.input()[..offset].encode_utf16().count();
            self.error_collector_mut().store(ErrorEntry {
                offset,
                cursor,
                suggestions,
                reason: reason.into(),
            });
        }
    }

    pub fn silent(&mut self) -> SilentParseState<'_, 'input, 'grammar> {
        SilentParseState::new(self, true)
    }

    pub fn quietly<T>(&mut self, operation: impl FnOnce(&mut Self) -> T) -> T {
        operation(&mut self.silent())
    }

    pub fn acquire_control(&mut self) -> Control {
        if self.control_depth == self.controls.len() {
            self.controls.push(Rc::default());
        }
        let cut = self.controls[self.control_depth].clone();
        self.control_depth += 1;
        cut.set(false);
        Control::Pooled(cut)
    }

    pub fn release_control(&mut self) {
        self.control_depth = self
            .control_depth
            .checked_sub(1)
            .expect("No control to release");
    }

    fn cache_for_position(&mut self, mark: usize) -> &mut PositionCache {
        let size = self.cache.len();
        if mark >= size {
            self.cache
                .resize_with((size + size / 2).max(mark + 1), || None);
        }
        self.cache[mark].get_or_insert_with(Box::default)
    }

    pub fn parse<T: 'static>(&mut self, rule: &NamedRule<T>) -> Option<Rc<T>> {
        let mark = self.mark();
        let key = rule.name.id;
        let slot = self.cache_for_position(mark).slots.entry(key).or_default();
        match slot.clone() {
            Some(CacheEntry::Negative) => return None,
            Some(CacheEntry::Positive { end, value }) => {
                self.restore(end);
                return Some(value.downcast().unwrap());
            }
            None => {}
        }

        // Java's silent view delegates named rules to the original state.
        let value = rule.value().parse(&mut SilentParseState::new(self, false));
        let entry = match &value {
            Some(value) => CacheEntry::Positive {
                end: self.mark(),
                value: value.clone(),
            },
            None => CacheEntry::Negative,
        };
        self.cache_for_position(mark).slots.insert(key, Some(entry));
        value
    }

    pub fn parse_top_rule<T: 'static>(&mut self, rule: &NamedRule<T>) -> Option<Rc<T>> {
        let result = self.parse(rule);
        if result.is_some() {
            let cursor = self.input.cursor();
            self.error_collector_mut().finish(cursor);
        }
        assert!(self.scope.has_only_single_frame(), "Malformed scope");
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atom_display_and_record_equality_preserve_lookup_identity() {
        let first = Atom::<String>::of("name");
        let same_name = Atom::new("name");
        assert_eq!(first.name(), "name");
        assert_eq!(first.to_string(), "<name>");
        assert!(first == same_name);

        let mut scope = Scope::new();
        scope.put(&first, String::from("first"));
        assert_eq!(scope.get(&first.clone()).map(String::as_str), Some("first"));
        assert!(scope.get(&same_name).is_none());
        scope.put(&same_name, String::from("second"));
        assert_eq!(scope.values().count(), 2);
        let snapshot = scope.last_frame();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(
            snapshot["name"].and_then(|value| value.downcast_ref::<String>()),
            scope.get(&first)
        );
    }

    #[test]
    fn scope_split_clear_merge_and_pop_keep_frame_markers_and_empty_slots() {
        let outer = Atom::of("outer");
        let updated = Atom::of("updated");
        let abandoned = Atom::<i32>::of("abandoned");
        let new = Atom::of("new");
        let missing = Atom::<i32>::of("missing");
        let mut scope = Scope::new();
        scope.put(&outer, 1);
        scope.put(&updated, 2);

        scope.split_frame();
        assert_eq!(scope.binding(&outer), Some(None));
        scope.put(&outer, 10);
        scope.put(&abandoned, 20);
        scope.clear_frame_values();
        scope.put(&updated, 30);
        scope.put(&new, 40);
        scope.merge_frame();

        assert!(scope.has_only_single_frame());
        assert_eq!(scope.get(&outer), Some(&1));
        assert_eq!(scope.get(&updated), Some(&30));
        assert_eq!(scope.get(&new), Some(&40));
        assert_eq!(scope.get_or_throw(&abandoned), None);
        assert_eq!(scope.get_or_default(&abandoned, &99), None);
        assert_eq!(scope.get_or_default(&missing, &99), Some(&99));
        assert_eq!(
            scope.values().map(|(name, _)| name).collect::<Vec<_>>(),
            ["outer", "updated", "abandoned", "new"]
        );

        scope.push_frame();
        assert!(scope.last_frame().is_empty());
        assert_eq!(scope.binding(&outer), None);
        scope.put(&outer, 50);
        scope.split_frame();
        scope.put(&outer, 60);
        scope.pop_frame();
        assert_eq!(scope.get(&outer), Some(&50));
        scope.pop_frame();
        assert_eq!(scope.get(&outer), Some(&1));
        assert!(scope.has_only_single_frame());

        scope.push_frame();
        scope.put(&new, 70);
        scope.merge_frame();
        assert_eq!(scope.values().count(), 1);
        assert_eq!(scope.get(&new), Some(&70));
    }

    #[test]
    fn scope_get_any_prefers_latest_matching_slot_even_when_empty() {
        let early = Atom::of("early");
        let late = Atom::of("late");
        let absent = Atom::<i32>::of("absent");
        let mut scope = Scope::new();
        scope.put(&early, 1);
        scope.put(&late, 2);
        scope.put(&early, 3);
        assert_eq!(scope.get_any(&[&early, &late]), Some(&2));
        assert_eq!(scope.get_any(&[&late, &early]), Some(&2));
        scope.put_empty(&late);
        assert_eq!(scope.any_binding(&[&early, &late]), Some(None));
        assert_eq!(scope.get_any_or_throw(&[&early, &late]), None);
        assert_eq!(scope.get_any(&[&absent]), None);
        assert_eq!(scope.get_any::<i32>(&[]), None);
    }

    #[test]
    #[should_panic(expected = "No value for atoms [<missing>]")]
    fn scope_get_any_or_throw_rejects_missing_atoms() {
        Scope::new().get_any_or_throw(&[&Atom::<()>::of("missing")]);
    }

    #[test]
    fn delayed_exceptions_capture_context_when_created() {
        let simple = DelayedException::simple("reader.expected_int");
        let dynamic = DelayedException::dynamic("reader.literal_incorrect", "target");
        let error = simple.create("😀?", 2);
        assert_eq!(error.key, "reader.expected_int");
        assert!(error.arguments.is_empty());
        assert_eq!(error.input.as_deref(), Some("😀?"));
        assert_eq!(error.cursor, Some(2));
        assert_eq!(error.context().as_deref(), Some("😀<--[HERE]"));
        assert_eq!(dynamic.create("abc", 1).arguments, ["target"]);
        assert_eq!(dynamic.create("abc", 3).cursor, Some(3));
    }

    #[test]
    fn error_entry_preserves_reason_and_supplies_values_from_current_state() {
        let grammar = Dictionary::new();
        let mut state = ParseState::new(Reader::new("😀abc"), &grammar);
        let entry = ErrorEntry {
            offset: 4,
            cursor: 2,
            suggestions: SuggestionSupplier::Values(Rc::new(|state| {
                vec![state.input().remaining().to_owned()]
            })),
            reason: DelayedException::simple("reader.expected_int").into(),
        };
        assert!(
            SuggestionSupplier::empty()
                .possible_values(&state)
                .is_empty()
        );
        assert_eq!(entry.suggestions.possible_values(&state), ["😀abc"]);
        state.restore(entry.offset);
        assert_eq!(entry.suggestions.possible_values(&state), ["abc"]);
        let ErrorReason::Delayed(reason) = entry.reason else {
            panic!("Expected a delayed syntax error");
        };
        assert_eq!(
            reason.create(state.input().input(), entry.cursor).cursor,
            Some(2)
        );
    }

    #[test]
    fn error_collector_longest_only_retains_ties_and_finish_discards_older_entries() {
        let mut collector = ErrorCollector::longest_only();
        assert_eq!(collector.cursor(), None);
        collector.store_reason(1, 1, "first");
        collector.store_reason(4, 2, "furthest");
        collector.store_reason(0, 0, "ignored");
        collector.store_reason(4, 2, "tied");
        collector.finish(1);
        collector.finish(2);
        let entries = collector.entries();
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .all(|entry| entry.offset == 4 && entry.cursor == 2)
        );
        assert!(
            matches!(&entries[0].reason, ErrorReason::Message(message) if message == "furthest")
        );
        assert!(matches!(&entries[1].reason, ErrorReason::Message(message) if message == "tied"));
        collector.finish(3);
        collector.store_reason(4, 2, "stale");
        assert_eq!(collector.cursor(), Some(3));
        assert!(collector.entries().is_empty());
        collector.store_reason(5, 3, "at finish");
        assert_eq!(collector.entries().len(), 1);
    }

    #[test]
    fn error_collector_nop_ignores_store_and_finish() {
        let mut collector = ErrorCollector::nop();
        collector.store_reason(1, 1, "ignored");
        collector.finish(2);
        assert_eq!(collector.cursor(), None);
        assert!(collector.entries().is_empty());
    }

    #[test]
    fn dictionary_forward_named_alias_and_validation_use_atom_identity() {
        let source = Atom::of("source");
        let alias = Atom::of("alias");
        let other = Atom::of("source");
        let mut grammar = Dictionary::new();
        let forward = grammar.forward(&source);
        let named = grammar.named(&source);
        let aliased = grammar.named_with_alias(&source, &alias);
        assert_eq!(grammar.get_or_throw(&source).name().name(), "source");
        assert_eq!(grammar.check_all_bound(), Err(vec!["source".into()]));
        assert!(catch_unwind(AssertUnwindSafe(|| forward.value())).is_err());
        grammar.put_term(&source, Term::empty(), |_| 7);
        grammar.put_complex(&other, Term::empty(), |_| Some(8));
        assert_eq!(grammar.check_all_bound(), Ok(()));

        let mut state = ParseState::new(Reader::new(""), &grammar);
        assert_eq!(state.parse(&forward).as_deref(), Some(&7));
        assert!(aliased.parse(&mut state, &mut Control::Unbound));
        assert_eq!(state.scope().get(&source), None);
        assert_eq!(state.scope().get(&alias), Some(&7));
        assert!(named.parse(&mut state, &mut Control::Unbound));
        assert_eq!(state.scope().get(&source), Some(&7));
        assert_eq!(
            state.parse(&grammar.get_or_throw(&other)).as_deref(),
            Some(&8)
        );
    }

    #[test]
    fn dictionary_duplicate_registration_keeps_original_rule() {
        let mut grammar = Dictionary::new();
        let atom = Atom::of("duplicate");
        let original = grammar.put_term(&atom, Term::empty(), |_| 1);
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                grammar.put_term(&atom, Term::empty(), |_| 2);
            }))
            .is_err()
        );
        let mut state = ParseState::new(Reader::new(""), &grammar);
        assert_eq!(state.parse(&original).as_deref(), Some(&1));
    }

    #[test]
    fn wrapped_rule_scopes_action_and_leaves_cursor_at_child_or_action_failure() {
        let binding = Atom::of("binding");
        let action_binding = binding.clone();
        let rule =
            <dyn Rule<i32>>::from_simple_term(Term::marker(binding.clone(), 2), move |scope| {
                *scope.get_or_throw(&action_binding).unwrap()
            });
        let child_failure = <dyn Rule<()>>::from_term(
            Term::new(|state, control| {
                control.cut();
                assert!(!control.has_cut());
                state.input_mut().read();
                false
            }),
            |_| panic!("Failed child must skip the action"),
        );
        let action_failure = <dyn Rule<()>>::from_term(Term::empty(), |state| {
            state.input_mut().read();
            None
        });
        let grammar = Dictionary::new();
        let mut state = ParseState::new(Reader::new("ab"), &grammar);
        state.scope_mut().put(&binding, 1);
        assert_eq!(rule.parse(&mut state), Some(2));
        assert!(child_failure.parse(&mut state).is_none());
        assert_eq!(state.mark(), 1);
        assert!(action_failure.parse(&mut state).is_none());
        assert_eq!(state.mark(), 2);
        let backtracking = <dyn Rule<()>>::from_term(
            Term::sequence([
                Term::new(|state, _| state.input_mut().read().is_some()),
                Term::new(|_, _| false),
            ]),
            |_| panic!("Failed sequence must skip the action"),
        );
        state.restore(0);
        assert!(backtracking.parse(&mut state).is_none());
        assert_eq!(state.mark(), 0);
        assert!(state.scope().has_only_single_frame());
        assert_eq!(state.scope().get(&binding), Some(&1));
    }

    #[test]
    fn named_rule_value_runs_without_memoizing_and_uses_its_own_dictionary_entry() {
        let atom = Atom::of("rule");
        let mut first = Dictionary::new();
        let mut second = Dictionary::new();
        let named = first.put_term(&atom, Term::empty(), |_| 1);
        let other = second.put_term(&atom, Term::empty(), |_| 2);
        assert_eq!(named.name().name(), "rule");
        let mut state = ParseState::new(Reader::new(""), &second);
        assert_eq!(named.value().parse(&mut state).as_deref(), Some(&1));
        assert_eq!(state.parse(&other).as_deref(), Some(&2));
        // The cache is keyed by the atom, even when two dictionaries bind that atom.
        assert_eq!(state.parse(&named).as_deref(), Some(&2));
    }

    #[test]
    fn cached_parse_state_memoizes_success_at_each_position_and_grows_slot_tables() {
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let mut grammar = Dictionary::new();
        let rule = grammar.put(
            &Atom::of("consume"),
            move |state: &mut ParseState<'_, '_>| {
                count.set(count.get() + 1);
                state.input_mut().read()
            },
        );
        let others: Vec<_> = (0..40)
            .map(|n| grammar.put_term(&Atom::of(n.to_string()), Term::empty(), move |_| n))
            .collect();
        let input = format!("{}!", "😀".repeat(100));
        let mut state = ParseState::new(Reader::new(&input), &grammar);
        let first = state.parse(&rule).unwrap();
        assert_eq!(state.mark(), 4);
        for (n, other) in others.iter().enumerate() {
            state.restore(0);
            assert_eq!(state.parse(other).as_deref(), Some(&n));
        }
        assert!(Rc::ptr_eq(&state.parse(&rule).unwrap(), &first));
        assert_eq!(state.mark(), 4);
        state.restore(400);
        assert_eq!(state.parse(&rule).as_deref(), Some(&'!'));
        assert_eq!(state.mark(), 401);
        state.restore(400);
        assert_eq!(state.parse(&rule).as_deref(), Some(&'!'));
        assert_eq!(state.mark(), 401);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn cached_parse_state_negative_hit_and_silent_view_share_state_and_cache() {
        let mut grammar = Dictionary::new();
        let failure = grammar.put(
            &Atom::<()>::of("failure"),
            |state: &mut ParseState<'_, '_>| {
                let start = state.mark();
                state.input_mut().read();
                state.store(start, SuggestionSupplier::empty(), "from named rule");
                None
            },
        );
        let binding = Atom::of("binding");
        let mut state = ParseState::new(Reader::new("😀a"), &grammar);
        {
            let mut silent = state.silent();
            silent.scope_mut().put(&binding, 3);
            silent.store(4, SuggestionSupplier::empty(), "suppressed");
            silent
                .error_collector_mut()
                .store_reason(4, 2, "also suppressed");
            assert!(silent.parse(&failure).is_none());
            assert_eq!(silent.mark(), 4);
            assert!(silent.errors().entries().is_empty());
            silent.silent().restore(0);
            assert!(silent.errors().entries().is_empty());
        }
        assert_eq!(state.scope().get(&binding), Some(&3));
        assert!(state.parse(&failure).is_none());
        assert_eq!(state.mark(), 0);
        assert_eq!(state.errors().cursor(), Some(0));
        assert_eq!(state.errors().entries().len(), 1);
    }

    #[test]
    fn parse_top_rule_finishes_only_on_success_and_respects_silent_collector() {
        let mut grammar = Dictionary::new();
        let rule = grammar.put(&Atom::of("success"), |state: &mut ParseState<'_, '_>| {
            state.input_mut().read()
        });
        let failure = grammar.put_complex(&Atom::<()>::of("failure"), Term::empty(), |state| {
            state.input_mut().read();
            None
        });
        let mut state = ParseState::new(Reader::new("😀x"), &grammar);
        state.store(0, SuggestionSupplier::empty(), "stale");
        assert!(state.parse_top_rule(&failure).is_none());
        assert_eq!(state.errors().cursor(), Some(0));
        state.restore(0);
        assert_eq!(state.silent().parse_top_rule(&rule).as_deref(), Some(&'😀'));
        assert_eq!(state.errors().entries().len(), 1);
        state.restore(0);
        assert_eq!(state.parse_top_rule(&rule).as_deref(), Some(&'😀'));
        assert_eq!(state.errors().cursor(), Some(2));
        assert!(state.errors().entries().is_empty());
    }

    #[test]
    #[should_panic(expected = "Malformed scope")]
    fn parse_top_rule_rejects_unbalanced_frames_even_on_failure() {
        let mut grammar = Dictionary::new();
        let rule = grammar.put(
            &Atom::<()>::of("broken"),
            |state: &mut ParseState<'_, '_>| {
                state.scope_mut().push_frame();
                None
            },
        );
        ParseState::new(Reader::new(""), &grammar).parse_top_rule(&rule);
    }

    #[test]
    fn nested_controls_reset_reused_slots_and_preserve_outer_cuts() {
        let mut unbound = Control::UNBOUND;
        unbound.cut();
        assert!(!unbound.has_cut());
        let grammar = Dictionary::new();
        let mut state = ParseState::new(Reader::new(""), &grammar);
        let mut outer = state.acquire_control();
        outer.cut();
        let mut inner = state.silent().acquire_control();
        assert!(!inner.has_cut());
        inner.cut();
        assert!(inner.has_cut());
        for _ in 0..20 {
            assert!(!state.acquire_control().has_cut());
        }
        for _ in 0..21 {
            state.release_control();
        }
        assert!(outer.has_cut());
        assert!(!state.acquire_control().has_cut());
        assert!(!inner.has_cut());
        assert!(outer.has_cut());
        state.release_control();
        state.release_control();
        assert!(!state.acquire_control().has_cut());
        assert!(!outer.has_cut());
        state.release_control();
    }

    #[test]
    fn panicking_wrapped_action_unwinds_scope_and_restores_silent_mode() {
        let mut grammar = Dictionary::new();
        let atom = Atom::<()>::of("panic");
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let rule = grammar.put_complex(&atom, Term::empty(), move |_| {
            count.set(count.get() + 1);
            panic!("wrapped action");
        });
        let mut state = ParseState::new(Reader::new(""), &grammar);
        for _ in 0..2 {
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    state.quietly(|state| state.parse(&rule));
                }))
                .is_err()
            );
            assert!(state.scope().has_only_single_frame());
        }
        assert_eq!(calls.get(), 2);
        state.store(0, SuggestionSupplier::empty(), "audible after unwind");
        assert_eq!(state.errors().cursor(), Some(0));
    }
}
