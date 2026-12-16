use std::fmt::Write;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::Path;

pub struct CpuInfoReport;

impl CpuInfoReport {
    pub const fn is_linux() -> bool {
        cfg!(target_os = "linux")
    }

    pub fn gather_cpu_report() -> io::Result<String> {
        Self::gather_from(
            Self::is_linux(),
            Path::new("/proc/cpuinfo"),
            Path::new("/sys/devices/system/cpu"),
            || std::thread::available_parallelism().map_or(1, usize::from),
        )
    }

    pub(super) fn gather_from(
        linux: bool,
        cpuinfo: &Path,
        sys_cpu: &Path,
        processors: impl FnOnce() -> usize,
    ) -> io::Result<String> {
        if !linux {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not supported in non-linux environments",
            ));
        }
        let cpuinfo =
            fs::read(cpuinfo).map_err(|_| io::Error::other("Couldn't read /proc/cpuinfo"))?;
        Ok(Self::format_report(
            &String::from_utf8_lossy(&cpuinfo),
            sys_cpu,
            processors(),
        ))
    }

    pub fn format_report(cpuinfo: &str, sys_cpu: &Path, processors: usize) -> String {
        let model = cpuinfo
            .split(['\n', '\r'])
            .find(|line| line.starts_with("model name"))
            .map_or("", |line| {
                line.rsplit_once(": ").map_or(line, |(_, model)| model)
            });

        let mut out = format!(
            "CPU Model: {model}\n====================================\nCPU   CORE   SOCKET  L1d:L1i:L2:L3\n"
        );
        for cpu in 0..processors {
            let root = sys_cpu.join(format!("cpu{cpu}"));
            let core = read_line(&root.join("topology/core_id"))
                .and_then(|line| parse_int(&line))
                .unwrap_or(cpu as i32);
            let socket = read_line(&root.join("topology/physical_package_id"))
                .and_then(|line| parse_int(&line))
                .unwrap_or(0);
            let cache = root.join("cache");
            let l1d = cache_id(&cache, "Data", None);
            let l1i = cache_id(&cache, "Instruction", None);
            let l2 = cache_id(&cache, "Unified", Some("2"));
            let l3 = cache_id(&cache, "Unified", Some("3"));
            writeln!(out, "{cpu:<5} {core:<6} {socket:<7} {l1d}:{l1i}:{l2}:{l3}")
                .expect("writing to String");
        }
        out
    }
}

fn read_line(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let len = BufReader::new(File::open(path).ok()?)
        .read_until(b'\n', &mut bytes)
        .ok()?;
    if len == 0 {
        return None;
    }
    let line = String::from_utf8_lossy(&bytes);
    Some(
        line.split(['\n', '\r'])
            .next()?
            .trim_matches(|c| c <= ' ')
            .to_owned(),
    )
}

fn cache_id(cache: &Path, kind: &str, level: Option<&str>) -> String {
    for index in 0..8 {
        let entry = cache.join(format!("index{index}"));
        if read_line(&entry.join("type")).as_deref() == Some(kind)
            && level.is_none_or(|level| read_line(&entry.join("level")).as_deref() == Some(level))
        {
            return read_line(&entry.join("id")).unwrap_or_else(|| index.to_string());
        }
    }
    "?".into()
}

fn parse_int(line: &str) -> Option<i32> {
    let (negative, digits) = line
        .strip_prefix('-')
        .map_or((false, line.strip_prefix('+').unwrap_or(line)), |rest| {
            (true, rest)
        });
    if digits.is_empty() {
        return None;
    }
    let magnitude = digits.encode_utf16().try_fold(0_i64, |value, unit| {
        let digit = i64::from(super::java_decimal_digit(unit)?);
        value.checked_mul(10)?.checked_add(digit)
    })?;
    i32::try_from(if negative { -magnitude } else { magnitude }).ok()
}
