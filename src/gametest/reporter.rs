use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use crate::{
    chat::{Component, TextColor},
    phys::BlockPos,
};

use super::{
    ExhaustedAttemptsException, GameTestException, GameTestWorld, RetryOptions, TestAttempt,
    TestStatus,
};

pub trait TestReporter {
    fn on_test_failed(&mut self, test: &TestAttempt);
    fn on_test_success(&mut self, test: &TestAttempt);
    fn finish(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct GlobalTestReporter {
    delegate: Box<dyn TestReporter>,
}
impl Default for GlobalTestReporter {
    fn default() -> Self {
        Self {
            delegate: Box::new(LogTestReporter::default()),
        }
    }
}
impl GlobalTestReporter {
    pub fn replace_with(&mut self, delegate: impl TestReporter + 'static) {
        self.delegate = Box::new(delegate);
    }
}
impl TestReporter for GlobalTestReporter {
    fn on_test_failed(&mut self, test: &TestAttempt) {
        self.delegate.on_test_failed(test);
    }
    fn on_test_success(&mut self, test: &TestAttempt) {
        self.delegate.on_test_success(test);
    }
    fn finish(&mut self) -> io::Result<()> {
        self.delegate.finish()
    }
}

#[derive(Default)]
pub struct LogTestReporter;
impl TestReporter for LogTestReporter {
    fn on_test_failed(&mut self, test: &TestAttempt) {
        let position = test
            .position
            .as_ref()
            .map_or_else(String::new, |pos| short_pos(pos.pos));
        let Some(error) = &test.error else {
            return;
        };
        if test.is_required() {
            eprintln!("{} failed at {}! {}", test.id, position, error);
        } else {
            eprintln!("(optional) {} failed at {}. {}", test.id, position, error);
        }
    }
    fn on_test_success(&mut self, _test: &TestAttempt) {}
}

pub struct JUnitLikeTestReporter {
    destination: PathBuf,
    timestamp: String,
    start: Instant,
    elapsed_ms: Option<u64>,
    cases: Vec<TestAttempt>,
}
impl JUnitLikeTestReporter {
    pub fn new(destination: impl Into<PathBuf>) -> Self {
        Self::with_timestamp(destination, iso_instant(SystemTime::now()))
    }

    pub fn with_timestamp(destination: impl Into<PathBuf>, timestamp: impl Into<String>) -> Self {
        Self {
            destination: destination.into(),
            timestamp: timestamp.into(),
            start: Instant::now(),
            elapsed_ms: None,
            cases: Vec::new(),
        }
    }

    /// Attribute order and empty element syntax match the default DOM transformer.
    pub fn xml(&self, elapsed_ms: Option<u64>) -> io::Result<String> {
        let mut output = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><testsuite><testsuite",
        );
        if let Some(time) = elapsed_ms {
            attribute(&mut output, "time", &seconds(time))?;
        }
        attribute(&mut output, "timestamp", &self.timestamp)?;
        if self.cases.is_empty() {
            output.push_str("/></testsuite>");
            return Ok(output);
        }
        output.push('>');
        for test in &self.cases {
            output.push_str("<testcase");
            attribute(
                &mut output,
                "classname",
                test.test.data().structure.as_str(),
            )?;
            attribute(&mut output, "name", test.id.as_str())?;
            attribute(&mut output, "time", &seconds(test.run_time_ms))?;
            let Some(error) = &test.error else {
                output.push_str("/>");
                continue;
            };
            let tag = if test.is_required() {
                "failure"
            } else {
                "skipped"
            };
            output.push_str("><");
            output.push_str(tag);
            let position = test
                .position
                .as_ref()
                .map_or_else(String::new, |pos| short_pos(pos.pos));
            attribute(&mut output, "message", &format!("({position}) {error}"))?;
            output.push_str("/></testcase>");
        }
        output.push_str("</testsuite></testsuite>");
        Ok(output)
    }

    pub fn save(&self, destination: impl AsRef<Path>) -> io::Result<()> {
        fs::write(destination, self.xml(self.elapsed_ms)?)
    }
}
impl TestReporter for JUnitLikeTestReporter {
    fn on_test_failed(&mut self, test: &TestAttempt) {
        self.cases.push(test.clone());
    }
    fn on_test_success(&mut self, test: &TestAttempt) {
        self.cases.push(test.clone());
    }
    fn finish(&mut self) -> io::Result<()> {
        self.elapsed_ms
            .get_or_insert_with(|| self.start.elapsed().as_millis() as u64);
        self.save(&self.destination)
    }
}

fn short_pos([x, y, z]: BlockPos) -> String {
    format!("{x}, {y}, {z}")
}

fn seconds(ms: u64) -> String {
    if ms >= 10_000_000_000 {
        let scientific = format!("{:e}", ms as f64 / 1000.0);
        let (mantissa, exponent) = scientific.split_once('e').unwrap();
        return if mantissa.contains('.') {
            format!("{mantissa}E{exponent}")
        } else {
            format!("{mantissa}.0E{exponent}")
        };
    }
    let fraction = format!("{:03}", ms % 1000);
    let fraction = fraction.trim_end_matches('0');
    format!(
        "{}.{}",
        ms / 1000,
        if fraction.is_empty() { "0" } else { fraction }
    )
}

fn attribute(output: &mut String, name: &str, value: &str) -> io::Result<()> {
    use std::fmt::Write;
    write!(output, " {name}=\"").unwrap();
    for ch in value.chars() {
        let escaped = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\t' => "&#9;",
            '\n' => "&#10;",
            '\r' => "&#13;",
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {
                return Err(super::data::invalid(format!(
                    "An invalid XML character (Unicode: 0x{:x}) was found",
                    u32::from(ch)
                )));
            }
            _ if u32::from(ch) > 0xffff => {
                write!(output, "&#{};", u32::from(ch)).unwrap();
                continue;
            }
            _ => {
                output.push(ch);
                continue;
            }
        };
        output.push_str(escaped);
    }
    output.push('"');
    Ok(())
}

fn iso_instant(time: SystemTime) -> String {
    let nanos = match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    };
    let epoch = nanos.div_euclid(1_000_000_000);
    let fraction = nanos.rem_euclid(1_000_000_000);
    let within_day = epoch.rem_euclid(86_400);
    let (hour, min, sec) = (within_day / 3600, within_day / 60 % 60, within_day % 60);
    // Convert days since the Unix epoch using 400-year Gregorian cycles.
    let march_epoch = epoch.div_euclid(86_400) + 719_468;
    let era = march_epoch.div_euclid(146_097);
    let day_of_era = march_epoch.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = era * 400 + year_of_era + i128::from(month <= 2);
    let suffix = if fraction == 0 {
        String::new()
    } else if fraction % 1_000_000 == 0 {
        format!(".{:03}", fraction / 1_000_000)
    } else if fraction % 1000 == 0 {
        format!(".{:06}", fraction / 1000)
    } else {
        format!(".{fraction:09}")
    };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}{suffix}Z")
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ReportGameListener {
    pub attempts: i32,
    pub successes: i32,
}
impl ReportGameListener {
    pub fn test_structure_loaded(&mut self) {
        self.attempts += 1;
    }

    pub fn complete(
        &mut self,
        test: &TestAttempt,
        retry: RetryOptions,
        world: &mut dyn GameTestWorld,
        reporter: &mut dyn TestReporter,
    ) -> bool {
        let data = test.test.data();
        let passed = test.has_succeeded();
        let flaky = data.max_attempts > 1;
        if passed {
            self.successes += 1;
        }
        if !passed && !flaky {
            report_failure(test, world, reporter, None);
        }
        if retry.has_retries() && (passed || !flaky) {
            let mut progress = format!(
                "[Run: {:4}, Ok: {:4}, Fail: {:4}",
                self.attempts,
                self.successes,
                self.attempts - self.successes
            );
            if !retry.unlimited_tries() {
                progress.push_str(&format!(
                    ", Left: {:4}",
                    retry.number_of_tries - self.attempts
                ));
            }
            progress.push(']');
            let status = if passed { "passed" } else { "failed" };
            let text = format!("{progress:53}{} {status}! {}ms", test.id, test.run_time_ms);
            if passed {
                report_passed(test, world, reporter, text);
            } else {
                say(world, "red", text);
            }
            return retry.has_tries_left(self.attempts, self.successes);
        }
        if passed {
            if !flaky {
                report_passed(
                    test,
                    world,
                    reporter,
                    format!(
                        "{} passed! ({}ms / {}gameticks)",
                        test.id, test.run_time_ms, test.tick
                    ),
                );
                return false;
            }
            if self.successes >= data.required_successes {
                report_passed(
                    test,
                    world,
                    reporter,
                    format!(
                        "{} passed {} times of {} attempts.",
                        test.id, self.successes, self.attempts
                    ),
                );
                return false;
            }
            say(
                world,
                "green",
                format!(
                    "Flaky test {} succeeded, attempt: {} successes: {}",
                    test.id, self.attempts, self.successes
                ),
            );
            return true;
        }
        if !flaky {
            return false;
        }
        let mut text = format!(
            "Flaky test {} failed, attempt: {}/{}",
            test.id, self.attempts, data.max_attempts
        );
        if data.required_successes > 1 {
            text.push_str(&format!(
                ", successes: {} ({} required)",
                self.successes, data.required_successes
            ));
        }
        say(world, "yellow", text);
        if data.max_attempts - self.attempts + self.successes >= data.required_successes {
            return true;
        }
        if let Some(error) = &test.error {
            report_failure(
                test,
                world,
                reporter,
                Some(ExhaustedAttemptsException {
                    attempts: self.attempts,
                    successes: self.successes,
                    required_successes: data.required_successes,
                    max_attempts: data.max_attempts,
                    cause: error.clone(),
                }),
            );
        }
        false
    }
}

fn say(world: &mut dyn GameTestWorld, color: &str, text: String) {
    world.send_message(Component::literal(text).with_color(TextColor::named(color).unwrap()));
}
fn report_passed(
    test: &TestAttempt,
    world: &mut dyn GameTestWorld,
    reporter: &mut dyn TestReporter,
    message: String,
) {
    if let Some(pos) = &test.position {
        world.set_test_status(pos, TestStatus::Success);
    }
    say(world, "green", message);
    reporter.on_test_success(test);
}
fn report_failure(
    test: &TestAttempt,
    world: &mut dyn GameTestWorld,
    reporter: &mut dyn TestReporter,
    exhausted: Option<ExhaustedAttemptsException>,
) {
    let Some(error) = &test.error else {
        return;
    };
    let (description, message) = if let Some(exhausted) = exhausted {
        (
            Component::literal(exhausted.to_string()),
            format!("{exhausted} cause: {error}"),
        )
    } else {
        let description = if error.is_assertion() {
            error.description()
        } else {
            Component::literal(error.to_string())
        };
        (description, error.to_string())
    };
    if let Some(pos) = &test.position {
        world.set_test_status(pos, TestStatus::Error(description));
        if let GameTestException::Position(error) = error {
            world.mark_test_error(pos, error.absolute_pos, error.assertion.message.clone());
        }
    }
    let optional = if test.is_required() {
        ""
    } else {
        "(optional) "
    };
    let color = if test.is_required() { "red" } else { "yellow" };
    say(
        world,
        color,
        format!("{optional}{} failed! {message}", test.id),
    );
    reporter.on_test_failed(test);
}
