use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use super::{CacheStats, DataProvider, HashCache, NoCache, PackOutput, invalid, output::relative};

struct Provider {
    id: String,
    enabled: bool,
    output: PackOutput,
    provider: Box<dyn DataProvider>,
}

pub struct DataGenerator {
    output: PackOutput,
    cache_version: Option<String>,
    always_generate: bool,
    ids: BTreeSet<String>,
    providers: Vec<Provider>,
}

impl DataGenerator {
    pub fn uncached(root: impl Into<PathBuf>) -> Self {
        Self {
            output: PackOutput::new(root),
            cache_version: None,
            always_generate: true,
            ids: BTreeSet::new(),
            providers: Vec::new(),
        }
    }

    pub fn cached(
        root: impl Into<PathBuf>,
        version: impl Into<String>,
        always_generate: bool,
    ) -> Self {
        Self {
            cache_version: Some(version.into()),
            always_generate,
            ..Self::uncached(root)
        }
    }

    pub fn vanilla_pack(&mut self, enabled: bool) -> PackGenerator<'_> {
        let output = self.output.clone();
        PackGenerator {
            generator: self,
            prefix: "vanilla".into(),
            enabled,
            output,
        }
    }

    pub fn builtin_datapack(&mut self, enabled: bool, id: &str) -> io::Result<PackGenerator<'_>> {
        let path = self.output.file(format!("data/minecraft/datapacks/{id}"))?;
        relative(Path::new(id))?;
        if id.contains('/') {
            return Err(invalid("invalid built-in pack id"));
        }
        Ok(PackGenerator {
            generator: self,
            prefix: id.into(),
            enabled,
            output: PackOutput::new(path),
        })
    }

    pub fn run(&self) -> io::Result<CacheStats> {
        if let Some(version) = &self.cache_version {
            let mut cache = HashCache::new(self.output.root(), version, self.ids.iter().cloned())?;
            for p in self.providers.iter().filter(|p| p.enabled) {
                if self.always_generate || cache.should_run(&p.id) {
                    cache.update(&p.id, |writer| p.provider.run(&p.output, writer))?;
                } else {
                    cache.skip();
                }
            }
            cache.finish()
        } else {
            let mut writer = NoCache::new(self.output.root())?;
            for p in self.providers.iter().filter(|p| p.enabled) {
                p.provider.run(&p.output, &mut writer)?;
            }
            Ok(CacheStats {
                written: writer.written,
                ..CacheStats::default()
            })
        }
    }
}

pub struct PackGenerator<'a> {
    generator: &'a mut DataGenerator,
    prefix: String,
    enabled: bool,
    output: PackOutput,
}

impl PackGenerator<'_> {
    pub fn output(&self) -> &PackOutput {
        &self.output
    }

    pub fn add_provider(&mut self, provider: impl DataProvider + 'static) -> io::Result<()> {
        let id = format!("{}/{}", self.prefix, provider.name());
        if !self.generator.ids.insert(id.clone()) {
            return Err(invalid(format!("duplicate provider {id}")));
        }
        self.generator.providers.push(Provider {
            id,
            enabled: self.enabled,
            output: self.output.clone(),
            provider: Box::new(provider),
        });
        Ok(())
    }
}
