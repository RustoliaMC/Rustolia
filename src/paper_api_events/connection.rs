//! Login and configuration events.
use super::*;

payload! { PlayerConnectionValidateLoginEvent {
    connection: Handle, kick_message: Option<Component> => set_kick_message,
} }

impl PlayerConnectionValidateLoginEvent {
    pub fn allow(&self) {
        self.set_kick_message(None);
    }

    pub fn is_allowed(&self) -> bool {
        self.kick_message.borrow().is_none()
    }
}

pub mod configuration {
    use super::*;

    payload! { AsyncPlayerConnectionConfigureEvent { connection: Handle } }
    payload! { PlayerCodeOfConductSendEvent {
        connection: Handle, code_of_conduct: Option<String> => set_code_of_conduct,
    } }
    payload! { PlayerConnectionReconfigureEvent { connection: Handle } }
}
