//! bStats v2 telemetry for the dedicated server.

use crate::scheduler::SchedulerPolicy;
use crate::server_services::players::format_uuid;
use flate2::{Compression, write::GzEncoder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, Scope, ScopedJoinHandle};
use std::time::{Duration, Instant};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const SERVICE_ID: u32 = 36076;
pub const REPORT_URL: &str = "https://bstats.org/api/v2/data/server-implementation";
pub const METRICS_VERSION: &str = "3.0.2";
pub const USER_AGENT: &str = "Metrics-Service/1";

const CONFIG_PATH: &str = "plugins/bStats/config.yml";
const CONFIG_HEADER: &str = "\
# bStats collects anonymous server statistics for project maintainers.
# You can view the statistics at https://bstats.org/.
# Set enabled to false to disable reporting.
# The server UUID distinguishes this server from other installations.
# The log options enable diagnostics for bStats requests.
";
const PERIOD_MILLIS: u64 = 1_800_000;
const PERIOD: Duration = Duration::from_millis(PERIOD_MILLIS);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    enabled: bool,
    server_uuid: Option<String>,
    log_failed_requests: bool,
    log_sent_data: bool,
    log_response_status_text: bool,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            server_uuid: None,
            log_failed_requests: false,
            log_sent_data: false,
            log_response_status_text: false,
            extra: BTreeMap::new(),
        }
    }
}

impl Config {
    fn load(root: &Path) -> io::Result<Self> {
        let directory = root.join("plugins/bStats");
        let path = root.join(CONFIG_PATH);
        loop {
            let (mut config, exists) = match fs::read_to_string(&path) {
                Ok(yaml) => {
                    let config: Option<Self> =
                        serde_saphyr::from_str(yaml.trim_start_matches('\u{feff}'))
                            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                    (config.unwrap_or_default(), true)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => (Self::default(), false),
                Err(error) => return Err(error),
            };
            if config
                .server_uuid
                .as_ref()
                .is_some_and(|id| !id.trim().is_empty())
            {
                return Ok(config);
            }

            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(io::Error::other)?;
            bytes[6] = (bytes[6] & 0x0f) | 0x40;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            config.server_uuid = Some(format_uuid(bytes));

            fs::create_dir_all(&directory)?;
            let mut file = tempfile::NamedTempFile::new_in(&directory)?;
            let yaml = serde_saphyr::to_string(&config).map_err(io::Error::other)?;
            file.write_all(CONFIG_HEADER.as_bytes())?;
            file.write_all(yaml.as_bytes())?;
            file.as_file().sync_all()?;
            if exists {
                file.persist(&path).map_err(|error| error.error)?;
            } else if let Err(error) = file.persist_noclobber(&path) {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(error.error);
            }
            return Ok(config);
        }
    }
}

/// Live data captured at submission time.
pub struct Snapshot {
    pub players: usize,
    pub online_mode: bool,
    pub scheduler_policy: SchedulerPolicy,
}

fn payload(server_uuid: &str, snapshot: Snapshot) -> Value {
    fn chart(id: &str, value: impl Serialize) -> Value {
        json!({"chartId": id, "data": {"value": value}})
    }

    let os_name = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "Mac OS X",
        "windows" => "Windows",
        os => os,
    };
    let os_arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        arch => arch,
    };
    let os_release = if cfg!(target_os = "linux") {
        fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default()
    } else {
        String::new()
    };
    let os_version = match os_release.trim() {
        "" => "unknown",
        release => release,
    };

    let mut charts = vec![chart("minecraft_version", "26.3")];
    if snapshot.players != 0 {
        charts.push(chart("players", snapshot.players));
    }
    let mode = if snapshot.online_mode {
        "online"
    } else {
        "offline"
    };
    let policy = match snapshot.scheduler_policy {
        SchedulerPolicy::Edf => "EDF",
        SchedulerPolicy::Affinity => "AFFINITY",
        SchedulerPolicy::WorkStealing => "WORK_STEALING",
    };
    charts.extend([
        chart("online_mode", mode),
        chart("rustolia_version", "Rustolia-26.3"),
        chart("scheduler_type", policy),
    ]);

    json!({
        "serverUUID": server_uuid,
        "metricsVersion": METRICS_VERSION,
        "osName": os_name,
        "osArch": os_arch,
        "osVersion": os_version,
        "coreCount": thread::available_parallelism().map_or(1, usize::from),
        "service": {"id": SERVICE_ID, "customCharts": charts}
    })
}

fn agent() -> Agent {
    Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(HTTP_TIMEOUT))
        .build()
        .new_agent()
}

fn submit(client: &Agent, url: &str, config: &Config, json: &str) -> io::Result<()> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(json.as_bytes())?;
    let body = encoder.finish()?;
    if config.log_sent_data {
        eprintln!("Sent bStats metrics data: {json}");
    }
    let mut response = client
        .post(url)
        .header("Accept", "application/json")
        .header("Connection", "close")
        .header("Content-Encoding", "gzip")
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT)
        .send(body)
        .map_err(io::Error::other)?;
    let status = response.status();
    if config.log_response_status_text {
        let text = response
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()
            .map_err(io::Error::other)?;
        eprintln!("bStats response {status}: {text}");
    }
    if !status.is_success() {
        return Err(io::Error::other(format!("HTTP {status}")));
    }
    Ok(())
}

type StopSignal = (Mutex<bool>, Condvar);

/// Owns the dedicated server's telemetry thread.
#[must_use]
pub struct BStatsHandle<'scope> {
    stop: Arc<StopSignal>,
    worker: Option<ScopedJoinHandle<'scope, ()>>,
}

impl<'scope> BStatsHandle<'scope> {
    /// Start collecting metrics unless disabled by the environment or config file.
    pub fn start(
        scope: &'scope Scope<'scope, '_>,
        root: &Path,
        snapshot: impl Fn() -> Snapshot + Send + 'scope,
    ) -> io::Result<Option<Self>> {
        let setting = std::env::var_os("RUSTOLIA_DISABLE_BSTATS");
        Self::start_with_setting(scope, root, setting.as_deref(), snapshot)
    }

    fn start_with_setting(
        scope: &'scope Scope<'scope, '_>,
        root: &Path,
        setting: Option<&OsStr>,
        snapshot: impl Fn() -> Snapshot + Send + 'scope,
    ) -> io::Result<Option<Self>> {
        if setting.is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true")) {
            return Ok(None);
        }
        let config = Config::load(root)?;
        if !config.enabled {
            return Ok(None);
        }

        // The first two submissions are independently staggered. All later
        // submissions follow the second deadline at a fixed rate.
        let initial = 180_000 + getrandom::u64().map_err(io::Error::other)? % 180_000;
        let second = getrandom::u64().map_err(io::Error::other)? % PERIOD_MILLIS;
        let start = Instant::now();
        let first = start + Duration::from_millis(initial);
        let mut next = first + Duration::from_millis(second);
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("bstats-metrics".into())
            .spawn_scoped(scope, move || {
                let Some(uuid) = config.server_uuid.as_deref() else {
                    return;
                };
                let client = agent();
                let report = || {
                    let json = payload(uuid, snapshot()).to_string();
                    if let Err(error) = submit(&client, REPORT_URL, &config, &json)
                        && config.log_failed_requests
                    {
                        eprintln!("Could not submit bStats metrics data: {error}");
                    }
                };
                if wait_for_stop(&worker_stop, first) {
                    return;
                }
                report();
                while !wait_for_stop(&worker_stop, next) {
                    report();
                    let now = Instant::now();
                    while next <= now {
                        next += PERIOD;
                    }
                }
            })?;
        Ok(Some(Self {
            stop,
            worker: Some(worker),
        }))
    }

    /// Wake the cadence wait and join the metrics thread.
    pub fn shutdown(self) {}
}

impl Drop for BStatsHandle<'_> {
    fn drop(&mut self) {
        let (stopped, wake) = &*self.stop;
        *stopped.lock().unwrap() = true;
        wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn wait_for_stop((stopped, wake): &StopSignal, deadline: Instant) -> bool {
    let (stopped, _) = wake
        .wait_timeout_while(
            stopped.lock().unwrap(),
            deadline.saturating_duration_since(Instant::now()),
            |stopped| !*stopped,
        )
        .unwrap();
    *stopped
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    const UUID: &str = "8ba56f10-bea8-4b6b-a92b-3efea085a693";

    fn sample() -> Snapshot {
        Snapshot {
            players: 7,
            online_mode: true,
            scheduler_policy: SchedulerPolicy::WorkStealing,
        }
    }

    #[test]
    fn creates_config_and_reuses_uuid() {
        let root = tempfile::tempdir().unwrap();
        let config = Config::load(root.path()).unwrap();
        assert!(config.enabled);
        assert!(!config.log_failed_requests);
        assert!(!config.log_sent_data);
        assert!(!config.log_response_status_text);
        let uuid = config.server_uuid.as_deref().unwrap();
        let bytes = crate::server_services::players::parse_uuid(uuid).unwrap();
        assert_eq!(format_uuid(bytes), uuid);
        assert_eq!(bytes[6] >> 4, 4);
        assert_eq!(bytes[8] >> 6, 2);
        let path = root.path().join(CONFIG_PATH);
        let yaml = fs::read_to_string(&path).unwrap();
        assert!(yaml.starts_with("# bStats"));
        assert_eq!(
            Config::load(root.path()).unwrap().server_uuid,
            config.server_uuid
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), yaml);
    }

    #[test]
    fn fills_missing_uuid_while_preserving_settings() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(CONFIG_PATH);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "enabled: false\nlogFailedRequests: true\nlogSentData: true\n\
             logResponseStatusText: true\ncustom: retained\n",
        )
        .unwrap();
        let generated = Config::load(root.path()).unwrap().server_uuid.unwrap();
        let config = Config::load(root.path()).unwrap();
        assert_eq!(config.server_uuid.as_deref(), Some(generated.as_str()));
        assert!(!config.enabled);
        assert!(config.log_failed_requests);
        assert!(config.log_sent_data);
        assert!(config.log_response_status_text);
        assert_eq!(config.extra["custom"], "retained");
        thread::scope(|scope| {
            assert!(
                BStatsHandle::start_with_setting(scope, root.path(), None, || unreachable!())
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn environment_opt_out_skips_config_and_thread() {
        let root = tempfile::tempdir().unwrap();
        thread::scope(|scope| {
            for value in ["1", "true", "TRUE"] {
                assert!(
                    BStatsHandle::start_with_setting(
                        scope,
                        root.path(),
                        Some(OsStr::new(value)),
                        || unreachable!()
                    )
                    .unwrap()
                    .is_none()
                );
            }
        });
        assert!(!root.path().join("plugins").exists());
    }

    #[test]
    fn serializes_v2_payload() {
        let report: Value = serde_json::from_str(&payload(UUID, sample()).to_string()).unwrap();
        let os_name = match std::env::consts::OS {
            "linux" => "Linux",
            "windows" => "Windows",
            "macos" => "Mac OS X",
            other => other,
        };
        let os_arch = if cfg!(target_arch = "x86_64") {
            "amd64"
        } else {
            std::env::consts::ARCH
        };
        let os_release = if cfg!(target_os = "linux") {
            fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default()
        } else {
            String::new()
        };
        let os_version = if os_release.trim().is_empty() {
            "unknown"
        } else {
            os_release.trim()
        };
        assert_eq!(
            report,
            json!({
                "serverUUID": UUID,
                "metricsVersion": "3.0.2",
                "osName": os_name,
                "osArch": os_arch,
                "osVersion": os_version,
                "coreCount": thread::available_parallelism().map_or(1, usize::from),
                "service": {
                    "id": 36076,
                    "customCharts": [
                        {"chartId": "minecraft_version", "data": {"value": "26.3"}},
                        {"chartId": "players", "data": {"value": 7}},
                        {"chartId": "online_mode", "data": {"value": "online"}},
                        {"chartId": "rustolia_version", "data": {"value": "Rustolia-26.3"}},
                        {"chartId": "scheduler_type", "data": {"value": "WORK_STEALING"}}
                    ]
                }
            })
        );
    }

    #[test]
    fn omits_players_chart_when_empty() {
        for (scheduler_policy, name) in [
            (SchedulerPolicy::Edf, "EDF"),
            (SchedulerPolicy::Affinity, "AFFINITY"),
        ] {
            let report = payload(
                UUID,
                Snapshot {
                    players: 0,
                    online_mode: false,
                    scheduler_policy,
                },
            );
            let charts = report["service"]["customCharts"].as_array().unwrap();
            assert_eq!(charts.len(), 4);
            assert!(charts.iter().all(|item| item["chartId"] != "players"));
            assert_eq!(charts[1]["data"]["value"], "offline");
            assert_eq!(charts[3]["data"]["value"], name);
        }
    }

    #[test]
    fn posts_gzipped_payload_with_bstats_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/api/v2/data/server-implementation",
            listener.local_addr().unwrap()
        );
        let receiver = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(HTTP_TIMEOUT)).unwrap();
            socket.set_write_timeout(Some(HTTP_TIMEOUT)).unwrap();
            let mut request = BufReader::new(socket);
            let mut line = String::new();
            request.read_line(&mut line).unwrap();
            assert_eq!(line, "POST /api/v2/data/server-implementation HTTP/1.1\r\n");
            let mut headers = BTreeMap::new();
            loop {
                line.clear();
                assert_ne!(request.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                let (key, value) = line.split_once(':').unwrap();
                assert!(
                    headers
                        .insert(key.to_ascii_lowercase(), value.trim().to_owned())
                        .is_none()
                );
            }
            for (key, value) in [
                ("accept", "application/json"),
                ("connection", "close"),
                ("content-encoding", "gzip"),
                ("content-type", "application/json"),
                ("user-agent", "Metrics-Service/1"),
            ] {
                assert_eq!(headers[key], value);
            }
            let mut body = vec![0; headers["content-length"].parse().unwrap()];
            request.read_exact(&mut body).unwrap();
            let received: Value = serde_json::from_reader(GzDecoder::new(body.as_slice())).unwrap();
            request
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
                .unwrap();
            received
        });

        let report = payload(UUID, sample());
        submit(&agent(), &url, &Config::default(), &report.to_string()).unwrap();
        assert_eq!(receiver.join().unwrap(), report);
    }

    #[test]
    fn shutdown_and_drop_join_before_initial_submission() {
        let root = tempfile::tempdir().unwrap();
        thread::scope(|scope| {
            for finish in [BStatsHandle::shutdown, drop] {
                let elapsed = Instant::now();
                let handle =
                    BStatsHandle::start_with_setting(scope, root.path(), None, || unreachable!())
                        .unwrap()
                        .unwrap();
                finish(handle);
                assert!(elapsed.elapsed() < Duration::from_secs(1));
            }
        });
    }
}
