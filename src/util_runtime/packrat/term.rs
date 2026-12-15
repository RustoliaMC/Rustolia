use super::{
    Atom, Control, DelayedException, Dictionary, ErrorReason, NamedRule, ParseState, Scope,
    SuggestionSupplier,
};
use std::rc::Rc;

type ParseTerm = dyn Fn(&mut ParseState<'_, '_>, &mut Control) -> bool;

#[derive(Clone)]
pub struct Term(Rc<ParseTerm>);

impl Term {
    pub fn new(parse: impl Fn(&mut ParseState<'_, '_>, &mut Control) -> bool + 'static) -> Self {
        Self(Rc::new(parse))
    }

    pub fn parse(&self, state: &mut ParseState<'_, '_>, control: &mut Control) -> bool {
        (self.0)(state, control)
    }

    pub fn marker<T: 'static>(name: Atom<T>, value: T) -> Self {
        let value = Rc::new(value);
        Self::new(move |state, _| {
            state.scope_mut().put_shared(&name, value.clone());
            true
        })
    }

    pub fn sequence(terms: impl IntoIterator<Item = Self>) -> Self {
        let terms: Vec<_> = terms.into_iter().collect();
        Self::new(move |state, control| {
            let start = state.mark();
            if terms.iter().all(|term| term.parse(state, control)) {
                return true;
            }
            state.restore(start);
            false
        })
    }

    pub fn alternative(terms: impl IntoIterator<Item = Self>) -> Self {
        let terms: Vec<_> = terms.into_iter().collect();
        Self::new(move |state, _| {
            let mut control = Control::Bound { cut: false };
            let start = state.mark();
            state.scope_mut().split_frame();
            for term in &terms {
                if term.parse(state, &mut control) {
                    state.scope_mut().merge_frame();
                    return true;
                }
                state.scope_mut().clear_frame_values();
                state.restore(start);
                if control.has_cut() {
                    break;
                }
            }
            state.scope_mut().pop_frame();
            false
        })
    }

    pub fn optional(term: Self) -> Self {
        Self::new(move |state, control| {
            let start = state.mark();
            if !term.parse(state, control) {
                state.restore(start);
            }
            true
        })
    }

    pub fn cut() -> Self {
        Self::new(|_, control| {
            control.cut();
            true
        })
    }

    pub fn empty() -> Self {
        Self::new(|_, _| true)
    }

    pub fn fail(reason: ErrorReason) -> Self {
        Self::new(move |state, _| {
            state.store(state.mark(), SuggestionSupplier::Empty, reason.clone());
            false
        })
    }

    pub fn lookahead(term: Self, positive: bool) -> Self {
        Self::new(move |state, control| {
            let start = state.mark();
            let result = state.quietly(|state| term.parse(state, control));
            state.restore(start);
            positive == result
        })
    }

    pub fn positive_lookahead(term: Self) -> Self {
        Self::lookahead(term, true)
    }

    pub fn negative_lookahead(term: Self) -> Self {
        Self::lookahead(term, false)
    }

    pub fn repeated<T: Clone + 'static>(
        element: NamedRule<T>,
        list: Atom<Vec<T>>,
        minimum: usize,
    ) -> Self {
        Self::repeat(element, list, minimum, None)
    }

    pub fn repeated_with_separator<T: Clone + 'static>(
        element: NamedRule<T>,
        list: Atom<Vec<T>>,
        separator: Self,
        minimum: usize,
        allow_trailing: bool,
    ) -> Self {
        Self::repeat(element, list, minimum, Some((separator, allow_trailing)))
    }

    fn repeat<T: Clone + 'static>(
        element: NamedRule<T>,
        list: Atom<Vec<T>>,
        minimum: usize,
        separator: Option<(Self, bool)>,
    ) -> Self {
        Self::new(move |state, control| {
            let start = state.mark();
            let mut values = Vec::new();
            loop {
                let before_separator = state.mark();
                let separated = if let Some((term, _)) = &separator
                    && !values.is_empty()
                {
                    if !term.parse(state, control) {
                        state.restore(before_separator);
                        break;
                    }
                    true
                } else {
                    false
                };
                let before_element = state.mark();
                let Some(value) = state.parse(&element) else {
                    if separated && separator.as_ref().is_some_and(|(_, allow)| !allow) {
                        state.restore(start);
                        return false;
                    }
                    state.restore(before_element);
                    break;
                };
                assert!(
                    state.mark() != before_separator || (values.is_empty() && separator.is_some()),
                    "Repeated rule must consume input"
                );
                values.push((*value).clone());
            }
            if values.len() < minimum {
                state.restore(start);
                return false;
            }
            state.scope_mut().put(&list, values);
            true
        })
    }
}

impl Scope {
    pub fn increase_depth() -> Term {
        Term::new(|state, _| {
            state.scope_mut().depth += 1;
            if state.scope().depth <= 512 {
                return true;
            }
            state.store(
                state.mark(),
                SuggestionSupplier::Empty,
                DelayedException::new("argument.nbt.invalid", vec!["Too deep".into()]),
            );
            false
        })
    }

    pub fn decrease_depth() -> Term {
        Term::new(|state, _| {
            state.scope_mut().depth -= 1;
            true
        })
    }
}

impl Dictionary {
    pub fn named<T: 'static>(&mut self, name: &Atom<T>) -> Term {
        self.named_with_alias(name, name)
    }

    pub fn named_with_alias<T: 'static>(&mut self, rule: &Atom<T>, alias: &Atom<T>) -> Term {
        let rule = self.forward(rule);
        let alias = alias.clone();
        Term::new(move |state, _| {
            let Some(value) = state.parse(&rule) else {
                return false;
            };
            state.scope_mut().put_shared(&alias, value);
            true
        })
    }

    pub fn put_complex<T: 'static>(
        &mut self,
        name: &Atom<T>,
        term: Term,
        action: impl Fn(&mut ParseState<'_, '_>) -> Option<T> + 'static,
    ) -> NamedRule<T> {
        self.put(name, move |state: &mut ParseState<'_, '_>| {
            state.scope_mut().push_frame();
            let result = if term.parse(state, &mut Control::Unbound) {
                action(state)
            } else {
                None
            };
            state.scope_mut().pop_frame();
            result
        })
    }

    pub fn put_term<T: 'static>(
        &mut self,
        name: &Atom<T>,
        term: Term,
        action: impl Fn(&Scope) -> T + 'static,
    ) -> NamedRule<T> {
        self.put_complex(name, term, move |state| Some(action(state.scope())))
    }
}
