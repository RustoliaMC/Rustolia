//! The login owns a reserved roster slot during configuration. Its plugin
//! connection is created before brand delivery and adopted by the play join.
use super::{PlayerLocation, Profile, World, roster::Slot};
use crate::level::BuiltinDimension;
use crate::protocol::{ConfigurationRequest, Packet, invalid};
use std::{io, sync::Arc};

#[derive(Clone)]
pub enum ConfigureEvent {
    Open(Profile),
    Links(Option<String>),
    Payload(String, Vec<u8>),
    Cookie(String, Option<Vec<u8>>),
    Async(BuiltinDimension),
    Close,
}
pub type ConfigureEvents = Arc<dyn Fn(i32, ConfigureEvent) -> bool + Send + Sync>;

pub type InitialSpawnEvents = Arc<
    dyn Fn(i32, BuiltinDimension, PlayerLocation, bool) -> Option<(BuiltinDimension, PlayerLocation)>
        + Send + Sync,
>;

pub(super) struct Login<'a> {
    pub world: &'a World,
    pub slot: &'a Slot,
    pub profile: &'a Profile,
    pub events: &'a ConfigureEvents,
}

impl Login<'_> {
    pub(super) fn handle(&self, request: ConfigurationRequest) -> io::Result<Vec<Packet>> {
        let action = match request {
            ConfigurationRequest::Conduct(original, decision) => {
                if let Some(event) = self.world.paper_events.conduct.clone() {
                    let id = self.slot.id;
                    let time = self.world.time.as_ref()
                        .ok_or_else(|| invalid("missing level clock"))?;
                    let edited = time.on_global(self.world, move |_| Ok(event(id, original.clone())))?;
                    let _ = decision.set(edited);
                }
                return Ok(self.slot.take_configuration_packets());
            }
            ConfigurationRequest::Configure(task) => {
                let (complete, done) = std::sync::mpsc::sync_channel(1);
                let events = self.events.clone();
                let id = self.slot.id;
                let dimension = self.world.dimension();
                std::thread::Builder::new()
                    .name("rustolia-configure".into())
                    .spawn(move || {
                        let _ = complete.send(events(id, ConfigureEvent::Async(dimension)));
                    })?;
                let _ = task.set(done);
                return Ok(self.slot.take_configuration_packets());
            }
            ConfigurationRequest::Drain | ConfigurationRequest::PrepareSpawn => {
                return Ok(self.slot.take_configuration_packets());
            }
            ConfigurationRequest::Open => ConfigureEvent::Open(self.profile.clone()),
            ConfigurationRequest::Links(link) => ConfigureEvent::Links(link),
            ConfigurationRequest::Client(info) => {
                self.slot.update_client_options(&info);
                return Ok(self.slot.take_configuration_packets());
            }
            ConfigurationRequest::Message(packet) => {
                if let Some(brand) = packet.brand()? {
                    self.slot.set_brand(brand);
                }
                ConfigureEvent::Payload(packet.channel, packet.data)
            }
            ConfigurationRequest::Cookie(key, value) => {
                if !self.slot.take_cookie(&key) {
                    return Ok(Vec::new());
                }
                ConfigureEvent::Cookie(key, value)
            }
        };
        let event = self.events.clone();
        let id = self.slot.id;
        let time = self
            .world
            .time
            .as_ref()
            .ok_or_else(|| invalid("missing level clock"))?;
        if !time.on_global(self.world, move |_| Ok(event(id, action.clone())))? {
            return Err(invalid("configuration callback rejected packet"));
        }
        Ok(self.slot.take_configuration_packets())
    }
}

impl Drop for Login<'_> {
    fn drop(&mut self) {
        // Also release unadopted sessions if an acknowledgement never arrives.
        (self.events)(self.slot.id, ConfigureEvent::Close);
    }
}
