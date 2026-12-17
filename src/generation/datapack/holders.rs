//! Resolve transitive registry references before exposing generators.
use super::*;
use crate::{
    worldgen_density::material::{MaterialRule, Rule},
    worldgen_templates::{
        pools::{self, StructurePoolElement as Element, TemplatePoolHolder},
        processors::ProcessorListHolder,
    },
};
use std::collections::BTreeSet;

fn require<T>(entries: &Entries<T>, kind: R, k: &str) -> io::Result<()> {
    if entries.contains_key(k) || BASE.get(&kind.key(k).map_err(invalid)?).is_some() {
        Ok(())
    } else {
        Err(invalid(format!("unknown {} {k}", kind.path())))
    }
}
impl DataPackWorldgen {
    fn pool_element(&self, e: &Element) -> io::Result<()> {
        match e {
            Element::Single(single) | Element::LegacySingle(single) => {
                if let ProcessorListHolder::Reference(k) = &single.processors {
                    require(&self.processor_lists, R::ProcessorList, &k.to_string())?;
                }
            }
            Element::List(list) => {
                for child in list.elements() {
                    self.pool_element(child)?
                }
            }
            Element::Feature {
                feature: pools::PlacedFeatureHolder::Reference(k),
                ..
            } => require(&self.placed_features, R::PlacedFeature, &k.to_string())?,
            _ => {}
        }
        Ok(())
    }
    fn pool(&self, p: &StructureTemplatePool) -> io::Result<()> {
        match &p.fallback {
            TemplatePoolHolder::Reference(k) => {
                require(&self.template_pools, R::TemplatePool, &k.to_string())?
            }
            TemplatePoolHolder::Direct(inner) => self.pool(inner)?,
        }
        for entry in &p.elements {
            self.pool_element(&entry.element)?
        }
        Ok(())
    }
    pub(super) fn check_templates(&self) -> io::Result<()> {
        for (name, pool) in &self.template_pools {
            self.pool(pool)
                .map_err(|e| invalid(format!("template_pool/{name}: {e}")))?;
        }
        for (name, s) in &self.structures {
            if let Some(pool) = s.config.get("start_pool") {
                require(&self.template_pools, R::TemplatePool, &key(pool)?)
                    .map_err(|e| invalid(format!("structure/{name}: {e}")))?;
            }
        }
        Ok(())
    }

    // Only open the native terrain snapshot for vanilla holders that the
    // pack actually references. Self-contained packs need no snapshot.
    pub(super) fn link_graphs(&mut self, reg: &RegistrySnapshot) -> io::Result<()> {
        let mut names = BTreeSet::new();
        for f in self.densities.values() {
            references(f, &mut names);
        }
        for (name, settings) in &self.noise_settings {
            let r = &settings.noise_router;
            for f in [
                &r.final_density,
                &r.temperature,
                &r.vegetation,
                &r.continents,
                &r.erosion,
                &r.depth,
                &r.ridges,
                &r.chunk_surface_level,
            ] {
                references(f, &mut names)
            }
            if let Some(a) = &settings.aquifers {
                for f in [
                    &a.barrier,
                    &a.fluid_level_floodedness,
                    &a.fluid_level_spread,
                    &a.lava,
                    &a.exclusion,
                    &a.surface_level,
                ] {
                    references(f, &mut names)
                }
            }
            for f in &settings.debug_functions {
                references(&f.function, &mut names)
            }
            self.material(
                &settings.material_rule,
                reg,
                settings.ore_veins_enabled,
                &mut names,
                &mut BTreeSet::new(),
            )
            .map_err(|e| invalid(format!("noise_settings/{name}: {e}")))?;
        }
        let mut builtins = None;
        while let Some(name) = names.pop_first() {
            if self.densities.contains_key(&name) || !name.starts_with("minecraft:") {
                continue;
            }
            if builtins.is_none() {
                let path = crate::assets_path::resolve(crate::terrain::VANILLA_TERRAIN);
                if !path.try_exists()? {
                    break;
                }
                builtins = Some(crate::terrain::Terrain::density_holders(&path)?);
            }
            if let Some(v) = builtins.as_ref().unwrap().get(&name) {
                let f = decode(v).map_err(|e| invalid(format!("density_function/{name}: {e}")))?;
                references(&f, &mut names);
                self.densities.insert(name, f);
            }
        }
        Ok(())
    }

    fn material(
        &self,
        m: &MaterialRule,
        reg: &RegistrySnapshot,
        ores: bool,
        names: &mut BTreeSet<String>,
        active: &mut BTreeSet<String>,
    ) -> io::Result<()> {
        let check = |v: &Value| state(reg, &decode::<Block>(v)?.0);
        match m {
            MaterialRule::Reference(k) => {
                if active.len() >= 64 || !active.insert(k.clone()) {
                    return Err(invalid(format!("cyclic or oversized material rule {k}")));
                }
                let rule = self
                    .materials
                    .rules
                    .get(k)
                    .ok_or_else(|| invalid(format!("missing material rule {k}")))?;
                self.material(rule, reg, ores, names, active)?;
                active.remove(k);
            }
            MaterialRule::Direct(rule) => match rule {
                Rule::Sequence { sequence } => {
                    for child in sequence {
                        self.material(child, reg, ores, names, active)?
                    }
                }
                Rule::Condition { if_true, then_run } => {
                    let _condition = if_true
                        .compile(&self.materials)
                        .map_err(|e| invalid(format!("material condition {e:?}")))?;
                    self.material(then_run, reg, ores, names, active)?;
                }
                Rule::Block { result_state } => {
                    check(result_state)?;
                }
                Rule::OreVein {
                    density,
                    richness,
                    filler_gap,
                    ore_block,
                    raw_ore_block,
                    filler_block,
                    raw_ore_chance,
                } if ores => {
                    if !(0.0..=1.).contains(raw_ore_chance) {
                        return Err(invalid("invalid raw ore chance"));
                    }
                    for v in [ore_block, raw_ore_block, filler_block] {
                        check(v)?;
                    }
                    for f in [density, richness, filler_gap] {
                        references(f, names)
                    }
                }
                _ => {}
            },
        }
        Ok(())
    }
}

fn references(f: &DensityFunction, names: &mut BTreeSet<String>) {
    match f {
        DensityFunction::Reference(k) => {
            names.insert(k.clone());
        }
        DensityFunction::Direct(op) => {
            let _ = op.rewrite_children(&mut |child| {
                references(child, names);
                Ok::<_, std::convert::Infallible>(DensityFunction::constant(0.))
            });
        }
        DensityFunction::PreparedCache { input, .. } => references(input, names),
    }
}
