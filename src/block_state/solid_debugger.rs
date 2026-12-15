//! Scoped diagnostics for blocks whose states disagree about solidity.

use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    ForceSolidOn,
    LargeEnoughCollisionShape,
    HighEnoughCollisionShape,
    ForceSolidOff,
    NullCache,
    EmptyCollisionShape,
    Fallthrough,
}

impl Reason {
    const ALL: [Self; 7] = [
        Self::ForceSolidOn,
        Self::LargeEnoughCollisionShape,
        Self::HighEnoughCollisionShape,
        Self::ForceSolidOff,
        Self::NullCache,
        Self::EmptyCollisionShape,
        Self::Fallthrough,
    ];

    pub const fn causes_solid(self) -> bool {
        matches!(
            self,
            Self::ForceSolidOn | Self::LargeEnoughCollisionShape | Self::HighEnoughCollisionShape
        )
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::ForceSolidOn => "forceSolidOn called on properties",
            Self::LargeEnoughCollisionShape => "collision shape bounds size is large enough",
            Self::HighEnoughCollisionShape => "collision shape bounds are higher than 1",
            Self::ForceSolidOff => "forceSolidOff called on properties",
            Self::NullCache => "cache is null",
            Self::EmptyCollisionShape => "collision shape is empty",
            Self::Fallthrough => "fallthrough",
        }
    }
}

pub struct SolidDebugger {
    reasons: RefCell<Vec<(String, Reason)>>,
    log: Box<dyn Fn(&str)>,
}

thread_local! {
    static ACTIVE: RefCell<Vec<Rc<SolidDebugger>>> = const { RefCell::new(Vec::new()) };
}

struct Scope;

impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.with_borrow_mut(|active| {
            active.pop();
        });
    }
}

impl SolidDebugger {
    pub fn log_and_get(block: &str, reason: Reason) -> bool {
        let debugger = ACTIVE.with_borrow(|active| active.last().cloned());
        if let Some(debugger) = debugger {
            let existing = {
                let mut reasons = debugger.reasons.borrow_mut();
                let existing = reasons
                    .iter()
                    .find(|(name, _)| name == block)
                    .map(|(_, reason)| *reason);
                if existing.is_none() {
                    reasons.push((block.into(), reason));
                }
                existing
            };
            if let Some(existing) =
                existing.filter(|existing| existing.causes_solid() != reason.causes_solid())
            {
                (debugger.log)(&format!(
                    "Block {block} has multiple values for solid. Existing: {} ({}) New: {} ({})",
                    existing.causes_solid(),
                    existing.message(),
                    reason.causes_solid(),
                    reason.message()
                ));
            }
        }
        reason.causes_solid()
    }

    pub fn run_and_dump<T>(
        enabled: bool,
        log: impl Fn(&str) + 'static,
        task: impl FnOnce() -> T,
    ) -> T {
        if !enabled {
            return task();
        }
        let debugger = Rc::new(Self {
            reasons: RefCell::new(Vec::new()),
            log: Box::new(log),
        });
        ACTIVE.with_borrow_mut(|active| active.push(Rc::clone(&debugger)));
        let scope = Scope;
        let result = task();
        drop(scope);
        debugger.dump();
        result
    }

    fn dump(&self) {
        for reason in Reason::ALL {
            let mut names = String::new();
            for (name, first_reason) in &*self.reasons.borrow() {
                if reason == *first_reason {
                    if !names.is_empty() {
                        names.push('\n');
                    }
                    names.push('\t');
                    names.push_str(name);
                }
            }
            if !names.is_empty() {
                let solidity = if reason.causes_solid() {
                    "solid"
                } else {
                    "not solid"
                };
                (self.log)(&format!(
                    "The following blocks are {solidity} because: {}:\n {names}",
                    reason.message()
                ));
            }
        }
    }
}
