//! Canvas build status and version command presentation.

use super::{Rgb, Util};
use crate::chat::{ClickEvent, Component, HoverEvent, TextColor};
use serde_json::Value;
use std::num::ParseIntError;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const RED: Rgb = [255, 83, 0];
const YELLOW: Rgb = [255, 205, 0];
const GREEN: Rgb = [77, 229, 77];
const HEADER: Rgb = [240, 106, 72];
const PRIMARY: Rgb = [200, 69, 32];
const SECONDARY: Rgb = [242, 144, 110];
const INFORMATION: Rgb = [252, 221, 213];
const LIST: Rgb = [122, 32, 10];

const GITHUB: &str = "https://github.com/CraftCanvasMC/Canvas/";
const LATEST_BUILD: &str = "https://canvasmc.io/api/v2/builds/latest";

static USE_CACHE: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildChannel {
    Local,
    Stable,
    Experimental,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionStatus {
    Error,
    Local,
    Beta(i32),
    Stable(i32),
}

pub struct BuildInfo<'a> {
    pub brand: &'a str,
    pub vendor: Option<&'a str>,
    pub website: Option<&'a str>,
    pub contributors: &'a str,
    pub minecraft_name: &'a str,
    pub minecraft_id: &'a str,
    pub branch: Option<&'a str>,
    pub commit: Option<&'a str>,
    pub build_number: Option<i32>,
    pub channel: BuildChannel,
}

impl<'a> BuildInfo<'a> {
    /// Attributes supplied by the build manifest. Minecraft's display name and
    /// ID come from the running version, and the channel from startup lookup.
    pub fn from_manifest(
        minecraft_name: &'a str,
        minecraft_id: &'a str,
        channel: BuildChannel,
        attribute: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<Self, ParseIntError> {
        let get = |key| attribute(key).filter(|value| !value.is_empty());
        Ok(Self {
            brand: get("Brand-Name").unwrap_or("Canvas"),
            vendor: get("Brand-Vendor"),
            website: get("Brand-Website"),
            contributors: get("Contributors").unwrap_or("[]"),
            minecraft_name,
            minecraft_id,
            branch: get("Git-Branch"),
            commit: get("Git-Commit"),
            build_number: get("Build-Number").map(str::parse).transpose()?,
            channel,
        })
    }
}

pub struct RuntimeInfo<'a> {
    /// JVM implementation name (java.vm.name).
    pub runtime_name: &'a str,
    /// Java specification version.
    pub runtime_version: &'a str,
    pub vendor: &'a str,
    /// JVM implementation version (java.vm.version).
    pub detail: &'a str,
    pub vendor_version: Option<&'a str>,
    pub os_name: &'a str,
    pub os_version: &'a str,
    pub os_arch: &'a str,
    pub arguments: &'a [String],
    pub max_memory: Option<u64>,
    pub cpu_name: &'a str,
    pub processors: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClickAction {
    OpenUrl(String),
    CopyToClipboard(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionText {
    pub text: String,
    pub color: Rgb,
    pub bold: bool,
    pub hover: Option<String>,
    pub click: Option<ClickAction>,
    hover_component: Option<Component>,
}

impl VersionText {
    fn new(text: impl Into<String>, color: Rgb) -> Self {
        Self {
            text: text.into(),
            color,
            bold: false,
            hover: None,
            click: None,
            hover_component: None,
        }
    }

    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn set_hover(&mut self, hover: Component) {
        self.hover = Some(hover.get_string());
        self.hover_component = Some(hover);
    }

    pub fn component(&self) -> Component {
        let mut component = colored(&self.text, self.color);
        component.style.bold = self.bold.then_some(true);
        component.style.hover_event = self
            .hover_component
            .clone()
            .or_else(|| self.hover.as_ref().map(Component::literal))
            .map(|hover| Box::new(HoverEvent::ShowText(hover)));
        component.style.click_event = self.click.as_ref().map(|action| match action {
            ClickAction::OpenUrl(url) => ClickEvent::OpenUrl(url.clone()),
            ClickAction::CopyToClipboard(text) => ClickEvent::CopyToClipboard(text.clone()),
        });
        component
    }
}

fn colored(text: impl Into<String>, color: Rgb) -> Component {
    Component::literal(text).with_color(TextColor::from_rgb(u32::from_be_bytes([
        0, color[0], color[1], color[2],
    ])))
}

fn heading(text: &str) -> Component {
    let mut component = colored(text, HEADER);
    component.style.bold = Some(true);
    component
}

fn append_colored<const N: usize>(root: &mut Component, children: [(&str, Rgb); N]) {
    root.siblings
        .extend(children.map(|(text, color)| colored(text, color)));
}

fn java_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}')
}

fn contributors(value: &str) -> Vec<&str> {
    let mut pieces: Vec<_> = value.split(',').collect();
    if pieces.len() > 1 {
        let last = pieces.len() - 1;
        for (index, piece) in pieces.iter_mut().enumerate() {
            if index != 0 {
                *piece = piece.trim_start_matches(java_whitespace);
            }
            if index != last {
                *piece = piece.trim_end_matches(java_whitespace);
            }
        }
        while pieces.last() == Some(&"") {
            pieces.pop();
        }
    }
    pieces
}

fn brand_tooltip(build: &BuildInfo<'_>) -> Component {
    let mut hover = Component::empty();
    hover
        .append(heading(build.brand))
        .append(colored(" made by ", PRIMARY))
        .append(heading(build.vendor.unwrap_or("Unknown Vendor")))
        .append(colored("\nOther Contributors:\n", PRIMARY));
    let names = build.contributors.replace(['[', ']'], "");
    for (index, name) in contributors(&names).into_iter().enumerate() {
        if index > 0 {
            hover.append(Component::literal("\n"));
        }
        append_colored(&mut hover, [(" - ", LIST), (name, INFORMATION)]);
    }
    if let Some(website) = build.website {
        let mut link = colored(website, INFORMATION);
        link.style.underlined = Some(true);
        hover
            .append(Component::literal("\n"))
            .append(link)
            .append(colored(" - Click to open", PRIMARY));
    }
    hover
}

fn runtime_tooltip(runtime: &RuntimeInfo<'_>) -> Component {
    let mut hover = Component::empty();
    append_colored(
        &mut hover,
        [
            ("Running Java ", PRIMARY),
            (runtime.runtime_version, SECONDARY),
            (" (", PRIMARY),
            (
                &format!("{} {}", runtime.runtime_name, runtime.detail),
                INFORMATION,
            ),
            ("; ", PRIMARY),
            (
                &format!(
                    "{} {}",
                    runtime.vendor,
                    runtime.vendor_version.unwrap_or("null")
                ),
                INFORMATION,
            ),
            (") on ", PRIMARY),
            (
                &format!("{} {}", runtime.os_name, runtime.os_version),
                INFORMATION,
            ),
            (" (", PRIMARY),
            (runtime.os_arch, INFORMATION),
            (")\nFLAGS:", PRIMARY),
            ("[", LIST),
        ],
    );
    for (index, argument) in runtime.arguments.iter().enumerate() {
        if index != 0 {
            hover.append(colored(", ", SECONDARY));
        }
        hover.append(colored(argument, INFORMATION));
    }
    append_colored(
        &mut hover,
        [("]", LIST), ("\nClick to copy flags to clipboard", PRIMARY)],
    );
    hover
}

fn latest_build_url(project: &str, channel: &str, experimental: bool) -> String {
    let mut url = format!("{LATEST_BUILD}?project={project}");
    if !channel.is_empty() {
        url.push_str("&channel=");
        url.push_str(channel);
    }
    url.push_str(if experimental {
        "&experimental=true"
    } else {
        "&experimental=false"
    });
    url
}

fn scalar(value: &Value) -> Option<&Value> {
    match value {
        Value::Array(items) if items.len() == 1 => scalar(&items[0]),
        Value::String(_) | Value::Number(_) | Value::Bool(_) => Some(value),
        _ => None,
    }
}

fn json_integer(value: &Value) -> Option<i64> {
    match scalar(value)? {
        Value::String(text) => text.parse().ok(),
        Value::Number(number) => {
            let text = number.to_string();
            // Java Number.longValue discards the fractional part and wraps
            // integral values outside the signed long range.
            let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
            let exponent: i32 = exponent.parse().ok()?;
            let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
            let digits = integer.trim_start_matches('-');
            let places = (digits.len() as i32).saturating_add(exponent).max(0) as usize;
            let value = digits
                .bytes()
                .chain(fraction.bytes())
                .take(places)
                .fold(0i64, |value, digit| {
                    value.wrapping_mul(10).wrapping_add(i64::from(digit - b'0'))
                });
            let zeros = places.saturating_sub(digits.len() + fraction.len());
            let value = value.wrapping_mul(10i64.wrapping_pow(zeros as u32));
            Some(if mantissa.starts_with('-') {
                value.wrapping_neg()
            } else {
                value
            })
        }
        _ => None,
    }
}

fn build_number(response: (u16, String)) -> Option<i32> {
    if response.0 != 200 {
        return None;
    }
    let build: Value = serde_json::from_str(&response.1).ok()?;
    if !scalar(&build["result"])?
        .as_str()?
        .eq_ignore_ascii_case("SUCCESS")
    {
        return None;
    }
    let number = match scalar(&build["buildNumber"])? {
        Value::String(text) => text.parse().ok()?,
        value => json_integer(value)? as i32,
    };
    for field in ["url", "downloadUrl", "channelVersion", "isExperimental"] {
        scalar(&build[field])?;
    }
    json_integer(&build["timestamp"])?;
    for change in build["commits"].as_array()? {
        for field in ["message", "hash", "author"] {
            scalar(&change[field])?;
        }
    }
    Some(number)
}

/// Live Rustolia server identity. Canvas build metadata describes the upstream.
pub(crate) fn rustolia_version_line() -> String {
    format!(
        "Rustolia (Canvas 26.3 implementation, Minecraft 26.3, Protocol {})",
        crate::protocol::VERSION
    )
}

pub struct CanvasVersionFetcher;

impl CanvasVersionFetcher {
    pub fn cache_time_ms(&self) -> i64 {
        cache_time(&USE_CACHE)
    }

    pub fn version_message(&self) -> Vec<VersionText> {
        Vec::new()
    }

    pub fn compute_status<E>(
        &self,
        build: &BuildInfo<'_>,
        lookup: impl FnOnce(&str, &str, bool) -> Result<i32, E>,
    ) -> VersionStatus {
        let Some(local) = build.build_number else {
            return VersionStatus::Local;
        };
        let Ok(latest) = lookup(Util::BUILD_PROJECT, build.minecraft_id, true) else {
            return VersionStatus::Error;
        };
        let distance = latest.wrapping_sub(local);
        match build.channel {
            BuildChannel::Local => VersionStatus::Local,
            BuildChannel::Stable => VersionStatus::Stable(distance),
            BuildChannel::Experimental => VersionStatus::Beta(distance),
            BuildChannel::Unknown => VersionStatus::Error,
        }
    }

    pub fn full_out_message<E>(
        &self,
        build: &BuildInfo<'_>,
        runtime: &RuntimeInfo<'_>,
        lookup: impl FnOnce(&str, &str, bool) -> Result<i32, E>,
    ) -> Vec<VersionText> {
        self.message(build, runtime, lookup, &USE_CACHE)
    }

    /// Request the same endpoint and media type as Canvas's ClientV2.
    /// The transport supplies the status code and body for the GET.
    pub fn full_out_message_from_http<E>(
        &self,
        build: &BuildInfo<'_>,
        runtime: &RuntimeInfo<'_>,
        get: impl FnOnce(&str, &str) -> Result<(u16, String), E>,
    ) -> Vec<VersionText> {
        self.full_out_message(build, runtime, |project, channel, experimental| {
            let url = latest_build_url(project, channel, experimental);
            get(&url, "application/json")
                .ok()
                .and_then(build_number)
                .ok_or(())
        })
    }

    fn message<E>(
        &self,
        build: &BuildInfo<'_>,
        runtime: &RuntimeInfo<'_>,
        lookup: impl FnOnce(&str, &str, bool) -> Result<i32, E>,
        cache: &AtomicBool,
    ) -> Vec<VersionText> {
        let mut brand = VersionText::new(build.brand, HEADER).bold();
        brand.set_hover(brand_tooltip(build));
        if let Some(website) = build.website {
            brand.click = Some(ClickAction::OpenUrl(website.into()));
        }
        let mut message = vec![
            VersionText::new("[", LIST).bold(),
            brand,
            VersionText::new("] ", LIST).bold(),
            VersionText::new(build.minecraft_name, HEADER),
            VersionText::new(" | ", HEADER).bold(),
            VersionText::new(build.branch.unwrap_or("(Unknown Git Branch)"), SECONDARY),
        ];
        if let Some(number) = build.build_number {
            let url = match build.commit {
                Some(commit) => format!("{GITHUB}commit/{commit}"),
                None => GITHUB.into(),
            };
            let mut commit =
                VersionText::new(build.commit.unwrap_or("Unknown Commit"), INFORMATION);
            commit.set_hover(colored("Click to view commit", SECONDARY));
            commit.click = Some(ClickAction::OpenUrl(url));
            message.extend([
                VersionText::new("#", HEADER),
                VersionText::new(number.to_string(), SECONDARY),
                VersionText::new(" [", HEADER),
                commit,
                VersionText::new("]", HEADER),
            ]);
        } else {
            message.extend([
                VersionText::new("-", HEADER),
                VersionText::new("(DEV)", SECONDARY),
            ]);
        }
        let status = self.compute_status(build, lookup);
        if status != VersionStatus::Error {
            cache.store(false, Relaxed);
        }
        let mut hover = VersionText::new("hover", SECONDARY);
        hover.set_hover(runtime_tooltip(runtime));
        hover.click = Some(ClickAction::CopyToClipboard(runtime.arguments.join(" ")));
        message.extend([
            VersionText::new(" | ", HEADER).bold(),
            status.text(),
            VersionText::new("\n", PRIMARY),
            VersionText::new(">> ", LIST).bold(),
            VersionText::new("Java ", PRIMARY),
            VersionText::new(runtime.runtime_version, INFORMATION),
            VersionText::new(", (", PRIMARY),
            VersionText::new(runtime.vendor, INFORMATION),
            VersionText::new(") ", PRIMARY),
            VersionText::new("OS ", PRIMARY),
            VersionText::new(
                format!("{} {}", runtime.os_name, runtime.os_arch),
                SECONDARY,
            ),
            VersionText::new(" [", PRIMARY),
            hover,
            VersionText::new("]\n", PRIMARY),
            VersionText::new(">> ", LIST).bold(),
            VersionText::new("Mem ", PRIMARY),
        ]);
        if let Some(memory) = runtime.max_memory.filter(|&value| value != i64::MAX as u64) {
            let tenths = (u128::from(memory) * 10 + (1 << 29)) >> 30;
            message.extend([
                VersionText::new(format!("{}.{}", tenths / 10, tenths % 10), INFORMATION),
                VersionText::new("GB ", PRIMARY),
            ]);
        } else {
            message.push(VersionText::new("MAX-UNDEFINED", INFORMATION));
        }
        message.extend([
            VersionText::new("CPU ", PRIMARY),
            VersionText::new(runtime.cpu_name, SECONDARY),
            VersionText::new(" (", PRIMARY),
            VersionText::new(runtime.processors.to_string(), INFORMATION),
            VersionText::new(")", PRIMARY),
        ]);
        message
    }
}

impl VersionStatus {
    pub fn text(self) -> VersionText {
        let (label, color, distance) = match self {
            Self::Error => ("ERROR", RED, None),
            Self::Local => ("DEV", RED, None),
            Self::Beta(distance) => ("BETA", YELLOW, Some(distance)),
            Self::Stable(distance) => ("STABLE", GREEN, Some(distance)),
        };
        let mut segment = VersionText::new(label, color).bold();
        if let Some(distance) = distance {
            let hover = if distance > 0 {
                colored(
                    format!("You are {distance} builds out of date, please update ASAP!"),
                    YELLOW,
                )
            } else {
                colored("You are on the latest version! :)", GREEN)
            };
            segment.set_hover(hover);
        }
        segment
    }
}

fn cache_time(cache: &AtomicBool) -> i64 {
    if cache.load(Relaxed) {
        720_000
    } else {
        i64::MIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE: &str = r#"{"result":"SUCCESS","buildNumber":108,"url":"jenkins",
        "downloadUrl":"artifact","channelVersion":"26.3","timestamp":1800000000000,
        "isExperimental":true,"commits":[{"message":"change","hash":"abc","author":"Canvas"}]}"#;

    fn build(channel: BuildChannel, number: Option<i32>) -> BuildInfo<'static> {
        BuildInfo {
            brand: "Canvas",
            vendor: Some("CanvasMC"),
            website: Some("https://canvasmc.io"),
            contributors: "[ A , B, ]",
            minecraft_name: "26.3",
            minecraft_id: "26.3-pre-1",
            branch: Some("main"),
            commit: Some("abc"),
            build_number: number,
            channel,
        }
    }

    fn runtime(arguments: &[String]) -> RuntimeInfo<'_> {
        RuntimeInfo {
            runtime_name: "Example VM",
            runtime_version: "25",
            vendor: "Example",
            detail: "25+1",
            vendor_version: None,
            os_name: "Linux",
            os_version: "6.14",
            os_arch: "amd64",
            arguments,
            max_memory: Some(2_000_000_000),
            cpu_name: "Test CPU",
            processors: 8,
        }
    }

    fn hover(text: &VersionText) -> Component {
        let Some(event) = text.component().style.hover_event else {
            panic!("missing tooltip");
        };
        let HoverEvent::ShowText(component) = *event else {
            panic!("expected a text tooltip");
        };
        component
    }

    #[test]
    fn manifest_metadata_uses_canvas_defaults_and_java_build_numbers() {
        let defaults =
            BuildInfo::from_manifest("26.3", "26.3-pre-1", BuildChannel::Local, |_| Some(""))
                .unwrap();
        assert_eq!(defaults.brand, "Canvas");
        assert_eq!(defaults.contributors, "[]");
        assert_eq!(defaults.minecraft_id, "26.3-pre-1");
        assert_eq!(defaults.minecraft_name, "26.3");
        assert_eq!(defaults.channel, BuildChannel::Local);
        assert_eq!(
            [
                defaults.vendor,
                defaults.website,
                defaults.branch,
                defaults.commit
            ],
            [None; 4]
        );
        assert_eq!(defaults.build_number, None);

        let read = |number| {
            BuildInfo::from_manifest("26.3", "26.3", BuildChannel::Stable, |key| match key {
                "Build-Number" => Some(number),
                "Brand-Name" => Some("Custom"),
                "Brand-Vendor" => Some("Vendor"),
                "Brand-Website" => Some("https://example.org"),
                "Contributors" => Some("[A, B]"),
                "Git-Branch" => Some("branch"),
                "Git-Commit" => Some("commit"),
                _ => None,
            })
        };
        let info = read("+000108").unwrap();
        assert_eq!(info.build_number, Some(108));
        assert_eq!(info.brand, "Custom");
        assert_eq!(info.vendor, Some("Vendor"));
        assert_eq!(info.website, Some("https://example.org"));
        assert_eq!(info.contributors, "[A, B]");
        assert_eq!(info.branch, Some("branch"));
        assert_eq!(info.commit, Some("commit"));
        assert_eq!(read("-2147483648").unwrap().build_number, Some(i32::MIN));
        for invalid in [" 1", "1 ", "2147483648", "DEV"] {
            assert!(read(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn status_checks_use_the_startup_channel_and_java_subtraction() {
        let fetcher = CanvasVersionFetcher;
        assert!(fetcher.version_message().is_empty());
        assert_eq!(
            fetcher.compute_status::<()>(&build(BuildChannel::Unknown, None), |_, _, _| {
                panic!("development build must not make a request")
            }),
            VersionStatus::Local
        );
        for (channel, expected) in [
            (BuildChannel::Stable, VersionStatus::Stable(8)),
            (BuildChannel::Experimental, VersionStatus::Beta(8)),
            (BuildChannel::Local, VersionStatus::Local),
            (BuildChannel::Unknown, VersionStatus::Error),
        ] {
            let info = build(channel, Some(100));
            assert_eq!(
                fetcher.compute_status(&info, |project, id, experimental| {
                    assert_eq!((project, id, experimental), ("canvas", "26.3-pre-1", true));
                    Ok::<_, ()>(108)
                }),
                expected
            );
            assert_eq!(
                fetcher.compute_status(&info, |_, _, _| Err::<i32, _>("offline")),
                VersionStatus::Error
            );
        }
        let overflow = build(BuildChannel::Stable, Some(i32::MAX));
        assert_eq!(
            fetcher.compute_status(&overflow, |_, _, _| Ok::<_, ()>(i32::MIN)),
            VersionStatus::Stable(1)
        );
    }

    #[test]
    fn canvas_latest_endpoint_parses_success_and_rejects_transport_and_body_errors() {
        assert_eq!(
            latest_build_url("canvas", "", false),
            "https://canvasmc.io/api/v2/builds/latest?project=canvas&experimental=false"
        );
        let info = build(BuildChannel::Experimental, Some(100));
        let output = CanvasVersionFetcher.full_out_message_from_http(&info, &runtime(&[]), |url, accept| {
            assert_eq!(url, "https://canvasmc.io/api/v2/builds/latest?project=canvas&channel=26.3-pre-1&experimental=true");
            assert_eq!(accept, "application/json");
            Ok::<_, ()>((200, RESPONSE.into()))
        });
        assert_eq!(output[12].text, "BETA");
        assert_eq!(
            output[12].hover.as_deref(),
            Some("You are 8 builds out of date, please update ASAP!")
        );

        for (code, body) in [
            (204, RESPONSE),
            (503, RESPONSE),
            (200, ""),
            (200, "{"),
            (200, "[]"),
            (200, r#"{"result":"FAILURE"}"#),
            (200, r#"{"result":"SUCCESS","buildNumber":108}"#),
        ] {
            let output =
                CanvasVersionFetcher.full_out_message_from_http(&info, &runtime(&[]), |_, _| {
                    Ok::<_, ()>((code, body.into()))
                });
            assert_eq!(output[12].text, "ERROR", "{code} {body}");
        }
        let disconnected =
            CanvasVersionFetcher
                .full_out_message_from_http(&info, &runtime(&[]), |_, _| Err("offline"));
        assert_eq!(disconnected[12].text, "ERROR");
        let coerced = RESPONSE
            .replace("SUCCESS", "success")
            .replace("108", "4294967404.9");
        assert_eq!(build_number((200, coerced)), Some(108));
        let invalid_commit = RESPONSE.replace(r#""author":"Canvas""#, r#""author":null"#);
        assert_eq!(build_number((200, invalid_commit)), None);
    }

    #[test]
    fn status_hover_uses_the_pinned_copy_color_and_decoration() {
        for (status, label, color) in [
            (VersionStatus::Stable(0), "STABLE", GREEN),
            (VersionStatus::Stable(-1), "STABLE", GREEN),
            (VersionStatus::Beta(1), "BETA", YELLOW),
            (VersionStatus::Error, "ERROR", RED),
            (VersionStatus::Local, "DEV", RED),
        ] {
            let text = status.text();
            assert_eq!(
                (text.text.as_str(), text.color, text.bold),
                (label, color, true)
            );
            match status {
                VersionStatus::Stable(_) => assert_eq!(
                    hover(&text),
                    colored("You are on the latest version! :)", GREEN)
                ),
                VersionStatus::Beta(_) => assert_eq!(
                    hover(&text),
                    colored("You are 1 builds out of date, please update ASAP!", YELLOW)
                ),
                _ => assert!(text.hover.is_none()),
            }
        }
    }

    #[test]
    fn full_message_styles_runtime_metadata_links_and_cache_transitions() {
        let cache = AtomicBool::new(true);
        let args = ["-Xmx2G".into(), "-Dtest=a b".into()];
        let runtime = runtime(&args);
        let mut build = build(BuildChannel::Stable, Some(108));
        let fetcher = CanvasVersionFetcher;
        assert!([720_000, i64::MIN].contains(&fetcher.cache_time_ms()));
        assert_eq!(cache_time(&cache), 720_000);
        fetcher.message(&build, &runtime, |_, _, _| Err::<i32, ()>(()), &cache);
        assert_eq!(cache_time(&cache), 720_000);

        let output = fetcher.message(&build, &runtime, |_, _, _| Ok::<_, ()>(108), &cache);
        let plain: String = output.iter().map(|text| text.text.as_str()).collect();
        assert_eq!(
            plain,
            "[Canvas] 26.3 | main#108 [abc] | STABLE\n>> Java 25, (Example) OS Linux amd64 [hover]\n>> Mem 1.9GB CPU Test CPU (8)"
        );
        assert_eq!(cache_time(&cache), i64::MIN);
        let brand = &output[1];
        assert_eq!(
            brand.click,
            Some(ClickAction::OpenUrl("https://canvasmc.io".into()))
        );
        let tooltip = hover(brand);
        assert_eq!(
            tooltip.get_string(),
            "Canvas made by CanvasMC\nOther Contributors:\n -  A\n - B\nhttps://canvasmc.io - Click to open"
        );
        assert_eq!(
            tooltip
                .siblings
                .iter()
                .find(|child| child.get_string() == "https://canvasmc.io")
                .unwrap()
                .style
                .underlined,
            Some(true)
        );
        assert_eq!(
            output[9].click,
            Some(ClickAction::OpenUrl(format!("{GITHUB}commit/abc")))
        );
        assert_eq!(
            hover(&output[9]),
            colored("Click to view commit", SECONDARY)
        );
        let runtime_hover = output.iter().find(|text| text.text == "hover").unwrap();
        assert_eq!(
            runtime_hover.click,
            Some(ClickAction::CopyToClipboard("-Xmx2G -Dtest=a b".into()))
        );
        assert_eq!(
            hover(runtime_hover).get_string(),
            "Running Java 25 (Example VM 25+1; Example null) on Linux 6.14 (amd64)\nFLAGS:[-Xmx2G, -Dtest=a b]\nClick to copy flags to clipboard"
        );

        build.commit = None;
        build.website = None;
        build.branch = None;
        build.vendor = None;
        build.contributors = "[]";
        let output = fetcher.message(&build, &runtime, |_, _, _| Ok::<_, ()>(108), &cache);
        assert_eq!(output[5].text, "(Unknown Git Branch)");
        assert_eq!(output[9].text, "Unknown Commit");
        assert_eq!(output[9].click, Some(ClickAction::OpenUrl(GITHUB.into())));
        assert_eq!(output[1].click, None);
        assert_eq!(
            hover(&output[1]).get_string(),
            "Canvas made by Unknown Vendor\nOther Contributors:\n - "
        );
    }

    #[test]
    fn developer_message_skips_transport_and_supports_undefined_memory() {
        let cache = AtomicBool::new(true);
        let build = build(BuildChannel::Unknown, None);
        let mut runtime = runtime(&[]);
        for memory in [None, Some(i64::MAX as u64)] {
            runtime.max_memory = memory;
            let message = CanvasVersionFetcher.message::<()>(
                &build,
                &runtime,
                |_, _, _| panic!("local"),
                &cache,
            );
            let plain: String = message.iter().map(|text| text.text.as_str()).collect();
            assert!(plain.contains("main-(DEV) | DEV\n"));
            assert!(plain.contains("Mem MAX-UNDEFINEDCPU"));
            let tooltip = message.iter().find(|text| text.text == "hover").unwrap();
            assert_eq!(
                tooltip.click,
                Some(ClickAction::CopyToClipboard(String::new()))
            );
            assert!(hover(tooltip).get_string().contains("FLAGS:[]\n"));
        }
        assert_eq!(cache_time(&cache), i64::MIN);
    }
}
