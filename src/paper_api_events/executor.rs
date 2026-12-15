//! Typed counterpart to Paper’s event executor factory and method-handle template.
use super::{EventContext, EventKind, Payload, sealed};

type Callback = dyn Fn(&EventContext, &dyn sealed::Projection) -> bool + Send + Sync;

/// The typed closure replaces Paper's reflective executor and hidden-class
/// template. Its type check also accepts inherited payloads on shared lists.
pub struct EventExecutor {
    pub(super) kind: EventKind,
    pub(super) callback: Box<Callback>,
}

impl EventExecutor {
    pub fn new<P: Payload>(callback: impl Fn(&EventContext, &P) + Send + Sync + 'static) -> Self {
        Self {
            kind: P::KIND,
            callback: Box::new(move |context, payload| {
                let Some(projected) = payload
                    .project(P::KIND)
                    .and_then(|value| value.downcast_ref::<P>())
                else {
                    return false;
                };
                callback(context, projected);
                true
            }),
        }
    }
}
