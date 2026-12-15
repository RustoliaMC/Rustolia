use super::Location;

#[derive(Clone, Debug, PartialEq)]
pub struct PortalEventResult {
    pub to: Location,
    pub search_radius: i32,
    pub create_radius: i32,
    pub can_create_portal: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PortalEvent {
    pub from: Location,
    pub result: Option<PortalEventResult>,
    pub cancelled: bool,
    pub entity_alive: bool,
}

pub fn dispatch_portal_event(
    mut event: PortalEvent,
    dispatch: impl FnOnce(&mut PortalEvent),
) -> Option<PortalEventResult> {
    dispatch(&mut event);
    event
        .result
        .filter(|result| !event.cancelled && event.entity_alive && result.to.world.is_some())
}
