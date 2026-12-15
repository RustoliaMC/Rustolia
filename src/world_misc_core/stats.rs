use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatFormatter {
    #[default]
    Default,
    DivideByTen,
    Distance,
    Time,
}
impl StatFormatter {
    pub fn format(self, value: i32) -> String {
        match self {
            Self::Default => {
                let digits = value.unsigned_abs().to_string();
                let mut result = if value < 0 {
                    String::from("-")
                } else {
                    String::new()
                };
                for (idx, digit) in digits.bytes().enumerate() {
                    if idx > 0 && (digits.len() - idx).is_multiple_of(3) {
                        result.push(',');
                    }
                    result.push(char::from(digit));
                }
                result
            }
            Self::DivideByTen => format!("{:.2}", f64::from(value) * 0.1),
            Self::Distance => {
                let meters = f64::from(value) / 100.0;
                let km = meters / 1000.0;
                if km > 0.5 {
                    format!("{km:.2} km")
                } else if meters > 0.5 {
                    format!("{meters:.2} m")
                } else {
                    format!("{value} cm")
                }
            }
            Self::Time => {
                let seconds = f64::from(value) / 20.0;
                let minutes = seconds / 60.0;
                let hours = minutes / 60.0;
                let days = hours / 24.0;
                let years = days / 365.0;
                for (amount, unit) in [(years, "y"), (days, "d"), (hours, "h"), (minutes, "min")] {
                    if amount > 0.5 {
                        return format!("{amount:.2} {unit}");
                    }
                }
                if seconds.abs() >= 10_000_000.0 {
                    // Java's Double.toString uses uppercase scientific notation at 1e7.
                    let centiseconds = (u64::from(value.unsigned_abs()) * 5).to_string();
                    let exponent = centiseconds.len() - 3;
                    let fraction = centiseconds[1..].trim_end_matches('0');
                    let fraction = if fraction.is_empty() { "0" } else { fraction };
                    format!("-{}.{fraction}E{exponent} s", &centiseconds[..1])
                } else {
                    format!("{seconds:?} s")
                }
            }
        }
    }
}
#[derive(Clone, Debug)]
pub struct Stat<T> {
    pub value: Arc<T>,
    pub formatter: StatFormatter,
}
/// Registered numeric IDs stand for Java registry object identity.
#[derive(Debug)]
pub struct StatType<T> {
    pub display_name: String,
    registry: Vec<Arc<T>>,
    stats: HashMap<usize, Stat<T>>,
}
impl<T> StatType<T> {
    pub fn new(display_name: impl Into<String>, registry: impl IntoIterator<Item = T>) -> Self {
        Self {
            display_name: display_name.into(),
            registry: registry.into_iter().map(Arc::new).collect(),
            stats: HashMap::new(),
        }
    }
    pub fn registry(&self) -> &[Arc<T>] {
        &self.registry
    }
    pub fn contains(&self, id: usize) -> bool {
        self.stats.contains_key(&id)
    }
    pub fn get(&mut self, id: usize) -> Option<&Stat<T>> {
        self.get_with(id, StatFormatter::Default)
    }
    pub fn get_with(&mut self, id: usize, formatter: StatFormatter) -> Option<&Stat<T>> {
        let value = self.registry.get(id)?;
        Some(self.stats.entry(id).or_insert_with(|| Stat {
            value: value.clone(),
            formatter,
        }))
    }
    pub fn decode_registry_id(&mut self, id: usize) -> Option<&Stat<T>> {
        self.get(id)
    }
    pub fn encode_registry_id(&self, stat: &Stat<T>) -> Option<usize> {
        self.registry
            .iter()
            .position(|entry| Arc::ptr_eq(entry, &stat.value))
    }
    pub fn iter(&self) -> impl Iterator<Item = &Stat<T>> {
        self.stats.values()
    }
}
#[cfg(test)]
mod tests {
    use super::StatFormatter::*;
    #[test]
    fn canvas_formatter_boundaries() {
        assert_eq!(Default.format(i32::MIN), "-2,147,483,648");
        assert_eq!(DivideByTen.format(-23), "-2.30");
        assert_eq!(Distance.format(50), "50 cm");
        assert_eq!(Distance.format(51), "0.51 m");
        assert_eq!(Distance.format(50_000), "500.00 m");
        assert_eq!(Distance.format(50_001), "0.50 km");
        assert_eq!(Time.format(600), "30.0 s");
        assert_eq!(Time.format(601), "0.50 min");
        assert_eq!(Time.format(-21), "-1.05 s");
        assert_eq!(Time.format(i32::MAX), "3.40 y");
        assert_eq!(Time.format(i32::MIN), "-1.073741824E8 s");
        assert_eq!(Time.format(-200_000_000), "-1.0E7 s");
    }
}
