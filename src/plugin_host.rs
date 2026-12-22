//! Native descriptor preflight and JVM adapter launch configuration.

mod zip;

use crate::paper_plugin_lifecycle::{
    dependency::{self, CyclePolicy, LoadingStrategy, Rejection},
    metadata::{
        DependencyPhase, MetadataError, PAPER_DESCRIPTOR, PluginKind, PluginMeta, SPIGOT_DESCRIPTOR,
    },
};
use serde::Deserialize;
use std::{
    collections::{HashMap, VecDeque},
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const BATCH_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct JarDescriptors {
    pub paper: Option<String>,
    pub bukkit: Option<String>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ValidatedPlugin {
    pub path: PathBuf,
    pub name: String,
    pub kind: PluginKind,
    pub version: String,
    pub folia_supported: bool,
    pub canvas_supported: bool,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct PluginPreflightPlan {
    pub ordered: Vec<ValidatedPlugin>,
}

#[derive(Debug)]
pub struct PluginPreflightError(io::Error);

impl std::fmt::Display for PluginPreflightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Plugin preflight failed: {}", self.0)
    }
}

impl std::error::Error for PluginPreflightError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// Expand directories in filename order, keeping explicit input order.
pub fn discover_plugin_jars(paths: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let mut jars = Vec::new();
    for path in paths {
        if path
            .symlink_metadata()
            .map_err(|error| at_path(path, error))?
            .is_dir()
        {
            let mut entries = fs::read_dir(path)
                .and_then(|entries| entries.collect::<io::Result<Vec<_>>>())
                .map_err(|error| at_path(path, error))?;
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let jar = entry.path();
                if is_jar(&jar) {
                    require_regular_file(&jar)?;
                    jars.push(jar);
                }
            }
        } else {
            if !is_jar(path) {
                return Err(at_path(
                    path,
                    invalid("expected a .jar file or plugin directory"),
                ));
            }
            require_regular_file(path)?;
            jars.push(path.clone());
        }
    }
    Ok(jars)
}

fn is_jar(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"))
}

fn require_regular_file(path: &Path) -> io::Result<()> {
    if path
        .metadata()
        .map_err(|error| at_path(path, error))?
        .is_file()
    {
        Ok(())
    } else {
        Err(at_path(path, invalid("expected a regular plugin JAR")))
    }
}

/// Read the root descriptors without extracting anything to disk.
pub fn read_jar_descriptors(jar_path: &Path) -> io::Result<JarDescriptors> {
    let mut budget = BATCH_LIMIT;
    zip::read(jar_path, &mut budget)
}

/// Validate all selected archives and order them for the requested phase.
pub fn preflight_plugins(
    paths: &[PathBuf],
    phase: DependencyPhase,
) -> Result<PluginPreflightPlan, PluginPreflightError> {
    preflight(paths, &[phase]).map_err(PluginPreflightError)
}

/// Check both phases and return server order for startup.
pub fn preflight_server_plugins(
    paths: &[PathBuf],
) -> Result<PluginPreflightPlan, PluginPreflightError> {
    preflight(
        paths,
        &[DependencyPhase::Bootstrap, DependencyPhase::Server],
    )
    .map_err(PluginPreflightError)
}

#[derive(Deserialize)]
struct SupportFlags {
    #[serde(rename = "folia-supported")]
    folia: Option<serde_json::Value>,
    #[serde(rename = "canvas-supported")]
    canvas: Option<serde_json::Value>,
}

impl SupportFlags {
    fn enabled(flag: Option<serde_json::Value>) -> bool {
        match flag {
            Some(serde_json::Value::Bool(value)) => value,
            Some(serde_json::Value::String(value)) => value.eq_ignore_ascii_case("true"),
            _ => false,
        }
    }
}

fn parse_descriptor(
    kind: PluginKind,
    yaml: &str,
    filename: &str,
) -> io::Result<(PluginMeta, bool, bool)> {
    let descriptor_error = |error| invalid(format!("{filename}: {error}"));
    let meta = PluginMeta::parse(kind, yaml).map_err(descriptor_error)?;
    let unsupported_folia = |error| match kind {
        PluginKind::Paper => invalid(format!(
            "{filename}: Could not load plugin '{} v{}' as it is not marked as supporting Folia!",
            meta.name(),
            meta.version()
        )),
        PluginKind::Spigot => descriptor_error(error),
    };
    meta.validate_for_canvas().map_err(|error| match error {
        MetadataError::UnsupportedFolia(_) => unsupported_folia(error),
        other => descriptor_error(other),
    })?;
    let options = serde_saphyr::options! {
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
    };
    let flags: SupportFlags = serde_saphyr::from_str_with_options(yaml, options)
        .map_err(|error| descriptor_error(MetadataError::InvalidYaml(error.to_string())))?;
    let folia = SupportFlags::enabled(flags.folia);
    let canvas = SupportFlags::enabled(flags.canvas);
    if !folia && !canvas {
        return Err(unsupported_folia(MetadataError::UnsupportedFolia(
            meta.name().to_owned(),
        )));
    }
    Ok((meta, folia, canvas))
}

fn select_descriptor(descriptors: &JarDescriptors) -> io::Result<(PluginMeta, bool, bool)> {
    if let Some(yaml) = &descriptors.paper {
        parse_descriptor(PluginKind::Paper, yaml, PAPER_DESCRIPTOR)
    } else if let Some(yaml) = &descriptors.bukkit {
        parse_descriptor(PluginKind::Spigot, yaml, SPIGOT_DESCRIPTOR)
    } else {
        Err(invalid(MetadataError::MissingDescriptor.to_string()))
    }
}

fn preflight(paths: &[PathBuf], phases: &[DependencyPhase]) -> io::Result<PluginPreflightPlan> {
    let mut budget = BATCH_LIMIT;
    let mut plugins = Vec::new();
    let mut metas = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    for path in discover_plugin_jars(paths)? {
        let (meta, folia_supported, canvas_supported) = zip::read(&path, &mut budget)
            .and_then(|descriptors| select_descriptor(&descriptors))
            .map_err(|error| at_path(&path, error))?;
        for identifier in
            std::iter::once(meta.name()).chain(meta.provides.iter().map(String::as_str))
        {
            if let Some(previous) = names.insert(identifier.to_lowercase(), plugins.len()) {
                let previous_path = plugins
                    .get(previous)
                    .map_or(path.as_path(), |plugin: &ValidatedPlugin| {
                        plugin.path.as_path()
                    });
                return Err(at_path(
                    &path,
                    invalid(format!(
                        "duplicate plugin name or alias {identifier:?}, already declared in {}",
                        previous_path.display()
                    )),
                ));
            }
        }
        plugins.push(ValidatedPlugin {
            path,
            name: meta.name().to_owned(),
            kind: meta.kind(),
            version: meta.version().to_owned(),
            folia_supported,
            canvas_supported,
        });
        metas.push(meta);
    }

    for meta in &mut metas {
        if meta.kind() == PluginKind::Spigot {
            meta.resolve_server_dependency_names(|name| {
                names
                    .get(&name.to_lowercase())
                    .map(|&index| plugins[index].name.clone())
            });
        }
    }

    let candidates: Vec<_> = metas.iter().collect();
    let strategy = if metas.iter().all(|meta| meta.kind() == PluginKind::Spigot) {
        LoadingStrategy::Legacy
    } else {
        LoadingStrategy::Modern
    };
    let mut order = Vec::new();
    for &phase in phases {
        validate_hard_dependencies(&metas, phase)?;
        let plan = dependency::resolve(&candidates, &[], phase, strategy, CyclePolicy::Reject)
            .map_err(|error| invalid(error.to_string()))?;
        if let Some(rejection) = plan.rejected.first() {
            return Err(invalid(match rejection {
                Rejection::Missing {
                    plugin,
                    dependencies,
                } => {
                    format!("{plugin} requires {}", dependencies.join(", "))
                }
                Rejection::Duplicate { plugin } => format!("duplicate plugin {plugin}"),
                Rejection::Circular { plugin } => format!("cyclic dependencies for {plugin}"),
            }));
        }
        order = plan.ordered;
    }
    let mut plugins: Vec<_> = plugins.into_iter().map(Some).collect();
    let ordered = order
        .into_iter()
        .map(|meta| {
            plugins[names[&meta.name().to_lowercase()]]
                .take()
                .expect("one entry per plugin")
        })
        .collect();
    Ok(PluginPreflightPlan { ordered })
}

// Paper can require a provider's presence without specifying a load edge.
// Check hard dependency cycles even when the load-order graph omits an edge.
fn validate_hard_dependencies(metas: &[PluginMeta], phase: DependencyPhase) -> io::Result<()> {
    let providers: HashMap<_, _> = metas
        .iter()
        .enumerate()
        .flat_map(|(index, meta)| {
            std::iter::once(meta.name())
                .chain(meta.provides.iter().map(String::as_str))
                .map(move |name| (name, index))
        })
        .collect();
    let mut remaining = vec![0; metas.len()];
    let mut dependents = vec![Vec::new(); metas.len()];
    for (index, meta) in metas.iter().enumerate() {
        for dep in meta.dependencies(phase).iter().filter(|dep| dep.required) {
            let Some(&provider) = providers.get(dep.name.as_str()) else {
                return Err(invalid(format!(
                    "{} requires {} ({phase:?} phase)",
                    meta.name(),
                    dep.name
                )));
            };
            remaining[index] += 1;
            dependents[provider].push(index);
        }
    }
    let mut ready: VecDeque<_> = (0..metas.len())
        .filter(|&index| remaining[index] == 0)
        .collect();
    while let Some(provider) = ready.pop_front() {
        for &dependent in &dependents[provider] {
            remaining[dependent] -= 1;
            if remaining[dependent] == 0 {
                ready.push_back(dependent);
            }
        }
    }
    let blocked: Vec<_> = metas
        .iter()
        .zip(remaining)
        .filter_map(|(meta, degree)| (degree != 0).then_some(meta.name()))
        .collect();
    if blocked.is_empty() {
        Ok(())
    } else {
        Err(invalid(format!(
            "cyclic plugin dependencies ({phase:?} phase) block {}",
            blocked.join(", ")
        )))
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct SidecarLaunchSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub config_root: PathBuf,
}

impl SidecarLaunchSpec {
    pub fn build(server_root: &Path, plan: &PluginPreflightPlan) -> io::Result<Option<Self>> {
        if plan.ordered.is_empty() {
            return Ok(None);
        }
        let script = [
            std::env::var_os("RUSTOLIA_PLUGIN_HOST_DIR").map(PathBuf::from),
            crate::assets_path::executable_directory().map(|dir| dir.join("plugin-host")),
            Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/plugins")),
        ]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("launch.sh"))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "cannot find plugin-host/launch.sh")
        })?;
        let mut args = vec![script.into_os_string()];
        for plugin in &plan.ordered {
            args.push("--plugin".into());
            args.push(plugin.path.clone().into_os_string());
        }
        Ok(Some(Self {
            program: "bash".into(),
            args,
            config_root: server_root.to_owned(),
        }))
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .env("RUSTOLIA_PLUGIN_CONFIG", &self.config_root);
        if let Ok(registry) =
            crate::assets_path::resolve(crate::registry::VANILLA_SNAPSHOT).canonicalize()
        {
            command.env("RUSTOLIA_PLUGIN_REGISTRY", registry);
        }
        command
    }
}

fn at_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_DESCRIPTOR: &str = "name: Preferred\nmain: example.Plugin\nversion: '1.0'\n\
        api-version: '26.3'\nfolia-supported: true\n";
    const BROKEN_DESCRIPTOR: &str = "name: [";

    #[test]
    fn paper_descriptor_ignores_broken_bukkit_descriptor() {
        for bukkit in [
            BROKEN_DESCRIPTOR,
            "name: Secondary\nmain: example.Plugin\nversion: '1.0'",
        ] {
            let (meta, folia, _) = select_descriptor(&JarDescriptors {
                paper: Some(VALID_DESCRIPTOR.into()),
                bukkit: Some(bukkit.into()),
            })
            .unwrap();
            assert_eq!(meta.kind(), PluginKind::Paper);
            assert_eq!(meta.name(), "Preferred");
            assert!(folia);
        }
    }

    #[test]
    fn descriptor_selection_rejects_missing_or_invalid_selected_descriptor() {
        assert_eq!(
            select_descriptor(&JarDescriptors::default())
                .unwrap_err()
                .to_string(),
            MetadataError::MissingDescriptor.to_string()
        );
        for (paper, bukkit, filename) in [
            (
                Some(BROKEN_DESCRIPTOR),
                Some(VALID_DESCRIPTOR),
                PAPER_DESCRIPTOR,
            ),
            (None, Some(BROKEN_DESCRIPTOR), SPIGOT_DESCRIPTOR),
        ] {
            let error = select_descriptor(&JarDescriptors {
                paper: paper.map(str::to_owned),
                bukkit: bukkit.map(str::to_owned),
            })
            .unwrap_err();
            assert!(error.to_string().starts_with(filename), "{error}");
        }
        let (meta, _, _) = select_descriptor(&JarDescriptors {
            paper: None,
            bukkit: Some(VALID_DESCRIPTOR.into()),
        })
        .unwrap();
        assert_eq!(meta.kind(), PluginKind::Spigot);
    }

    #[test]
    fn directory_jars_are_discovered_in_filename_order() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        for name in ["z.jar", "ignored.txt", "a.JAR", "b.jar"] {
            fs::write(directory.path().join(name), [])?;
        }
        let jars = discover_plugin_jars(&[directory.path().to_owned()])?;
        assert_eq!(
            jars,
            ["a.JAR", "b.jar", "z.jar"].map(|name| directory.path().join(name))
        );
        Ok(())
    }

    #[test]
    fn empty_plan_needs_no_launcher() {
        let plan = preflight_plugins(&[], DependencyPhase::Server).unwrap();
        assert!(plan.ordered.is_empty());
        assert_eq!(
            SidecarLaunchSpec::build(Path::new("server"), &plan).unwrap(),
            None
        );
    }
}
