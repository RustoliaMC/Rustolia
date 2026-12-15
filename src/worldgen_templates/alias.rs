//! Weighted pool aliases and per-structure positional lookup.

use std::{collections::HashMap, io};

use crate::{
    nbt::Tag,
    packs::ResourceId,
    phys::BlockPos,
    random::{LegacyRandomSource, PositionalRandomFactory, RandomSource},
    value_providers::{Weighted, WeightedList},
};

use super::{
    codec::*,
    pools::{
        Projection, StructurePoolElement, StructureTemplatePool, TemplatePoolHolder,
        WeightedPoolElement,
    },
};

#[derive(Clone, Debug, PartialEq)]
pub struct DirectPoolAlias {
    pub alias: ResourceId,
    pub target: ResourceId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RandomPoolAlias {
    pub alias: ResourceId,
    pub targets: WeightedList<ResourceId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RandomGroupPoolAlias {
    pub groups: WeightedList<Vec<PoolAliasBinding>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PoolAliasBinding {
    Direct(DirectPoolAlias),
    Random(RandomPoolAlias),
    RandomGroup(RandomGroupPoolAlias),
}

impl PoolAliasBinding {
    pub fn for_each_resolved<'a>(
        &'a self,
        random: &mut impl RandomSource,
        consume: &mut impl FnMut(&'a ResourceId, &'a ResourceId),
    ) {
        match self {
            Self::Direct(direct) => consume(&direct.alias, &direct.target),
            Self::Random(binding) => {
                consume(&binding.alias, binding.targets.get_random_or_throw(random))
            }
            Self::RandomGroup(binding) => {
                for entry in binding.groups.get_random_or_throw(random) {
                    entry.for_each_resolved(random, consume);
                }
            }
        }
    }

    pub fn all_targets(&self) -> impl Iterator<Item = &ResourceId> {
        let mut result = Vec::new();
        self.collect_targets(&mut result);
        result.into_iter()
    }

    fn collect_targets<'a>(&'a self, result: &mut Vec<&'a ResourceId>) {
        match self {
            Self::Direct(direct) => result.push(&direct.target),
            Self::Random(binding) => {
                result.extend(binding.targets.unwrap().iter().map(|entry| &entry.value))
            }
            Self::RandomGroup(binding) => {
                for entry in binding.groups.unwrap() {
                    for member in &entry.value {
                        member.collect_targets(result);
                    }
                }
            }
        }
    }
}

fn weighted<T>(tag: &Tag, decode: impl Fn(&Tag) -> io::Result<T>) -> io::Result<WeightedList<T>> {
    WeightedList::new(list(tag, |entry| {
        let map = object(entry)?;
        Weighted::new(decode(field(map, "data")?)?, int(field(map, "weight")?)?)
    })?)
}

fn weighted_tag<T>(
    values: &WeightedList<T>,
    encode: impl Fn(&T) -> io::Result<Tag>,
) -> io::Result<Tag> {
    list_tag(values.unwrap(), |entry| {
        Ok(record([
            ("data", encode(&entry.value)?),
            ("weight", Tag::Int(entry.weight)),
        ]))
    })
}

impl TemplateCodec for PoolAliasBinding {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        let alias = || id(field(map, "alias")?);
        Ok(match vanilla_dispatch(map, "type")?.as_str() {
            "direct" => Self::Direct(DirectPoolAlias {
                alias: alias()?,
                target: id(field(map, "target")?)?,
            }),
            "random" => Self::Random(RandomPoolAlias {
                alias: alias()?,
                targets: weighted(field(map, "targets")?, id)?,
            }),
            "random_group" => Self::RandomGroup(RandomGroupPoolAlias {
                groups: weighted(field(map, "groups")?, |tag| list(tag, Self::from_nbt))?,
            }),
            name => return Err(invalid(format!("unknown pool alias binding {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let map = match self {
            Self::Direct(binding) => {
                let mut map = tagged("type", "direct");
                map.insert("alias", id_tag(&binding.alias));
                map.insert("target", id_tag(&binding.target));
                map
            }
            Self::Random(binding) => {
                let mut map = tagged("type", "random");
                map.insert("alias", id_tag(&binding.alias));
                map.insert(
                    "targets",
                    weighted_tag(&binding.targets, |value| Ok(id_tag(value)))?,
                );
                map
            }
            Self::RandomGroup(binding) => {
                let mut map = tagged("type", "random_group");
                map.insert(
                    "groups",
                    weighted_tag(&binding.groups, |group| list_tag(group, Self::to_nbt))?,
                );
                map
            }
        };
        Ok(Tag::Compound(map))
    }
}

pub struct PoolAliasBindings;

impl PoolAliasBindings {
    pub const TYPES: [&'static str; 3] = ["random", "random_group", "direct"];

    pub fn register_targets_as_pools(
        bindings: &[PoolAliasBinding],
        empty_pool: &TemplatePoolHolder,
        mut register: impl FnMut(ResourceId, StructureTemplatePool) -> io::Result<()>,
    ) -> io::Result<()> {
        for target in bindings.iter().flat_map(PoolAliasBinding::all_targets) {
            let id = ResourceId::new("minecraft", target.path())?;
            let element = StructurePoolElement::single(id.clone(), Projection::Rigid);
            register(
                id,
                StructureTemplatePool {
                    fallback: empty_pool.clone(),
                    elements: vec![WeightedPoolElement::new(element, 1)?],
                },
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct PoolAliasLookup {
    mappings: HashMap<ResourceId, ResourceId>,
}

impl PoolAliasLookup {
    pub fn create(
        bindings: &[PoolAliasBinding],
        [x, y, z]: BlockPos,
        seed: i64,
    ) -> io::Result<Self> {
        let mut result = Self::default();
        if bindings.is_empty() {
            return Ok(result);
        }
        let mut random = LegacyRandomSource::new(seed).fork_positional().at(x, y, z);
        let mut duplicate = None;
        for binding in bindings {
            binding.for_each_resolved(&mut random, &mut |alias, target| {
                if result
                    .mappings
                    .insert(alias.clone(), target.clone())
                    .is_some()
                {
                    duplicate = Some(alias);
                }
            });
        }
        if let Some(alias) = duplicate {
            return Err(invalid(format!("duplicate pool alias {alias}")));
        }
        Ok(result)
    }

    pub fn lookup<'a>(&'a self, alias: &'a ResourceId) -> &'a ResourceId {
        self.mappings.get(alias).unwrap_or(alias)
    }
}
