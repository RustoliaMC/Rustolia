//! Read-only server tick metrics for a management host.

pub const SERVER_STATISTICS_NAME: &str = "net.minecraft.server:type=Server";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StatisticValue<'a> {
    TickTimes(&'a [i64]),
    AverageTickTime(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeDescription {
    pub name: &'static str,
    pub description: &'static str,
    pub java_type: &'static str,
    pub readable: bool,
    pub writable: bool,
}

pub trait ServerTickMetrics {
    fn tick_times_nanos(&self) -> &[i64];
    fn current_smoothed_tick_time(&self) -> f32;
}

pub struct MinecraftServerStatistics<S> {
    server: S,
}

impl<S: ServerTickMetrics> MinecraftServerStatistics<S> {
    pub const CLASS_NAME: &str = "MinecraftServerStatistics";
    pub const DESCRIPTION: &str = "metrics for dedicated server";
    pub const ATTRIBUTES: [AttributeDescription; 2] = [
        AttributeDescription {
            name: "tickTimes",
            description: "Historical tick times (ms)",
            java_type: "long[]",
            readable: true,
            writable: false,
        },
        AttributeDescription {
            name: "averageTickTime",
            description: "Current average tick time (ms)",
            java_type: "long",
            readable: true,
            writable: false,
        },
    ];

    pub fn new(server: S) -> Self {
        Self { server }
    }

    pub fn register_jmx_monitoring<E>(
        server: S,
        register: impl FnOnce(&str, Self) -> Result<(), E>,
    ) -> Result<(), E> {
        register(SERVER_STATISTICS_NAME, Self::new(server))
    }

    pub fn get_attribute(&self, name: &str) -> Option<StatisticValue<'_>> {
        match name {
            "tickTimes" => Some(StatisticValue::TickTimes(self.server.tick_times_nanos())),
            "averageTickTime" => Some(StatisticValue::AverageTickTime(
                self.server.current_smoothed_tick_time(),
            )),
            _ => None,
        }
    }

    pub fn get_attributes<'a, 'name>(
        &'a self,
        names: impl IntoIterator<Item = &'name str>,
    ) -> Vec<(&'name str, StatisticValue<'a>)> {
        names
            .into_iter()
            .filter_map(|name| self.get_attribute(name).map(|value| (name, value)))
            .collect()
    }

    pub fn set_attribute(&self, _: &str, _: StatisticValue<'_>) {}

    pub fn set_attributes(
        &self,
        _: &[(&str, StatisticValue<'_>)],
    ) -> Vec<(&str, StatisticValue<'_>)> {
        Vec::new()
    }

    pub fn invoke(&self, _: &str) -> Option<StatisticValue<'_>> {
        None
    }

    pub fn get_mbean_info(&self) -> &[AttributeDescription] {
        &Self::ATTRIBUTES
    }
}

impl<S: ServerTickMetrics + ?Sized> ServerTickMetrics for &S {
    fn tick_times_nanos(&self) -> &[i64] {
        (*self).tick_times_nanos()
    }

    fn current_smoothed_tick_time(&self) -> f32 {
        (*self).current_smoothed_tick_time()
    }
}
