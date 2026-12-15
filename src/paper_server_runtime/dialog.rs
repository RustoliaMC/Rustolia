use super::{
    Key,
    connection::ConnectionHandle,
    persistence::{Compound, Tag},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaperDialog<D> {
    Registered(Key),
    Direct(D),
}

#[derive(Debug, Clone, Copy)]
pub struct PaperDialogResponseView<'a>(&'a Compound);

impl<'a> PaperDialogResponseView<'a> {
    pub fn unvalidated(payload: &'a Compound) -> Self {
        Self(payload)
    }
    pub fn payload(self) -> &'a Compound {
        self.0
    }
    pub fn text(self, key: &str) -> Option<&'a str> {
        match self.0.get(key)? {
            Tag::String(value) => Some(value),
            _ => None,
        }
    }
    pub fn boolean(self, key: &str) -> Option<bool> {
        match self.0.get(key)? {
            Tag::Byte(n) => Some(*n != 0),
            Tag::Short(n) => Some(*n as i8 != 0),
            Tag::Int(n) => Some(*n as i8 != 0),
            Tag::Long(n) => Some(*n as i8 != 0),
            Tag::Float(n) => Some((n.floor() as i32) as i8 != 0),
            Tag::Double(n) => Some((n.floor() as i32) as i8 != 0),
            _ => None,
        }
    }
    pub fn float(self, key: &str) -> Option<f32> {
        match self.0.get(key)? {
            Tag::Byte(n) => Some(f32::from(*n)),
            Tag::Short(n) => Some(f32::from(*n)),
            Tag::Int(n) => Some(*n as f32),
            Tag::Long(n) => Some(*n as f32),
            Tag::Float(n) => Some(*n),
            Tag::Double(n) => Some(*n as f32),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaperPlayerCustomClickEvent {
    pub key: Key,
    pub connection: ConnectionHandle,
    pub payload: Option<Tag>,
}

impl PaperPlayerCustomClickEvent {
    pub fn dialog_response(&self) -> Option<PaperDialogResponseView<'_>> {
        match self.payload.as_ref()? {
            Tag::Compound(payload) => Some(PaperDialogResponseView::unvalidated(payload)),
            _ => None,
        }
    }
}
