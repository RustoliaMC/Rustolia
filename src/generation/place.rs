use super::*;
use crate::commands::{Place,PlaceKind};
use crate::terrain::place::{Plan,Site};

impl Generator {
    pub(crate) fn plan_placement(&self,request:&Place,site:&Site<'_>)->io::Result<Option<Plan>>{
        let (features,structures)=match &self.decoration{
            Decoration::Features(features)=>(features,None),
            Decoration::Structures(features,catalog)=>(features,Some(catalog)),
            _=>return Ok(None),
        };
        let terrain=self.sampler.inner();
        if matches!(request.kind,PlaceKind::Feature) {
            let dimension=match self.preset{
                BiomePreset::Nether=>"nether",
                BiomePreset::End=>"end",
                _=>"overworld",
            };
            let order=self.flat.as_ref().map(|flat|flat.original_features.as_slice());
            return features.command_feature(request,site,&self.registry,terrain,dimension,order);
        }
        let Some(catalog)=structures else {return Ok(None)};
        catalog.command_structure(request,site,&self.registry,terrain,features,&self.climate)
    }
}
