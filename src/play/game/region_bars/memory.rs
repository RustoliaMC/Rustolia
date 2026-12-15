//! Canvas samples the JVM heap once a second. The native bar reports
//! Linux process RSS and the smallest visible memory ceiling, in bytes.
//! A cgroup's limit can also cover sibling processes and the page cache.
#[cfg(not(target_os = "linux"))]
pub(super) fn sample() -> Option<(u64, u64)> {
    None
}

#[cfg(target_os = "linux")]
pub(super) fn sample() -> Option<(u64, u64)> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    struct Reading {
        at: Instant,
        bytes: Option<(u64, u64)>,
    }
    // All players and worlds share this process. Cache failed reads too.
    static LAST: Mutex<Option<Reading>> = Mutex::new(None);
    let mut cache = LAST.lock().ok()?;
    if let Some(last) = cache.as_ref()
        && last.at.elapsed() < Duration::from_secs(1)
    {
        return last.bytes;
    }
    let at = Instant::now();
    let bytes = linux::read();
    *cache = Some(Reading { at, bytes });
    bytes
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::File;
    use std::io::Read;
    use std::path::{Component, Path, PathBuf};

    fn text(path: &Path, max: u64) -> Option<String> {
        let mut value = String::new();
        File::open(path)
            .ok()?
            .take(max + 1)
            .read_to_string(&mut value)
            .ok()?;
        (value.len() as u64 <= max).then_some(value)
    }

    fn kib(source: &str, key: &str) -> Option<u64> {
        let mut fields = source
            .lines()
            .find_map(|s| s.strip_prefix(key))?
            .split_ascii_whitespace();
        let value = fields.next()?.parse::<u64>().ok()?;
        (fields.next()? == "kB").then_some(())?;
        value.checked_mul(1024)
    }

    fn usage(status: &str, info: &str, limits: &str, group: Option<u64>) -> Option<(u64, u64)> {
        let used = kib(status, "VmRSS:")?;
        let total = kib(info, "MemTotal:")?;
        // Linux ignores RLIMIT_RSS. A finite soft RLIMIT_AS does constrain
        // the address space that can actually become resident.
        let address = limits
            .lines()
            .find_map(|s| s.strip_prefix("Max address space"))
            .and_then(|s| s.split_ascii_whitespace().next()?.parse::<u64>().ok());
        let maximum = total
            .min(address.unwrap_or(total))
            .min(group.unwrap_or(total));
        (maximum != 0).then_some((used, maximum))
    }

    fn absolute(path: &Path) -> bool {
        path.is_absolute() && !path.components().any(|c| c == Component::ParentDir)
    }

    fn mount_path(field: &str) -> PathBuf {
        field
            .replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\012", "\n")
            .replace("\\134", "\\")
            .into()
    }

    // A bind mount may expose only a subtree. Prefer the mount exposing
    // the most ancestors, so a stricter parent limit is still counted.
    fn locate(mounts: &str, group: &Path, legacy: bool) -> (PathBuf, PathBuf) {
        let mounted = mounts
            .lines()
            .filter_map(|line| {
                let (paths, info) = line.split_once(" - ")?;
                let mut fs = info.split_ascii_whitespace();
                let kind = fs.next()?;
                if legacy {
                    if kind != "cgroup" || !fs.nth(1)?.split(',').any(|v| v == "memory") {
                        return None;
                    }
                } else if kind != "cgroup2" {
                    return None;
                }
                let mut fields = paths.split_ascii_whitespace();
                let root = mount_path(fields.nth(3)?);
                let base = mount_path(fields.next()?);
                if !absolute(&base) || !absolute(&root) {
                    return None;
                }
                let path = base.join(group.strip_prefix(&root).ok()?);
                Some((root.components().count(), base, path))
            })
            .min_by_key(|(depth, _, _)| *depth);
        if let Some((_, base, path)) = mounted {
            return (base, path);
        }
        // A private cgroup namespace can report "/" while mountinfo
        // still names the host subtree. Check the conventional mount.
        let base = PathBuf::from(if legacy {
            "/sys/fs/cgroup/memory"
        } else {
            "/sys/fs/cgroup"
        });
        let path = base.join(group.strip_prefix("/").unwrap());
        (base, path)
    }

    fn group_limit(groups: &str, mounts: &str, read: impl Fn(&Path) -> Option<u64>) -> Option<u64> {
        let mut unified = None;
        let mut memory = None;
        for line in groups.lines() {
            let mut fields = line.splitn(3, ':');
            let id = fields.next()?;
            let controllers = fields.next()?;
            let path = Path::new(fields.next()?);
            if id == "0" && controllers.is_empty() {
                unified = Some(path);
            } else if controllers.split(',').any(|c| c == "memory") {
                memory = Some(path);
            }
        }
        let group = memory.or(unified)?;
        if !absolute(group) || group.components().count() > 64 {
            return None;
        }
        let (base, dir) = locate(mounts, group, memory.is_some());
        let file = if memory.is_some() {
            "memory.limit_in_bytes"
        } else {
            "memory.max"
        };
        dir.ancestors()
            .take_while(|dir| dir.starts_with(&base))
            .filter_map(|dir| read(&dir.join(file)))
            .min()
    }

    pub(super) fn read() -> Option<(u64, u64)> {
        let proc = |path: &str| text(Path::new(path), 64 * 1024);
        let groups = proc("/proc/self/cgroup").unwrap_or_default();
        let mounts = text(Path::new("/proc/self/mountinfo"), 256 * 1024).unwrap_or_default();
        let group = group_limit(&groups, &mounts, |p| text(p, 64)?.trim().parse().ok());
        usage(
            &proc("/proc/self/status")?,
            &proc("/proc/meminfo")?,
            &proc("/proc/self/limits").unwrap_or_default(),
            group,
        )
    }

    #[test]
    fn region_bar_memory_uses_the_smallest_visible_ceiling() {
        let rss = "VmSize: 32000 kB\nVmRSS:\t1250 kB\n";
        let info = "MemTotal: 8192 kB\n";
        let mount = "8 3 0:42 /work /run/bar\\040test rw - cgroup2 cgroup rw";
        let group = group_limit("0::/work/parent/child", mount, |p| match p.to_str()? {
            "/run/bar test/parent/child/memory.max" => Some(5 << 20),
            "/run/bar test/parent/memory.max" => Some(3 << 20),
            "/run/memory.max" => panic!("outside cgroup mount"),
            _ => None,
        });
        assert_eq!(usage(rss, info, "", group), Some((1_280_000, 3 << 20)));
        assert_eq!(
            usage(
                rss,
                info,
                "Max address space 2097152 unlimited bytes",
                group
            ),
            Some((1_280_000, 2 << 20))
        );
        assert_eq!(usage(rss, info, "", None), Some((1_280_000, 8 << 20)));
        assert_eq!(usage("", info, "", group), None);
        assert_eq!(usage(rss, info, "", Some(0)), None);
    }

    #[test]
    fn region_bar_memory_handles_legacy_and_container_roots() {
        let mount = "8 3 0:42 / /test rw - cgroup cgroup rw,memory";
        assert_eq!(
            group_limit("0::/\n3:memory:/game", mount, |p| (p
                == Path::new("/test/game/memory.limit_in_bytes"))
            .then_some(32)),
            Some(32)
        );
        let mount = "8 3 0:42 /docker/id /sys/fs/cgroup rw - cgroup2 cgroup rw";
        assert_eq!(
            group_limit("0::/", mount, |p| (p
                == Path::new("/sys/fs/cgroup/memory.max"))
            .then_some(64)),
            Some(64)
        );
        assert_eq!(group_limit("0::/../../outside", mount, |_| panic!()), None);
    }
}
