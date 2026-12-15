use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug)]
pub struct CraftBukkitMain {
    pub boot_time: SystemTime,
    pub use_jline: bool,
    pub use_console: bool,
    pub options: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartMode {
    Help,
    Version,
    Boot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandLineError {
    Unknown(String),
    MissingValue(String),
    InvalidValue(String),
    InvalidWorkingDirectory,
}

impl CraftBukkitMain {
    pub fn parse(
        args: &[String],
        boot_time: SystemTime,
    ) -> Result<(StartMode, Self), CommandLineError> {
        let mut parsed = Self {
            boot_time,
            use_jline: true,
            use_console: true,
            options: BTreeMap::new(),
        };
        let mut arguments = args.iter();
        while let Some(argument) = arguments.next() {
            let Some(option) = argument.strip_prefix('-') else {
                continue;
            };
            let option = option.strip_prefix('-').unwrap_or(option);
            if option.is_empty() {
                break;
            }
            let (name, value) = option
                .split_once('=')
                .map_or((option, None), |(n, v)| (n, Some(v)));
            let (name, takes_value) = match name {
                "?" | "help" => ("help", false),
                "v" | "version" => ("version", false),
                "c" | "config" => ("config", true),
                "P" | "plugins" => ("plugins", true),
                "h" | "host" | "server-ip" => ("host", true),
                "W" | "world-dir" | "universe" | "world-container" => ("world-dir", true),
                "w" | "world" | "level-name" => ("world", true),
                "p" | "port" | "server-port" => ("port", true),
                "o" | "online-mode" => ("online-mode", true),
                "s" | "size" | "max-players" => ("max-players", true),
                "b" | "bukkit-settings" => ("bukkit-settings", true),
                "C" | "commands-settings" => ("commands-settings", true),
                "S" | "spigot-settings" => ("spigot-settings", true),
                "paper-dir" | "paper-settings-directory" => ("paper-dir", true),
                "paper" | "paper-settings" => ("paper", true),
                "add-plugin" | "add-extra-plugin-jar" => ("add-plugin", true),
                "add-plugin-dir" | "add-extra-plugin-dir" => ("add-plugin-dir", true),
                "server-name" | "serverId" | "pidFile" => (name, true),
                "jfrProfile"
                | "forceUpgrade"
                | "eraseCache"
                | "recreateRegionFiles"
                | "safeMode"
                | "nogui"
                | "nojline"
                | "noconsole"
                | "demo"
                | "bonusChest"
                | "initSettings" => (name, false),
                _ => return Err(CommandLineError::Unknown(name.into())),
            };
            let values = parsed.options.entry(name.into()).or_default();
            if takes_value {
                let value = value
                    .or_else(|| arguments.next().map(String::as_str))
                    .ok_or_else(|| CommandLineError::MissingValue(name.into()))?;
                let valid = match name {
                    "port" | "max-players" => value.parse::<i32>().is_ok(),
                    "online-mode" => {
                        value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false")
                    }
                    _ => true,
                };
                if !valid {
                    return Err(CommandLineError::InvalidValue(name.into()));
                }
                values.push(value.into());
            } else if value.is_some() {
                return Err(CommandLineError::InvalidValue(name.into()));
            }
        }
        for (key, value) in [
            ("config", "server.properties"),
            ("plugins", "plugins"),
            ("world-dir", "."),
            ("bukkit-settings", "bukkit.yml"),
            ("commands-settings", "commands.yml"),
            ("spigot-settings", "spigot.yml"),
            ("paper-dir", "config"),
            ("paper", "paper.yml"),
            ("server-name", "Unknown Server"),
        ] {
            parsed
                .options
                .entry(key.into())
                .or_insert_with(|| vec![value.into()]);
        }
        let mode = if parsed.options.contains_key("help") {
            StartMode::Help
        } else if parsed.options.contains_key("version") {
            StartMode::Version
        } else {
            StartMode::Boot
        };
        if mode == StartMode::Boot {
            parsed.use_console = !parsed.options.contains_key("noconsole");
            parsed.use_jline = parsed.use_console && !parsed.options.contains_key("nojline");
        }
        Ok((mode, parsed))
    }

    pub fn check_working_directory(path: &Path) -> Result<(), CommandLineError> {
        if path.to_string_lossy().contains(['!', '+']) {
            Err(CommandLineError::InvalidWorkingDirectory)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleEntry {
    pub sha256: String,
    pub path: PathBuf,
}

impl BundleEntry {
    pub fn parse(line: &str) -> io::Result<Self> {
        let (hash, path) = line.split_once(' ').ok_or_else(bad_manifest)?;
        let path = path.strip_prefix('/').ok_or_else(bad_manifest)?;
        let file = PathBuf::from(path);
        if hash.len() != 64
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            || path.is_empty()
            || path.contains(' ')
            || !file
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(bad_manifest());
        }
        Ok(Self {
            sha256: hash.into(),
            path: file,
        })
    }
}
fn bad_manifest() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid bundle entry")
}

pub struct BootstrapMain {
    pub directory: PathBuf,
    pub read_only: bool,
}

impl BootstrapMain {
    pub fn run<R>(
        &self,
        main_class: Option<&str>,
        args: &[String],
        mut resource: impl FnMut(&Path) -> io::Result<Vec<u8>>,
        sha256: impl Fn(&[u8]) -> String,
        launch: impl FnOnce(&str, &[PathBuf], &[String]) -> io::Result<R>,
    ) -> io::Result<Option<R>> {
        let default_main = resource(Path::new("META-INF/main-class"))?;
        let default_main = std::str::from_utf8(&default_main).map_err(|_| bad_manifest())?;
        let main_class = main_class.or_else(|| default_main.lines().next());
        let paths = self.prepare(resource, sha256)?;
        main_class
            .filter(|class| !class.is_empty())
            .map(|class| launch(class, &paths, args))
            .transpose()
    }

    /// The host supplies embedded resources and SHA-256, then launches its server entry point.
    pub fn prepare(
        &self,
        mut resource: impl FnMut(&Path) -> io::Result<Vec<u8>>,
        sha256: impl Fn(&[u8]) -> String,
    ) -> io::Result<Vec<PathBuf>> {
        fs::create_dir_all(&self.directory)?;
        let mut paths = Vec::new();
        for subdir in ["versions", "libraries"] {
            let manifest = resource(&Path::new("META-INF").join(format!("{subdir}.list")))?;
            let manifest = std::str::from_utf8(&manifest).map_err(|_| bad_manifest())?;
            for line in manifest.lines() {
                let entry = BundleEntry::parse(line)?;
                if entry.path.to_string_lossy().starts_with("minecraft-server") {
                    continue;
                }
                let relative = Path::new(subdir).join(entry.path);
                let target = self.directory.join(&relative);
                if !self.read_only {
                    let valid = match fs::read(&target) {
                        Ok(bytes) => sha256(&bytes).eq_ignore_ascii_case(&entry.sha256),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                        Err(error) => return Err(error),
                    };
                    if !valid {
                        let bytes = resource(&Path::new("META-INF").join(relative))?;
                        if let Some(parent) = target.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::write(&target, bytes)?;
                    }
                }
                paths.push(target);
            }
        }
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_main_applies_aliases_defaults_and_console_flags() {
        let args = [
            "-p",
            "25570",
            "--noconsole",
            "--add-plugin=x.jar",
            "--add-extra-plugin-jar",
            "y.jar",
        ];
        let args = args.map(str::to_owned);
        let (action, main) = CraftBukkitMain::parse(&args, SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(action, StartMode::Boot);
        assert_eq!(main.options["port"], ["25570"]);
        assert_eq!(main.options["config"], ["server.properties"]);
        assert_eq!(main.options["add-plugin"], ["x.jar", "y.jar"]);
        assert!(!main.use_console);
        assert!(!main.use_jline);
    }
}
