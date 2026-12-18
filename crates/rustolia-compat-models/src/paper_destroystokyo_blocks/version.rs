//! PaperVersionFetcher and VersionHistoryManager.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io, path::Path, time::Duration};

pub const DOWNLOAD_PAGE: &str = "https://papermc.io/downloads/paper";
pub const VERSION_CACHE_TIME: Duration = Duration::from_millis(720_000);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const PROJECT: &str = "https://fill.papermc.io/v3/projects/paper";
const REPOSITORY: &str = "https://api.github.com/repos/PaperMC/Paper/compare";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionHistoryManager {
    pub data: VersionData,
}

impl VersionHistoryManager {
    pub fn remember(&mut self, current: &str) -> bool {
        if self.data.current_version.as_deref() == Some(current) {
            return false;
        }
        self.data.old_version = self.data.current_version.replace(current.to_owned());
        true
    }

    pub fn load_and_record(path: &Path, current: &str) -> io::Result<Self> {
        let mut manager = match fs::read_to_string(path) {
            Ok(json) if !json.trim().is_empty() => {
                let data = serde_json::from_str::<Option<VersionData>>(&json)
                    .map_err(io::Error::other)?
                    .unwrap_or_default();
                Self { data }
            }
            Ok(_) => Self::default(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error),
        };
        if manager.remember(current) {
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer(file.as_file_mut(), &manager.data).map_err(io::Error::other)?;
            file.persist(path).map_err(|error| error.error)?;
        }
        Ok(manager)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    pub brand: String,
    pub version_simple: String,
    pub minecraft_version: String,
    pub build: Option<u32>,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateDistance {
    Development,
    Error,
    Unknown,
    Latest,
    Behind(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseDistance {
    pub latest_version: String,
    pub distance: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    NotFound,
    Failed,
}

/// The host supplies the HTTPS transport and honors the specified timeout.
pub trait VersionTransport {
    fn get_json(
        &mut self,
        url: &str,
        user_agent: &str,
        timeout: Duration,
    ) -> Result<Value, FetchError>;
}

pub struct PaperVersionFetcher {
    pub build: BuildInfo,
}

impl PaperVersionFetcher {
    fn fetch(&self, transport: &mut impl VersionTransport, url: &str) -> Result<Value, FetchError> {
        let user_agent = format!(
            "{}/{} (https://papermc.io)",
            self.build.brand, self.build.version_simple
        );
        transport.get_json(url, &user_agent, REQUEST_TIMEOUT)
    }

    pub fn build_distance(&self, transport: &mut impl VersionTransport) -> UpdateDistance {
        if let Some(build) = self.build.build {
            let url = format!(
                "{PROJECT}/versions/{}/builds",
                uri_segment(&self.build.minecraft_version)
            );
            let distance = self.fetch(transport, &url).ok().and_then(|value| {
                value
                    .as_array()?
                    .iter()
                    .map(|build| build.get("id")?.as_u64())
                    .collect::<Option<Vec<_>>>()?
                    .into_iter()
                    .max()
            });
            return distance.map_or(UpdateDistance::Error, |latest| {
                from_distance(latest.saturating_sub(build.into()))
            });
        }
        let Some(commit) = &self.build.git_commit else {
            return UpdateDistance::Development;
        };
        let Some(branch) = &self.build.git_branch else {
            return UpdateDistance::Error;
        };
        let url = format!(
            "{REPOSITORY}/{}...{}",
            uri_segment(branch),
            uri_segment(commit)
        );
        match self.fetch(transport, &url) {
            Err(FetchError::NotFound) => UpdateDistance::Unknown,
            Err(_) => UpdateDistance::Error,
            Ok(value) => match value.get("status").and_then(Value::as_str) {
                Some("identical") => UpdateDistance::Latest,
                Some("behind") => value
                    .get("behind_by")
                    .and_then(Value::as_u64)
                    .map_or(UpdateDistance::Error, from_distance),
                _ => UpdateDistance::Error,
            },
        }
    }

    pub fn release_distance(
        &self,
        transport: &mut impl VersionTransport,
    ) -> Option<ReleaseDistance> {
        let versions = self.fetch(transport, PROJECT).ok()?;
        let versions: Vec<_> = versions
            .get("versions")?
            .as_object()?
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let current = versions
            .iter()
            .position(|&version| version == self.build.minecraft_version)?;
        versions[..current]
            .iter()
            .enumerate()
            .find_map(|(index, version)| {
                let url = format!("{PROJECT}/versions/{}/builds/latest", uri_segment(version));
                let build = self.fetch(transport, &url).ok()?;
                (build.get("channel")?.as_str()? == "STABLE").then(|| ReleaseDistance {
                    latest_version: (*version).to_owned(),
                    distance: current - index,
                })
            })
    }

    pub fn version_message(distance: UpdateDistance, history: Option<&VersionData>) -> String {
        let mut message = match distance {
            UpdateDistance::Development => {
                "You are running a development version without access to version information".into()
            }
            UpdateDistance::Error => "Error obtaining version information".into(),
            UpdateDistance::Unknown => "Unknown version".into(),
            UpdateDistance::Latest => "You are running the latest version".into(),
            UpdateDistance::Behind(count) => format!(
                "You are {count} version(s) behind\nDownload the new version at: {DOWNLOAD_PAGE}"
            ),
        };
        if let Some(previous) = history.and_then(|data| data.old_version.as_deref()) {
            message.push_str("\nPrevious version: ");
            message.push_str(previous);
        }
        message
    }

    pub fn startup_message(
        distance: UpdateDistance,
        release: Option<&ReleaseDistance>,
    ) -> Option<String> {
        let message = match (distance, release) {
            (UpdateDistance::Latest, None) => return None,
            (UpdateDistance::Latest, Some(release)) => format!(
                "You are running the latest build for your Minecraft version. You are {} release(s) behind the latest stable release ({}). Update at {DOWNLOAD_PAGE}",
                release.distance, release.latest_version
            ),
            (UpdateDistance::Behind(builds), Some(release)) => format!(
                "You are {} release(s) and {builds} build(s) behind. Update at {DOWNLOAD_PAGE}",
                release.distance
            ),
            (distance, _) => Self::version_message(distance, None),
        };
        Some(message)
    }
}

fn from_distance(distance: u64) -> UpdateDistance {
    if distance == 0 {
        UpdateDistance::Latest
    } else {
        UpdateDistance::Behind(distance)
    }
}

fn uri_segment(value: &str) -> String {
    let mut output = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            output.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(output, "%{byte:02X}");
        }
    }
    output
}
