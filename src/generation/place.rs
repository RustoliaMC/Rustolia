use super::*;
use crate::commands::{Place, PlaceKind};
use crate::terrain::place::{Plan, Site};

impl Generator {
    pub(crate) fn plan_placement(
        &self,
        request: &Place,
        site: &Site<'_>,
    ) -> io::Result<Option<Plan>> {
        let (features, structures) = match &self.decoration {
            Decoration::Features(features) => (features, None),
            Decoration::Structures(features, catalog) => (features, Some(catalog)),
            _ => return Ok(None),
        };
        let terrain = self.sampler.inner();
        if matches!(request.kind, PlaceKind::Feature) {
            let dimension = match self.preset {
                BiomePreset::Nether => "nether",
                BiomePreset::End => "end",
                _ => "overworld",
            };
            let order = self
                .flat
                .as_ref()
                .map(|flat| flat.original_features.as_slice());
            return features.command_feature(
                request,
                site,
                &self.registry,
                terrain,
                dimension,
                order,
            );
        }
        if let Some(catalog) = structures {
            return catalog.command_structure(
                request,
                site,
                &self.registry,
                terrain,
                features,
                &self.climate,
            );
        }
        if !matches!(request.kind, PlaceKind::Structure) {
            return Ok(None);
        }
        // Explicit placement is available when natural structures are disabled.
        let registry = &self.registry;
        let mut catalog = StructureCatalog::load(VANILLA_STRUCTURES, registry)?;
        catalog = match request.id.as_str() {
            "minecraft:desert_pyramid" | "minecraft:jungle_pyramid" => {
                catalog.with_temples(TempleCatalog::load(VANILLA_TEMPLES, registry)?)
            }
            "minecraft:monument" => catalog.with_monuments(registry)?,
            "minecraft:trial_chambers" => catalog
                .with_trial_chambers(TrialChamberCatalog::load(VANILLA_TRIAL_CHAMBERS, registry)?),
            "minecraft:ancient_city" => catalog
                .with_ancient_cities(AncientCityCatalog::load(VANILLA_ANCIENT_CITIES, registry)?),
            "minecraft:trail_ruins" => {
                catalog.with_trail_ruins(TrailRuinsCatalog::load(VANILLA_TRAIL_RUINS, registry)?)
            }
            "minecraft:pillager_outpost" => {
                catalog.with_outposts(OutpostCatalog::load(VANILLA_OUTPOSTS, registry)?)
            }
            id if id.starts_with("minecraft:village_") => {
                catalog.with_villages(VillageCatalog::load(VANILLA_VILLAGES, registry)?)
            }
            id if id.starts_with("minecraft:abandoned_camp_") => {
                catalog.with_camps(CampCatalog::load(VANILLA_CAMPS, registry)?)
            }
            "minecraft:igloo" | "minecraft:shipwreck" | "minecraft:shipwreck_beached" => {
                catalog.with_templates(TemplateCatalog::load(VANILLA_TEMPLATES, registry)?)
            }
            id if id.starts_with("minecraft:ruined_portal") => {
                catalog.with_templates(TemplateCatalog::load(VANILLA_TEMPLATES, registry)?)
            }
            "minecraft:ocean_ruin_cold" | "minecraft:ocean_ruin_warm" => {
                catalog.with_ruins(RuinCatalog::load(VANILLA_RUINS, registry)?)
            }
            "minecraft:end_city" => {
                catalog.with_end_cities(CityCatalog::load(VANILLA_CITIES, registry)?)
            }
            "minecraft:nether_fossil" => {
                catalog.with_fossils(FossilCatalog::load(VANILLA_FOSSILS, registry)?)
            }
            "minecraft:bastion_remnant" => {
                catalog.with_bastions(BastionCatalog::load(VANILLA_BASTIONS, registry)?)
            }
            "minecraft:fortress" => {
                catalog.with_fortresses(FortressCatalog::load(VANILLA_FORTRESSES, registry)?)
            }
            _ => catalog,
        };
        if let Some(flat) = &self.flat {
            catalog.restrict_flat(flat.biome, None)?;
        }
        catalog.command_structure(
            request,
            site,
            &self.registry,
            terrain,
            features,
            &self.climate,
        )
    }
}
