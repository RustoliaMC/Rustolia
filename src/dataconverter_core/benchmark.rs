//! Optional conversion timings and the reset operation used by dcbenchmark.

use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use super::DataKind;

pub const COMMAND: &str = "dcbenchmark";
pub const RESET_SUBCOMMAND: &str = "reset";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub mean_micros: f64,
    pub median_micros: f64,
}

#[derive(Default)]
pub struct Benchmark {
    enabled: bool,
    samples: Mutex<BTreeMap<DataKind, Vec<Duration>>>,
}

impl Benchmark {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub fn measure<T, E>(
        &self,
        kind: DataKind,
        convert: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if !self.enabled {
            return convert();
        }
        let start = Instant::now();
        let result = convert()?;
        self.samples
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(kind)
            .or_default()
            .push(start.elapsed());
        Ok(result)
    }

    /// Run the reset subcommand and send its report to the host.
    pub fn execute_reset(
        &self,
        dedicated: bool,
        administrator: bool,
        report: impl FnOnce(BTreeMap<DataKind, Summary>),
    ) -> std::io::Result<i32> {
        report(self.reset(dedicated, administrator)?);
        Ok(0)
    }

    pub fn reset(
        &self,
        dedicated: bool,
        administrator: bool,
    ) -> std::io::Result<BTreeMap<DataKind, Summary>> {
        use std::io::{Error, ErrorKind};
        if dedicated && !administrator {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "administrator permission required",
            ));
        }
        if !self.enabled {
            return Err(Error::new(ErrorKind::Unsupported, "not in benchmark mode"));
        }
        let samples = std::mem::take(
            &mut *self
                .samples
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        );
        Ok(samples
            .into_iter()
            .map(|(kind, mut times)| {
                times.sort_unstable();
                let count = times.len();
                let micros = |time: Duration| time.as_secs_f64() * 1_000_000.0;
                let mean_micros = times.iter().copied().map(micros).sum::<f64>() / count as f64;
                let median_micros =
                    (micros(times[(count - 1) / 2]) + micros(times[count / 2])) / 2.0;
                (
                    kind,
                    Summary {
                        count,
                        mean_micros,
                        median_micros,
                    },
                )
            })
            .collect())
    }
}
