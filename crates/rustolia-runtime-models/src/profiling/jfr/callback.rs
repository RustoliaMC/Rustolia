//! Explicit completion for timed recording events.
#[must_use]
pub struct ProfiledDuration(Box<dyn FnOnce(bool) + Send>);

impl ProfiledDuration {
    pub(crate) fn new(finish: impl FnOnce(bool) + Send + 'static) -> Self {
        Self(Box::new(finish))
    }

    pub fn finish(self, success: bool) {
        (self.0)(success);
    }
}
