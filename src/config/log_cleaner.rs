use super::{CanvasConfig, invalid, validate::valid_time_span};
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CleanReport {
    pub removed: usize,
    pub warnings: Vec<String>,
}

pub fn clean_startup_logs(root: &Path, config: &CanvasConfig) -> io::Result<CleanReport> {
    clean_at(root, config, SystemTime::now())
}

fn clean_at(root: &Path, config: &CanvasConfig, now: SystemTime) -> io::Result<CleanReport> {
    let mut report = CleanReport::default();
    let logs = &config.server.logs;
    if !logs.enable_log_cleaner {
        return Ok(report);
    }
    let directory = root.join("logs");
    match directory.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(report),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(report),
        Err(error) => {
            report
                .warnings
                .push(format!("Unable to inspect logs: {error}"));
            return Ok(report);
        }
    }
    let entries = match directory.read_dir() {
        Ok(entries) => entries,
        Err(error) => {
            report
                .warnings
                .push(format!("Unable to read logs: {error}"));
            return Ok(report);
        }
    };
    let nanos = valid_time_span(&logs.cleaner_time_span, true)
        .and_then(|span| i64::try_from(span).ok())
        .ok_or_else(|| {
            invalid("invalid logs.cleaner-time-span or exceeds signed long nanoseconds")
        })?;
    let retention = Duration::from_nanos(nanos as u64);
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                report
                    .warnings
                    .push(format!("Unable to read log entry: {error}"));
                continue;
            }
        };
        let name = entry.file_name();
        if name.eq_ignore_ascii_case("latest.log") {
            continue;
        }
        let path = entry.path();
        let remove_if_old = || -> io::Result<bool> {
            let metadata = path.symlink_metadata()?;
            if metadata.is_file()
                && now
                    .duration_since(metadata.modified()?)
                    .is_ok_and(|age| age > retention)
            {
                fs::remove_file(&path)?;
                return Ok(true);
            }
            Ok(false)
        };
        match remove_if_old() {
            Ok(true) => report.removed += 1,
            Ok(false) => {}
            Err(error) => report.warnings.push(format!(
                "Unable to clean log {}: {error}",
                name.to_string_lossy()
            )),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ConfigReloader, properties::ServerProperties};
    use std::fs::{File, FileTimes};

    fn file_at(path: &Path, modified: SystemTime) {
        File::create(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
    }

    #[test]
    fn startup_cleaner_uses_strict_day_and_week_cutoffs_and_skips_special_entries() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for (span, days) in [("2 days", 2), ("1 week", 7)] {
            let root = tempfile::tempdir().unwrap();
            let logs = root.path().join("logs");
            fs::create_dir(&logs).unwrap();
            let cutoff = now - Duration::from_secs(days * 86_400);
            let second = Duration::from_secs(1);
            for name in ["old.gz", "latest.log", "LATEST.LOG"] {
                file_at(&logs.join(name), cutoff - second);
            }
            file_at(&logs.join("boundary.log"), cutoff);
            file_at(&logs.join("recent.log"), cutoff + second);
            fs::create_dir(logs.join("archive")).unwrap();
            file_at(&logs.join("archive/old.log"), cutoff - second);
            #[cfg(unix)]
            std::os::unix::fs::symlink(logs.join("archive/old.log"), logs.join("link.log"))
                .unwrap();

            assert_eq!(
                clean_at(root.path(), &CanvasConfig::default(), now).unwrap(),
                CleanReport::default()
            );
            assert!(logs.join("old.gz").exists());
            let enabled = CanvasConfig::from_yaml(
                &format!("logs: {{enable-log-cleaner: true, cleaner-time-span: {span}}}"),
                "",
            )
            .unwrap();
            assert_eq!(
                clean_at(root.path(), &enabled, now).unwrap(),
                CleanReport {
                    removed: 1,
                    warnings: vec![]
                }
            );
            assert!(!logs.join("old.gz").exists());
            for name in [
                "latest.log",
                "LATEST.LOG",
                "boundary.log",
                "recent.log",
                "archive/old.log",
            ] {
                assert!(logs.join(name).is_file(), "{name}");
            }
            #[cfg(unix)]
            assert!(logs.join("link.log").is_symlink());
        }
    }

    #[test]
    fn startup_cleaner_skips_missing_directory() {
        let root = tempfile::tempdir().unwrap();
        let enabled = CanvasConfig::from_yaml("logs: {enable-log-cleaner: true}", "").unwrap();
        assert_eq!(
            clean_startup_logs(root.path(), &enabled).unwrap(),
            CleanReport::default()
        );
        assert!(!root.path().join("logs").exists());
    }

    #[test]
    fn reloading_cleaner_settings_leaves_old_logs_in_place() {
        let root = tempfile::tempdir().unwrap();
        let live =
            ConfigReloader::status_only(root.path(), ServerProperties::from_bytes(b"").unwrap())
                .load()
                .unwrap();
        let logs = root.path().join("logs");
        fs::create_dir(&logs).unwrap();
        let old = logs.join("old.log");
        file_at(&old, SystemTime::UNIX_EPOCH);
        let config = root.path().join("config");
        fs::create_dir(&config).unwrap();
        fs::write(
            config.join("canvas-server.yml"),
            "logs: {enable-log-cleaner: true, cleaner-time-span: 1w}",
        )
        .unwrap();

        let reload = live.reload().unwrap();
        assert!(reload.snapshot.config.server.logs.enable_log_cleaner);
        assert!(old.is_file());
        assert_eq!(
            clean_startup_logs(root.path(), &reload.snapshot.config)
                .unwrap()
                .removed,
            1
        );
        assert!(!old.exists());
    }
}
