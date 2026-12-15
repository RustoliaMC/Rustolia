//! Canvas build status and version command presentation.

use super::{Rgb, Util};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const RED: Rgb = [255, 83, 0];
const YELLOW: Rgb = [255, 205, 0];
const GREEN: Rgb = [77, 229, 77];
const HEADER: Rgb = [240, 106, 72];
const PRIMARY: Rgb = [200, 69, 32];
const SECONDARY: Rgb = [242, 144, 110];
const INFORMATION: Rgb = [252, 221, 213];
const LIST: Rgb = [122, 32, 10];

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

pub struct RuntimeInfo<'a> {
    pub runtime_name: &'a str,
    pub runtime_version: &'a str,
    pub vendor: &'a str,
    pub detail: &'a str,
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
}

impl VersionText {
    fn new(text: impl Into<String>, color: Rgb) -> Self {
        Self {
            text: text.into(),
            color,
            bold: false,
            hover: None,
            click: None,
        }
    }

    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

pub struct CanvasVersionFetcher;

impl CanvasVersionFetcher {
    pub fn cache_time_ms(&self) -> i64 {
        if USE_CACHE.load(Relaxed) {
            720_000
        } else {
            i64::MIN
        }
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
        let mut brand = VersionText::new(build.brand, HEADER).bold();
        let mut brand_hover = format!(
            "{} made by {}\nOther Contributors:\n",
            build.brand,
            build.vendor.unwrap_or("Unknown Vendor")
        );
        let contributors = build.contributors.replace(['[', ']'], "");
        for (index, contributor) in contributors.split(',').enumerate() {
            if index > 0 {
                brand_hover.push('\n');
            }
            write!(brand_hover, " - {}", contributor.trim()).expect("writing to String");
        }
        if let Some(website) = build.website {
            write!(brand_hover, "\n{website} - Click to open").expect("writing to String");
            brand.click = Some(ClickAction::OpenUrl(website.into()));
        }
        brand.hover = Some(brand_hover);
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
                Some(commit) => format!("https://github.com/CraftCanvasMC/Canvas/commit/{commit}"),
                None => "https://github.com/CraftCanvasMC/Canvas/".into(),
            };
            let mut commit =
                VersionText::new(build.commit.unwrap_or("Unknown Commit"), INFORMATION);
            commit.hover = Some("Click to view commit".into());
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
            USE_CACHE.store(false, Relaxed);
        }
        let mut hover = VersionText::new("hover", SECONDARY);
        hover.hover = Some(format!(
            "Running {} {} ({}; {}) on {} {} ({})\nFLAGS:[{}]\nClick to copy flags to clipboard",
            runtime.runtime_name,
            runtime.runtime_version,
            runtime.detail,
            runtime.vendor,
            runtime.os_name,
            runtime.os_version,
            runtime.os_arch,
            runtime.arguments.join(", ")
        ));
        hover.click = Some(ClickAction::CopyToClipboard(runtime.arguments.join(" ")));
        message.extend([
            VersionText::new(" | ", HEADER).bold(),
            status.text(),
            VersionText::new("\n>> ", LIST).bold(),
            VersionText::new(
                format!(
                    "{} {}, ({}) OS ",
                    runtime.runtime_name, runtime.runtime_version, runtime.vendor
                ),
                PRIMARY,
            ),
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
        if let Some(memory) = runtime.max_memory {
            message.extend([
                VersionText::new(
                    format!("{:.1}", memory as f64 / 1_073_741_824.0),
                    INFORMATION,
                ),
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
        segment.hover = distance.map(|distance| {
            if distance > 0 {
                format!("You are {distance} builds out of date, please update ASAP!")
            } else {
                "You are on the latest version! :)".into()
            }
        });
        segment
    }
}
