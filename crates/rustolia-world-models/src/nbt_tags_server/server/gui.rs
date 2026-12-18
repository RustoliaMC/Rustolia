//! Headless console, player list, and server statistics.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatsSample {
    pub used_bytes: u64,
    pub max_bytes: u64,
    pub free_bytes: u64,
    pub average_tick_ns: u64,
    pub tps: [f64; 3],
}

impl StatsSample {
    fn percent(bytes: u64, max: u64) -> u128 {
        (u128::from(bytes) * 100)
            .checked_div(u128::from(max))
            .unwrap_or(0)
    }

    pub fn memory_graph_percent(self) -> u8 {
        Self::percent(self.used_bytes, self.max_bytes).min(100) as u8
    }

    pub fn messages(self) -> [String; 3] {
        let tps = self.tps.map(|rate| {
            let rounded = ((rate * 100.0 + 0.5).floor() as i64 as f64 / 100.0).min(20.0);
            let marker = if rate > 21.0 { "*" } else { "" };
            if rounded.fract() == 0.0 {
                format!("{marker}{rounded:.1}")
            } else {
                format!("{marker}{rounded}")
            }
        });
        [
            format!(
                "Memory use: {} mb ({}% free)",
                self.used_bytes / 1_048_576,
                Self::percent(self.free_bytes, self.max_bytes)
            ),
            format!(
                "Avg tick: {:.3} ms",
                self.average_tick_ns as f64 / 1_000_000.0
            ),
            format!("TPS from last 1m, 5m, 15m: {}", tps.join(", ")),
        ]
    }
}

pub struct StatsComponent {
    values: [StatsSample; 256],
    next: usize,
    count: usize,
    closed: bool,
}

impl Default for StatsComponent {
    fn default() -> Self {
        Self {
            values: [StatsSample::default(); 256],
            next: 0,
            count: 0,
            closed: false,
        }
    }
}

impl StatsComponent {
    pub const SAMPLE_INTERVAL_MS: u64 = 500;

    pub fn tick(&mut self, sample: StatsSample) {
        if self.closed {
            return;
        }
        self.values[self.next] = sample;
        self.next = (self.next + 1) % self.values.len();
        self.count = (self.count + 1).min(self.values.len());
    }

    pub fn history(&self) -> impl ExactSizeIterator<Item = &StatsSample> {
        let start = (self.next + self.values.len() - self.count) % self.values.len();
        (0..self.count).map(move |i| &self.values[(start + i) % self.values.len()])
    }

    pub fn graph(&self) -> [u8; 256] {
        std::array::from_fn(|x| {
            self.values[(self.next + x) % self.values.len()].memory_graph_percent()
        })
    }

    pub fn latest(&self) -> Option<&StatsSample> {
        self.history().last()
    }
    pub fn close(&mut self) {
        self.closed = true;
    }
}

#[derive(Default)]
pub struct PlayerListComponent {
    names: Vec<String>,
    tick: u8,
}

impl PlayerListComponent {
    pub fn tick(&mut self, names: impl IntoIterator<Item = impl Into<String>>) {
        if self.tick == 0 {
            self.names = names.into_iter().map(Into::into).collect();
        }
        self.tick = (self.tick + 1) % 20;
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }
}

#[derive(Default)]
pub struct MinecraftServerGui<'a> {
    pub players: PlayerListComponent,
    pub stats: StatsComponent,
    console: String,
    running: bool,
    closed: bool,
    finalizers: Vec<Box<dyn FnOnce() + 'a>>,
}

impl<'a> MinecraftServerGui<'a> {
    pub fn start(&mut self) -> bool {
        if self.closed || self.running {
            return false;
        }
        self.running = true;
        true
    }

    pub fn on_close(&mut self, f: impl FnOnce() + 'a) {
        if self.closed {
            f();
        } else {
            self.finalizers.push(Box::new(f));
        }
    }

    pub fn close(&mut self) {
        self.window_closing(|| {});
    }

    /// Marks the GUI closed before halting the server, then stops metrics and runs finalizers.
    pub fn window_closing(&mut self, halt_server: impl FnOnce()) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.running = false;
        halt_server();
        self.stats.close();
        for finalize in self.finalizers.drain(..) {
            finalize();
        }
    }

    pub fn submit_command(&self, input: &str, run: impl FnOnce(&str)) -> bool {
        let input = input.trim_matches(|c| c <= ' ');
        if self.closed || input.is_empty() {
            return false;
        }
        run(input);
        true
    }

    pub fn print(&mut self, line: &str) {
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                let mut escape = String::from("\x1b[");
                chars.next();
                while let Some(&next) = chars.peek() {
                    if next != ';' && !next.is_ascii_digit() {
                        break;
                    }
                    escape.push(next);
                    chars.next();
                }
                if chars.next().is_none() {
                    self.console.push_str(&escape);
                }
            } else {
                self.console.push(ch);
            }
        }
    }

    pub fn console(&self) -> &str {
        &self.console
    }
}
