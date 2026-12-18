//! Configuration tasks and the packets they emit.

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigurationPacket {
    FinishConfiguration,
    CodeOfConduct(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskStart {
    Sent,
    Skipped,
}

pub trait ConfigurationTask {
    fn task_type(&self) -> &'static str;
    fn start(&self, send: &mut dyn FnMut(ConfigurationPacket)) -> TaskStart;
}

#[derive(Default)]
pub struct JoinWorldTask;

impl JoinWorldTask {
    pub const TYPE: &str = "minecraft:join_world";
}

impl ConfigurationTask for JoinWorldTask {
    fn task_type(&self) -> &'static str {
        Self::TYPE
    }
    fn start(&self, send: &mut dyn FnMut(ConfigurationPacket)) -> TaskStart {
        send(ConfigurationPacket::FinishConfiguration);
        TaskStart::Sent
    }
}

pub struct ServerCodeOfConductConfigurationTask<F> {
    code_of_conduct: F,
}

impl<F: Fn() -> Option<String>> ServerCodeOfConductConfigurationTask<F> {
    pub const TYPE: &str = "minecraft:server_code_of_conduct";
    pub fn new(code_of_conduct: F) -> Self {
        Self { code_of_conduct }
    }
}

impl<F: Fn() -> Option<String>> ConfigurationTask for ServerCodeOfConductConfigurationTask<F> {
    fn task_type(&self) -> &'static str {
        Self::TYPE
    }
    fn start(&self, send: &mut dyn FnMut(ConfigurationPacket)) -> TaskStart {
        let Some(code) = (self.code_of_conduct)() else {
            return TaskStart::Skipped;
        };
        send(ConfigurationPacket::CodeOfConduct(code));
        TaskStart::Sent
    }
}
