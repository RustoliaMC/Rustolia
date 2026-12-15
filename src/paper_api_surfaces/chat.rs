use super::text::Component;
use std::time::SystemTime;

pub trait ChatRenderer<P, A> {
    fn render(
        &self,
        source: &P,
        display_name: &Component,
        message: &Component,
        viewer: &A,
    ) -> Component;
}

impl<P, A, F> ChatRenderer<P, A> for F
where
    F: Fn(&P, &Component, &Component, &A) -> Component,
{
    fn render(
        &self,
        source: &P,
        display_name: &Component,
        message: &Component,
        viewer: &A,
    ) -> Component {
        self(source, display_name, message, viewer)
    }
}

pub struct ViewerUnaware<F>(pub F);

impl<F> ViewerUnaware<F> {
    pub fn render<P>(&self, source: &P, display_name: &Component, message: &Component) -> Component
    where
        F: Fn(&P, &Component, &Component) -> Component,
    {
        (self.0)(source, display_name, message)
    }
}

impl<P, A, F> ChatRenderer<P, A> for ViewerUnaware<F>
where
    F: Fn(&P, &Component, &Component) -> Component,
{
    fn render(
        &self,
        source: &P,
        display_name: &Component,
        message: &Component,
        _viewer: &A,
    ) -> Component {
        self.render(source, display_name, message)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultRenderer;

impl<P, A> ChatRenderer<P, A> for DefaultRenderer {
    fn render(
        &self,
        _source: &P,
        display_name: &Component,
        message: &Component,
        _viewer: &A,
    ) -> Component {
        Component::translatable(
            "chat.type.text",
            vec![display_name.clone(), message.clone()],
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Signature(pub Vec<u8>);

/// Adventure signed-message data as exposed by Paper's chat surfaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedMessage {
    pub identity: [u8; 16],
    pub timestamp: SystemTime,
    pub salt: i64,
    pub signature: Option<Signature>,
    pub unsigned_content: Option<Component>,
    pub message: String,
}

impl SignedMessage {
    pub fn is_system(&self) -> bool {
        self.identity == [0; 16]
    }
    pub fn can_delete(&self) -> bool {
        self.signature.is_some()
    }
}
