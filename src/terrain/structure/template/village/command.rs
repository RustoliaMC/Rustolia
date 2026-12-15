use super::*;
use crate::commands::{Place, PlaceKind};

impl VillageStart<'_> {
    pub(in crate::terrain) fn bounds(&self) -> [ChunkPos; 2] {
        self.bounds
    }
}

impl<'a> StructurePlan<'a> {
    /// JigsawPlacement.generateJigsaw starts at a named socket. Unlike a
    /// natural village there is no heightmap projection or expansion hack.
    pub(in crate::terrain) fn command_jigsaw(
        &self,
        terrain: &TerrainSampler,
        request: &Place,
        source: ChunkPos,
    ) -> io::Result<Option<VillageStart<'a>>> {
        let PlaceKind::Jigsaw { target, depth } = &request.kind else {
            return Ok(None);
        };
        let catalogs = [
            self.villages,
            self.trial_chambers.map(|c| &c.0),
            self.camps.map(|c| &c.0),
            self.ancient_cities.map(|c| &c.0),
            self.outposts.map(|c| &c.0),
            self.trail_ruins.map(|c| &c.0),
        ];
        let Some((catalog, pool)) = catalogs
            .into_iter()
            .flatten()
            .find_map(|c| c.pools.get(&request.id).map(|p| (c, p)))
        else {
            return Ok(None);
        };
        if pool.ids.is_empty() {
            return Ok(None);
        }
        let mut random = WorldgenRandom::new(LegacyRandomSource::new(0));
        random.set_large_feature_seed(self.seed, source.x, source.z);
        let turn = random.next_bounded(4) as usize;
        let Some(element) = pool.ids[random.next_bounded(pool.ids.len() as i32) as usize] else {
            return Ok(None);
        };
        let shape = &catalog.shapes[&catalog.elements[element].name];
        let Some(socket) = layout::sockets(&mut random, shape)
            .into_iter()
            .find(|p| p.name == *target)
        else {
            return Ok(None);
        };
        let offset = jigsaw::rotate(socket.local, turn);
        let mut origin = std::array::from_fn(|i| request.pos[i] - offset[i]);
        origin[1] -= 1;
        let root = Piece::at(shape.size, element, turn, origin);
        let [x, _, z, u, _, v] = root.bb;
        let center = [(x + u) / 2, request.pos[1], (z + v) / 2];
        let mut heights = layout::Heights::new(terrain);
        let pieces = layout::grow(
            catalog,
            root,
            center,
            random,
            &mut heights,
            self.seed,
            Some(*depth as u8),
        )?;
        let (mut lo, mut hi) = (source, source);
        for piece in &pieces {
            lo.x = lo.x.min(piece.bb[0] >> 4);
            lo.z = lo.z.min(piece.bb[2] >> 4);
            hi.x = hi.x.max(piece.bb[3] >> 4);
            hi.z = hi.z.max(piece.bb[5] >> 4);
        }
        let kind = match catalog.family {
            Family::Village => TemplateKind::Village(KINDS[0]),
            Family::Trial => TemplateKind::TrialChambers,
            Family::Camp => TemplateKind::Camp(CAMP_KINDS[0]),
            Family::AncientCity => TemplateKind::AncientCity,
            Family::Outpost => TemplateKind::Outpost,
            Family::Trail => TemplateKind::TrailRuins,
        };
        Ok(Some(VillageStart {
            direct: true,
            catalog,
            source,
            kind,
            seed: self.seed,
            step: 0,
            index: 0,
            pieces: pieces.into(),
            bounds: [lo, hi],
        }))
    }
}
