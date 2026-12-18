use std::{
    backtrace::Backtrace,
    error::Error,
    fmt::{self, Write as _},
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Instant,
};

pub trait CrashReportDetail<T>: FnOnce() -> Result<T, CrashCause> {}
impl<T, F: FnOnce() -> Result<T, CrashCause>> CrashReportDetail<T> for F {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashCause {
    pub kind: String,
    pub message: String,
    pub stack: Vec<StackFrame>,
    pub cause: Option<Box<Self>>,
}
impl CrashCause {
    pub fn capture(kind: impl Into<String>, message: impl Into<String>) -> Self {
        let stack = Backtrace::force_capture()
            .to_string()
            .lines()
            .map(StackFrame::rust)
            .collect();
        Self {
            kind: kind.into(),
            message: message.into(),
            stack,
            cause: None,
        }
    }
    fn render(&self, fallback_message: &str) -> String {
        let message = if self.message.is_empty()
            && matches!(
                self.kind.as_str(),
                "NullPointerException" | "StackOverflowError" | "OutOfMemoryError"
            ) {
            fallback_message
        } else {
            &self.message
        };
        let mut result = if message.is_empty() {
            self.kind.clone()
        } else {
            format!("{}: {message}", self.kind)
        };
        for frame in &self.stack {
            let _ = write!(result, "\n\tat {frame}");
        }
        if let Some(cause) = &self.cause {
            let _ = write!(result, "\nCaused by: {}", cause.render(""));
        }
        result
    }
}
impl fmt::Display for CrashCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.render("").fmt(f)
    }
}
impl Error for CrashCause {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as &dyn Error)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    pub class: String,
    pub method: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub native: bool,
}
impl StackFrame {
    fn rust(frame: &str) -> Self {
        Self {
            class: String::new(),
            method: frame.trim().into(),
            file: None,
            line: None,
            native: false,
        }
    }
    fn matches_site(&self, other: &Self) -> bool {
        self.class == other.class
            && self.method == other.method
            && self.file == other.file
            && self.native == other.native
    }
}
impl fmt::Display for StackFrame {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.class.is_empty() {
            return output.write_str(&self.method);
        }
        write!(output, "{}.{}(", self.class, self.method)?;
        if self.native {
            output.write_str("Native Method")?;
        } else if let Some(file) = &self.file {
            output.write_str(file)?;
            if let Some(line) = self.line {
                write!(output, ":{line}")?;
            }
        } else {
            output.write_str("Unknown Source")?;
        }
        output.write_str(")")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportEntry {
    pub key: String,
    pub value: String,
}
impl ReportEntry {
    fn from_detail(key: impl Into<String>, value: Result<Option<String>, CrashCause>) -> Self {
        Self {
            key: key.into(),
            value: match value {
                Ok(Some(value)) => value,
                Ok(None) => "~~NULL~~".into(),
                Err(error) => format!(
                    "~~ERROR~~ {}: {}",
                    error.kind.rsplit('.').next().unwrap_or(&error.kind),
                    error.message
                ),
            },
        }
    }
}
#[derive(Clone, Debug)]
pub struct CrashReportCategory {
    pub title: String,
    pub entries: Vec<ReportEntry>,
    pub stack: Vec<StackFrame>,
}
impl CrashReportCategory {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            entries: Vec::new(),
            stack: Vec::new(),
        }
    }
    pub fn set_detail(&mut self, key: impl Into<String>, value: Option<String>) -> &mut Self {
        self.entries.push(ReportEntry::from_detail(key, Ok(value)));
        self
    }
    pub fn set_detail_with(
        &mut self,
        key: impl Into<String>,
        detail: impl CrashReportDetail<String>,
    ) -> &mut Self {
        self.entries
            .push(ReportEntry::from_detail(key, detail().map(Some)));
        self
    }
    pub fn set_detail_error(&mut self, key: impl Into<String>, error: CrashCause) {
        self.entries.push(ReportEntry::from_detail(key, Err(error)));
    }
    pub fn fill_stack_trace(&mut self, stack: &[StackFrame], nested_offset: usize) -> usize {
        self.stack = stack
            .get(3usize.saturating_add(nested_offset)..)
            .unwrap_or_default()
            .to_vec();
        self.stack.len()
    }
    pub fn validate_stack_trace(
        &mut self,
        source: Option<&StackFrame>,
        next: Option<&StackFrame>,
    ) -> bool {
        if let (Some(source), Some(current)) = (source, self.stack.first())
            && current.matches_site(source)
            && self.stack.get(1) == next
        {
            self.stack[0] = source.clone();
            return true;
        }
        false
    }
    pub fn format_location([x, y, z]: [i32; 3], min_y: i32, max_y: i32) -> String {
        let (sx, sy, sz) = (x >> 4, y >> 4, z >> 4);
        let (rx, rz) = (x >> 9, z >> 9);
        format!(
            "World: ({x},{y},{z}), Section: (at {},{},{} in {sx},{sy},{sz}; chunk contains blocks {},{min_y},{} to {},{max_y},{}), Region: ({rx},{rz}; contains chunks {},{} to {},{}, blocks {},{min_y},{} to {},{max_y},{})",
            x & 15,
            y & 15,
            z & 15,
            x & !15,
            z & !15,
            x | 15,
            z | 15,
            rx << 5,
            rz << 5,
            (rx << 5) | 31,
            (rz << 5) | 31,
            x & !511,
            z & !511,
            x | 511,
            z | 511,
        )
    }
    pub fn format_point([x, y, z]: [f64; 3], min_y: i32, max_y: i32) -> String {
        format!(
            "{x:.2},{y:.2},{z:.2} - {}",
            Self::format_location([x, y, z].map(|n| n.floor() as i32), min_y, max_y)
        )
    }
    pub fn populate_block_details(
        &mut self,
        pos: [i32; 3],
        min_y: i32,
        max_y: i32,
        state: impl fmt::Display,
    ) {
        self.set_detail("Block", Some(state.to_string()));
        self.set_detail(
            "Block location",
            Some(Self::format_location(pos, min_y, max_y)),
        );
    }
    pub fn append_details(&self, output: &mut String) {
        let _ = write!(output, "-- {} --\nDetails:", self.title);
        append_entries(output, &self.entries);
        if !self.stack.is_empty() {
            output.push_str("\nStacktrace:");
            for frame in &self.stack {
                let _ = write!(output, "\n\tat {frame}");
            }
        }
    }
}
fn append_entries(output: &mut String, entries: &[ReportEntry]) {
    for entry in entries {
        let _ = write!(output, "\n\t{}: {}", entry.key, entry.value);
    }
}

#[derive(Clone, Debug, Default)]
pub struct SystemReport {
    pub entries: Vec<ReportEntry>,
}
impl SystemReport {
    pub fn new(version: &super::version::WorldVersion) -> Self {
        let mut report = Self::default();
        report.set_detail("Minecraft Version", &version.name);
        report.set_detail("Minecraft Version ID", &version.id);
        report.set_detail(
            "Operating System",
            format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
        );
        report.set_detail_with("CPUs", || {
            std::thread::available_parallelism()
                .map(|count| count.to_string())
                .map_err(|error| CrashCause::capture("IoError", error.to_string()))
        });
        report
    }
    pub fn set_detail(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.entries
            .push(ReportEntry::from_detail(key, Ok(Some(value.into()))));
    }
    pub fn set_detail_with(
        &mut self,
        key: impl Into<String>,
        value: impl CrashReportDetail<String>,
    ) {
        self.entries
            .push(ReportEntry::from_detail(key, value().map(Some)));
    }
    /// Attach diagnostics supplied by the runtime or operating-system collector.
    pub fn collect(
        &mut self,
        group: impl Into<String>,
        probe: impl CrashReportDetail<Vec<ReportEntry>>,
    ) {
        match probe() {
            Ok(entries) => self.entries.extend(entries),
            Err(error) => self
                .entries
                .push(ReportEntry::from_detail(group, Err(error))),
        }
    }
    pub fn size_in_mib(bytes: i64) -> f32 {
        bytes as f32 / 1_048_576.0
    }
    pub fn append_details(&self, output: &mut String) {
        output.push_str("-- System Details --\nDetails:");
        append_entries(output, &self.entries);
    }
    pub fn to_line_separated_string(&self) -> String {
        self.entries
            .iter()
            .map(|entry| format!("{}: {}", entry.key, entry.value))
            .collect::<Vec<_>>()
            .join(if cfg!(windows) { "\r\n" } else { "\n" })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReportType {
    pub header: &'static str,
    pub nuggets: &'static [&'static str],
}
impl ReportType {
    pub fn error_comment(self, nanos: u128) -> &'static str {
        if self.nuggets.is_empty() {
            "Witty comment unavailable :("
        } else {
            self.nuggets[(nanos % self.nuggets.len() as u128) as usize]
        }
    }
    pub fn append_header(self, output: &mut String, nanos: u128, brand: &str, extra: &[&str]) {
        let _ = writeln!(
            output,
            "---- {} ----\n// {}\n---- DO NOT REPORT TO PAPER/FOLIA, REPORT TO {} INSTEAD ----",
            self.header,
            self.error_comment(nanos),
            brand.to_uppercase()
        );
        for comment in extra {
            let _ = writeln!(output, "// {comment}");
        }
        output.push('\n');
    }
}
static REPORT_TIMER: LazyLock<Instant> = LazyLock::new(Instant::now);

#[derive(Clone, Debug)]
pub struct CrashReport {
    pub title: String,
    pub exception: CrashCause,
    pub categories: Vec<CrashReportCategory>,
    pub system_report: SystemReport,
    pub head: Vec<StackFrame>,
    save_file: Option<PathBuf>,
    tracking_stack_trace: bool,
}
impl CrashReport {
    pub fn new(
        title: impl Into<String>,
        exception: CrashCause,
        system_report: SystemReport,
    ) -> Self {
        Self {
            title: title.into(),
            exception,
            categories: Vec::new(),
            system_report,
            head: Vec::new(),
            save_file: None,
            tracking_stack_trace: true,
        }
    }
    pub fn add_category(&mut self, title: impl Into<String>) -> &mut CrashReportCategory {
        self.categories.push(CrashReportCategory::new(title));
        self.categories.last_mut().expect("just inserted")
    }
    pub fn add_category_with_stack(
        &mut self,
        title: impl Into<String>,
        current_stack: &[StackFrame],
        nested_offset: usize,
    ) -> &mut CrashReportCategory {
        let mut category = CrashReportCategory::new(title);
        if self.tracking_stack_trace {
            let size = category.fill_stack_trace(current_stack, nested_offset);
            let exception_stack = &self.exception.stack;
            let index = exception_stack.len().checked_sub(size);
            let source = index.and_then(|index| exception_stack.get(index));
            let next = index.and_then(|index| exception_stack.get(index + 1));
            self.tracking_stack_trace = category.validate_stack_trace(source, next);
            if let Some(index) = index.filter(|&index| index < exception_stack.len()) {
                self.head = exception_stack[..index].to_vec();
            } else {
                self.tracking_stack_trace = false;
            }
        }
        self.categories.push(category);
        self.categories.last_mut().expect("just inserted")
    }
    pub fn append_details(&self, output: &mut String, thread: &str) {
        let fallback = self
            .categories
            .first()
            .and_then(|category| category.stack.first());
        if !self.head.is_empty() || fallback.is_some() {
            let _ = writeln!(output, "-- Head --\nThread: {thread}\nStacktrace:");
            if self.head.is_empty() {
                if let Some(frame) = fallback {
                    let _ = writeln!(output, "\tat {frame}");
                }
            } else {
                for frame in &self.head {
                    let _ = writeln!(output, "\tat {frame}");
                }
            }
            output.push('\n');
        }
        for category in &self.categories {
            category.append_details(output);
            output.push_str("\n\n");
        }
        self.system_report.append_details(output);
    }
    pub fn friendly_report(
        &self,
        kind: ReportType,
        time: &str,
        brand: &str,
        extra: &[&str],
    ) -> String {
        let mut output = String::new();
        kind.append_header(&mut output, REPORT_TIMER.elapsed().as_nanos(), brand, extra);
        let _ = write!(
            output,
            "Time: {time}\nDescription: {}\n\n{}\n\nA detailed walkthrough of the error, its code path and all known details is as follows:\n{}\n\n",
            self.title,
            self.exception.render(&self.title),
            "-".repeat(87)
        );
        self.append_details(
            &mut output,
            std::thread::current().name().unwrap_or("unnamed"),
        );
        output
    }
    pub fn save_file(&self) -> Option<&Path> {
        self.save_file.as_deref()
    }
    pub fn save_to_file(
        &mut self,
        path: &Path,
        kind: ReportType,
        time: &str,
        brand: &str,
        extra: &[&str],
    ) -> io::Result<bool> {
        if self.save_file.is_some() {
            return Ok(false);
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::File::create(path)?;
        file.write_all(self.friendly_report(kind, time, brand, extra).as_bytes())?;
        file.flush()?;
        self.save_file = Some(path.into());
        Ok(true)
    }
    pub fn preload(system_report: SystemReport) {
        let report = Self::new(
            "Don't panic!",
            CrashCause::capture("Error", ""),
            system_report,
        );
        let _ = report.friendly_report(ReportType::CRASH, "", "Canvas", &[]);
    }
    pub fn from_error(
        title: impl Into<String>,
        error: &(dyn Error + 'static),
        system_report: SystemReport,
    ) -> Self {
        if let Some(reported) = error.downcast_ref::<ReportedException>() {
            return (*reported.0).clone();
        }
        Self::new(
            title,
            CrashCause::capture("Error", error.to_string()),
            system_report,
        )
    }
}
#[derive(Debug)]
pub struct ReportedException(pub Box<CrashReport>);
impl fmt::Display for ReportedException {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.title.fmt(output)
    }
}
impl Error for ReportedException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0.exception)
    }
}

impl ReportType {
    pub const CRASH: Self = Self {
        header: "Minecraft Crash Report",
        nuggets: &[
            "Who set us up the TNT?",
            "Everything's going to plan. No, really, that was supposed to happen.",
            "Uh... Did I do that?",
            "Oops.",
            "Why did you do that?",
            "I feel sad now :(",
            "My bad.",
            "I'm sorry, Dave.",
            "I let you down. Sorry :(",
            "On the bright side, I bought you a teddy bear!",
            "Daisy, daisy...",
            "Oh - I know what I did wrong!",
            "Hey, that tickles! Hehehe!",
            "I blame Dinnerbone.",
            "You should try our sister game, Minceraft!",
            "Don't be sad. I'll do better next time, I promise!",
            "Don't be sad, have a hug! <3",
            "I just don't know what went wrong :(",
            "Shall we play a game?",
            "Quite honestly, I wouldn't worry myself about that.",
            "I bet Cylons wouldn't have this problem.",
            "Sorry :(",
            "Surprise! Haha. Well, this is awkward.",
            "Would you like a cupcake?",
            "Hi. I'm Minecraft, and I'm a crashaholic.",
            "Ooh. Shiny.",
            "This doesn't make any sense!",
            "Why is it breaking :(",
            "Don't do that.",
            "Ouch. That hurt :(",
            "You're mean.",
            "This is a token for 1 free hug. Redeem at your nearest Mojangsta: [~~HUG~~]",
            "There are four lights!",
            "But it works on my machine.",
        ],
    };
    pub const PROFILE: Self = Self {
        header: "Minecraft Profiler Results",
        nuggets: &[
            "I'd Rather Be Surfing",
            "Shiny numbers!",
            "Am I not running fast enough? :(",
            "I'm working as hard as I can!",
            "Will I ever be good enough for you? :(",
            "Speedy. Zoooooom!",
            "Hello world",
            "40% better than a crash report.",
            "Now with extra numbers",
            "Now with less numbers",
            "Now with the same numbers",
            "You should add flames to things, it makes them go faster!",
            "Do you feel the need for... optimization?",
            "*cracks redstone whip*",
            "Maybe if you treated it better then it'll have more motivation to work faster! Poor server.",
        ],
    };
    pub const TEST: Self = Self {
        header: "Minecraft Test Report",
        nuggets: &[
            "Don't mind me",
            "One day I will be a real crash!",
            "Booo! Haha, did I scare you?",
            "Help, I'm trapped in a report factory!",
            "Have I answered your question?",
            "No hugs here, sorry",
            "I Can't Believe It's Not A Crash Report!",
            "Where's the kaboom!?",
        ],
    };
    pub const NETWORK_PROTOCOL_ERROR: Self = Self {
        header: "Minecraft Network Protocol Error Report",
        nuggets: &[
            "0xBADF00D",
            "+'${`%&NO CARRIER",
            "Please insert The Internet CD #4",
            "Sabotage!",
            "Are you sure you are not moving wrongly?",
            "This time is not my fault, I promise!",
            "All lines are down!",
            "Maybe a shark bit some cable",
            "404",
            "I'm sorry, I don't speak that language",
            "What we've got here is failure to communicate",
            "It's the tubes, they're clogged!",
            "Abort, Retry, Ignore?",
            "Could be worse, I guess",
            "Wait, was the last bit one or zero?",
            "Too many suspicious packets",
            "Don't worry, I'll be fine",
            "Maybe this time it will work!",
            "I heard pigeons are more reliable",
        ],
    };
    pub const CHUNK_IO_ERROR: Self = Self {
        header: "Minecraft Chunk IO Error Report",
        nuggets: &[
            "I have failed you!",
            "Let's not do it again...",
            "Worst magic trick ever!",
            "Remember to backup your worlds regularly",
            "Pirates stole your chunk!",
            "Ker-chunk!",
            "Ideally, this shouldn't be here",
            "Let's hope it wasn't anything important",
            "Computers were a mistake",
            "Welp",
            "Not my proudest moment",
            "Who needs blocks in a block game, right?",
            "This chunk is no more...it has ceased to be...this is an EX-chunk",
            "loss.mca",
        ],
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crash_report_renders_category_errors_and_negative_world_coordinates() {
        let exception = CrashCause {
            kind: "NullPointerException".into(),
            message: String::new(),
            stack: Vec::new(),
            cause: None,
        };
        let mut report =
            CrashReport::new("test failure", exception.clone(), SystemReport::default());
        let category = report.add_category("Chunk");
        category.set_detail("Value", None);
        category.set_detail_error("Probe", exception);
        category.populate_block_details([-1, 0, -513], -64, 319, "minecraft:stone");
        let report =
            report.friendly_report(ReportType::CRASH, "2026-09-15 11:20:48", "Canvas", &[]);
        assert!(report.contains("NullPointerException: test failure"));
        assert!(report.contains("Value: ~~NULL~~"));
        assert!(report.contains("Probe: ~~ERROR~~ NullPointerException:"));
        assert!(report.contains("Region: (-1,-2; contains chunks -32,-64 to -1,-33, blocks -512,-64,-1024 to -1,319,-513)"));
    }
}
