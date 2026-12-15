//! Worker-local sampling state and reusable volume caches.
use super::blending::Blender;
use super::buffer::GlobalDensityBufferArena;
use super::{
    DensityBuffer, DensityBufferArena, DensityFunction, DensityVolume, ScopedDensityBuffer,
};
use crate::phys::BlockPos;
use std::{collections::HashMap, sync::Arc};

pub type Sampler = Arc<dyn DensitySampler>;

pub trait DensitySampler: Send + Sync {
    fn sample_value(&self, context: &mut SamplerContext, block: BlockPos) -> f32;

    fn sample_volume(
        &self,
        context: &mut SamplerContext,
        output: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        assert_eq!(output.size(), volume.size());
        for (slot, block) in output.values_mut().iter_mut().zip(volume.blocks()) {
            *slot = self.sample_value(context, block);
        }
    }
}

impl<F> DensitySampler for F
where
    F: Fn(&mut SamplerContext, BlockPos) -> f32 + Send + Sync,
{
    fn sample_value(&self, context: &mut SamplerContext, block: BlockPos) -> f32 {
        self(context, block)
    }
}

pub(crate) fn sampler(
    f: impl Fn(&mut SamplerContext, BlockPos) -> f32 + Send + Sync + 'static,
) -> Sampler {
    Arc::new(f)
}

pub struct BoundDensitySampler<'a> {
    sampler: Sampler,
    context: &'a mut SamplerContext,
}

impl<'a> BoundDensitySampler<'a> {
    pub fn new(sampler: Sampler, context: &'a mut SamplerContext) -> Self {
        Self { sampler, context }
    }
    pub fn sample_value(&mut self, block: BlockPos) -> f32 {
        self.sampler.sample_value(self.context, block)
    }
    pub fn sample_volume(&mut self, volume: DensityVolume) -> ScopedDensityBuffer {
        let mut out = self.context.acquire_buffer(volume);
        self.sampler.sample_volume(self.context, &mut out, volume);
        out
    }
}

pub trait DensitySamplerSet {
    type Error;
    fn get(&mut self, function: &DensityFunction) -> Result<Sampler, Self::Error>;
    fn sample_value(
        &mut self,
        function: &DensityFunction,
        context: &mut SamplerContext,
        position: BlockPos,
    ) -> Result<f32, Self::Error> {
        Ok(self.get(function)?.sample_value(context, position))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheId {
    pub compiler: u64,
    pub index: usize,
}

#[derive(Default)]
struct CacheCell {
    point: Option<(BlockPos, f32)>,
    volume: Option<(DensityVolume, ScopedDensityBuffer)>,
}

pub struct SamplerContext {
    arena: Arc<dyn DensityBufferArena>,
    caches: Option<HashMap<CacheId, CacheCell>>,
    fields: HashMap<String, Sampler>,
    blender: Option<Arc<Blender>>,
}

impl Default for SamplerContext {
    fn default() -> Self {
        Self::new(Arc::new(GlobalDensityBufferArena), false)
    }
}

impl SamplerContext {
    pub fn new(arena: Arc<dyn DensityBufferArena>, enable_caches: bool) -> Self {
        Self {
            arena,
            caches: enable_caches.then(HashMap::new),
            fields: HashMap::new(),
            blender: None,
        }
    }

    pub fn set_field(&mut self, name: impl Into<String>, sampler: Sampler) {
        self.fields.insert(super::identifier(&name.into()), sampler);
        self.clear_caches();
    }

    pub fn blender(&self) -> Option<&Blender> {
        self.blender.as_deref()
    }

    pub fn set_blender(&mut self, blender: Arc<Blender>) {
        self.blender = Some(blender);
        self.clear_caches();
    }

    pub fn install_blending(&mut self, blender: Arc<Blender>, volume: DensityVolume) {
        let output = Arc::new(blender.output_buffer(volume));
        self.fields
            .insert(Blender::ALPHA_KEY.to_owned(), output.create_alpha_sampler());
        self.fields.insert(
            Blender::OFFSET_KEY.to_owned(),
            output.create_offset_sampler(),
        );
        self.set_blender(blender);
    }

    pub fn clear_caches(&mut self) {
        if let Some(caches) = &mut self.caches {
            caches.clear();
        }
    }

    pub fn field(&self, name: &str) -> Option<&Sampler> {
        self.fields.get(name)
    }

    pub fn acquire_buffer(&self, volume: DensityVolume) -> ScopedDensityBuffer {
        self.arena.acquire(volume.size())
    }
}

pub struct ContextBoundSampler {
    pub field: &'static str,
    pub fallback: Sampler,
}

impl DensitySampler for ContextBoundSampler {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        let inner = cx.field(self.field).unwrap_or(&self.fallback).clone();
        inner.sample_value(cx, pos)
    }

    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let inner = cx.field(self.field).unwrap_or(&self.fallback).clone();
        inner.sample_volume(cx, out, volume);
    }
}

pub struct CachingDensitySampler {
    pub id: CacheId,
    pub input: Sampler,
}

impl DensitySampler for CachingDensitySampler {
    fn sample_value(&self, cx: &mut SamplerContext, pos: BlockPos) -> f32 {
        if let Some(caches) = &cx.caches {
            if let Some(cell) = caches.get(&self.id) {
                if let Some((key, value)) = cell.point {
                    if key == pos && !value.is_nan() {
                        return value;
                    }
                }
                if let Some((volume, buffer)) = &cell.volume {
                    if let Some(index) = volume.index_of_block(pos) {
                        return buffer.get(index);
                    }
                }
            }
            let sampled = self.input.sample_value(cx, pos);
            cx.caches
                .as_mut()
                .unwrap()
                .entry(self.id)
                .or_default()
                .point = Some((pos, sampled));
            sampled
        } else {
            self.input.sample_value(cx, pos)
        }
    }

    fn sample_volume(
        &self,
        cx: &mut SamplerContext,
        out: &mut DensityBuffer,
        volume: DensityVolume,
    ) {
        let Some(caches) = &mut cx.caches else {
            self.input.sample_volume(cx, out, volume);
            return;
        };
        let cell = caches.entry(self.id).or_default();
        if let Some((cached_volume, buffer)) = &cell.volume {
            if *cached_volume == volume {
                out.copy_from(buffer);
                return;
            }
        }
        cell.volume = None;
        let mut buffer = cx.acquire_buffer(volume);
        self.input.sample_volume(cx, &mut buffer, volume);
        out.copy_from(&buffer);
        cx.caches
            .as_mut()
            .unwrap()
            .entry(self.id)
            .or_default()
            .volume = Some((volume, buffer));
    }
}
