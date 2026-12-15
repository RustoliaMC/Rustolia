//! Color and oxidation families in registry order.

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum DyeColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];
    pub const fn name(self) -> &'static str {
        ColorCollection::NAMES.0[self as usize]
    }

    pub fn by_id(id: i32) -> Self {
        usize::try_from(id)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or(Self::White)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColorCollection<T>(pub [T; 16]);

impl ColorCollection<DyeColor> {
    pub const VALUES: Self = Self(DyeColor::ALL);
}

impl ColorCollection<&'static str> {
    pub const NAMES: Self = Self([
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ]);

    pub fn vanilla_block_ids(base: &str) -> ColorCollection<String> {
        Self::NAMES.map(|name| format!("minecraft:{name}_{base}"))
    }
}

impl<T> ColorCollection<T> {
    pub fn create(value: T) -> Self
    where
        T: Clone,
    {
        Self(std::array::from_fn(|_| value.clone()))
    }
    pub const fn pick(&self, color: DyeColor) -> &T {
        &self.0[color as usize]
    }
    pub const fn as_list(&self) -> &[T; 16] {
        &self.0
    }

    pub fn map<U>(self, mapper: impl FnMut(T) -> U) -> ColorCollection<U> {
        ColorCollection(self.0.map(mapper))
    }

    pub fn zip_map<U, R>(
        self,
        other: ColorCollection<U>,
        mut op: impl FnMut(T, U) -> R,
    ) -> ColorCollection<R> {
        let mut other = other.0.into_iter();
        self.map(|value| op(value, other.next().expect("equal color domains")))
    }

    pub fn zip_apply<U>(&self, other: &ColorCollection<U>, mut op: impl FnMut(&T, &U)) {
        for (left, right) in self.0.iter().zip(&other.0) {
            op(left, right);
        }
    }

    pub fn register_items<R>(
        self,
        mut register: impl FnMut(T, DyeColor) -> R,
    ) -> ColorCollection<R> {
        self.zip_map(ColorCollection::VALUES, |id, color| register(id, color))
    }

    pub fn register_block_items<B, R>(
        self,
        blocks: ColorCollection<B>,
        mut register: impl FnMut(T, B, DyeColor) -> R,
    ) -> ColorCollection<R> {
        self.zip_map(blocks, |id, block| (id, block))
            .register_items(|(id, block), color| register(id, block, color))
    }

    pub fn register_blocks<P, B, R>(
        self,
        mut properties: impl FnMut(DyeColor) -> P,
        mut factory: impl FnMut(DyeColor, P) -> B,
        mut register: impl FnMut(T, B) -> R,
    ) -> ColorCollection<R> {
        self.register_items(|id, color| register(id, factory(color, properties(color))))
    }
}

impl<T: AsRef<str>> ColorCollection<T> {
    pub fn prefix_with_color(self) -> ColorCollection<String> {
        ColorCollection::NAMES.zip_map(self, |color, id| format!("{color}_{}", id.as_ref()))
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum WeatherState {
    Unaffected,
    Exposed,
    Weathered,
    Oxidized,
}

impl WeatherState {
    pub const ALL: [Self; 4] = [
        Self::Unaffected,
        Self::Exposed,
        Self::Weathered,
        Self::Oxidized,
    ];
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Unaffected => "unaffected",
            Self::Exposed => "exposed",
            Self::Weathered => "weathered",
            Self::Oxidized => "oxidized",
        }
    }

    pub const fn by_id(id: i32) -> Self {
        match id {
            i32::MIN..=0 => Self::Unaffected,
            1 => Self::Exposed,
            2 => Self::Weathered,
            _ => Self::Oxidized,
        }
    }

    pub const fn next(self) -> Option<Self> {
        match self {
            Self::Unaffected => Some(Self::Exposed),
            Self::Exposed => Some(Self::Weathered),
            Self::Weathered => Some(Self::Oxidized),
            Self::Oxidized => None,
        }
    }
    pub const fn previous(self) -> Option<Self> {
        match self {
            Self::Unaffected => None,
            Self::Exposed => Some(Self::Unaffected),
            Self::Weathered => Some(Self::Exposed),
            Self::Oxidized => Some(Self::Weathered),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ByState<T>(pub [T; 4]);

impl<T> ByState<T> {
    pub const fn pick(&self, state: WeatherState) -> &T {
        &self.0[state as usize]
    }
    pub fn create(value: T) -> Self
    where
        T: Clone,
    {
        Self(std::array::from_fn(|_| value.clone()))
    }
    pub fn map<U>(self, mapper: impl FnMut(T) -> U) -> ByState<U> {
        ByState(self.0.map(mapper))
    }
    pub fn zip_map<U, R>(self, other: ByState<U>, mut op: impl FnMut(T, U) -> R) -> ByState<R> {
        let [a, b, c, d] = self.0;
        let [w, x, y, z] = other.0;
        ByState([op(a, w), op(b, x), op(c, y), op(d, z)])
    }

    pub fn progress_mapping(&self) -> impl Iterator<Item = (&T, &T)> {
        self.0.iter().zip(self.0.iter().skip(1))
    }

    pub fn zip_apply<U>(&self, other: &ByState<U>, mut op: impl FnMut(&T, &U)) {
        for (left, right) in self.0.iter().zip(&other.0) {
            op(left, right);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WeatheringCopperCollection<T> {
    pub weathering: ByState<T>,
    pub waxed: ByState<T>,
}

impl WeatheringCopperCollection<&'static str> {
    pub const PREFIXES: Self = Self {
        weathering: ByState(["", "exposed_", "weathered_", "oxidized_"]),
        waxed: ByState([
            "waxed_",
            "waxed_exposed_",
            "waxed_weathered_",
            "waxed_oxidized_",
        ]),
    };

    pub fn create_family<F>(
        mut weathering: impl FnMut(&'static str, WeatherState) -> F,
        mut waxed: impl FnMut(&'static str, WeatherState) -> F,
    ) -> WeatheringCopperCollection<F> {
        Self::PREFIXES.apply_each(
            |ids| ids.zip_map(WeatheringCopperCollection::STATES, &mut weathering),
            |ids| ids.zip_map(WeatheringCopperCollection::STATES, &mut waxed),
        )
    }
}

impl WeatheringCopperCollection<WeatherState> {
    pub const STATES: ByState<WeatherState> = ByState(WeatherState::ALL);
}

impl<T> WeatheringCopperCollection<T> {
    pub fn create(value: T) -> Self
    where
        T: Clone,
    {
        Self::same(ByState::create(value))
    }
    pub fn same(values: ByState<T>) -> Self
    where
        T: Clone,
    {
        Self {
            weathering: values.clone(),
            waxed: values,
        }
    }

    pub fn as_list(&self) -> [&T; 8] {
        let [a, b, c, d] = &self.weathering.0;
        let [e, f, g, h] = &self.waxed.0;
        [a, b, c, d, e, f, g, h]
    }

    pub fn map<U>(self, mut mapper: impl FnMut(T) -> U) -> WeatheringCopperCollection<U> {
        self.apply(|part| part.map(&mut mapper))
    }

    pub fn apply<U>(
        self,
        mut mapper: impl FnMut(ByState<T>) -> ByState<U>,
    ) -> WeatheringCopperCollection<U> {
        WeatheringCopperCollection {
            weathering: mapper(self.weathering),
            waxed: mapper(self.waxed),
        }
    }

    pub fn apply_each<U>(
        self,
        weathering: impl FnOnce(ByState<T>) -> ByState<U>,
        waxed: impl FnOnce(ByState<T>) -> ByState<U>,
    ) -> WeatheringCopperCollection<U> {
        WeatheringCopperCollection {
            weathering: weathering(self.weathering),
            waxed: waxed(self.waxed),
        }
    }

    pub fn zip_map<U, R>(
        self,
        other: WeatheringCopperCollection<U>,
        mut op: impl FnMut(T, U) -> R,
    ) -> WeatheringCopperCollection<R> {
        WeatheringCopperCollection {
            weathering: self.weathering.zip_map(other.weathering, &mut op),
            waxed: self.waxed.zip_map(other.waxed, op),
        }
    }

    pub fn zip_apply<U>(&self, other: &WeatheringCopperCollection<U>, mut op: impl FnMut(&T, &U)) {
        self.weathering.zip_apply(&other.weathering, &mut op);
        self.waxed.zip_apply(&other.waxed, op);
    }

    pub fn zip_unwaxed_waxed(&self, op: impl FnMut(&T, &T)) {
        self.weathering.zip_apply(&self.waxed, op);
    }

    pub fn register_blocks<P, B, R>(
        self,
        mut properties: impl FnMut(WeatherState) -> P,
        mut factory: impl FnMut(WeatherState, bool, P) -> B,
        mut register: impl FnMut(T, B) -> R,
    ) -> WeatheringCopperCollection<R> {
        let mut by_stage = |ids: ByState<T>, waxed| {
            ids.zip_map(WeatheringCopperCollection::STATES, |id, state| {
                register(id, factory(state, waxed, properties(state)))
            })
        };
        WeatheringCopperCollection {
            weathering: by_stage(self.weathering, false),
            waxed: by_stage(self.waxed, true),
        }
    }
}

impl<T: AsRef<str>> WeatheringCopperCollection<T> {
    pub fn prefix_with_state(self) -> WeatheringCopperCollection<String> {
        WeatheringCopperCollection::PREFIXES
            .zip_map(self, |prefix, id| format!("{prefix}{}", id.as_ref()))
    }
}

macro_rules! copper_families {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum CopperFamily { Block, $($variant),+ }
        impl CopperFamily {
            pub const ALL: &'static [Self] = &[Self::Block, $(Self::$variant),+];
            pub const fn ids(self) -> WeatheringCopperCollection<&'static str> {
                match self {
                    Self::Block => WeatheringCopperCollection {
                        weathering: ByState(["minecraft:copper_block", "minecraft:exposed_copper", "minecraft:weathered_copper", "minecraft:oxidized_copper"]),
                        waxed: ByState(["minecraft:waxed_copper_block", "minecraft:waxed_exposed_copper", "minecraft:waxed_weathered_copper", "minecraft:waxed_oxidized_copper"]),
                    },
                    $(Self::$variant => WeatheringCopperCollection {
                        weathering: ByState([concat!("minecraft:", $name), concat!("minecraft:exposed_", $name), concat!("minecraft:weathered_", $name), concat!("minecraft:oxidized_", $name)]),
                        waxed: ByState([concat!("minecraft:waxed_", $name), concat!("minecraft:waxed_exposed_", $name), concat!("minecraft:waxed_weathered_", $name), concat!("minecraft:waxed_oxidized_", $name)]),
                    }),+
                }
            }
        }
    };
}

copper_families! {
    Cut => "cut_copper",
    Chiseled => "chiseled_copper",
    Slab => "cut_copper_slab",
    Stairs => "cut_copper_stairs",
    Door => "copper_door",
    Trapdoor => "copper_trapdoor",
    Bars => "copper_bars",
    Grate => "copper_grate",
    Bulb => "copper_bulb",
    Lantern => "copper_lantern",
    Chest => "copper_chest",
    GolemStatue => "copper_golem_statue",
    LightningRod => "lightning_rod",
    Chain => "copper_chain",
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CopperVariant {
    pub family: CopperFamily,
    pub weather: WeatherState,
    pub waxed: bool,
}

impl CopperVariant {
    pub fn from_id(id: &str) -> Option<Self> {
        for &family in CopperFamily::ALL {
            let ids = family.ids();
            for weather in WeatherState::ALL {
                for (waxed, variants) in [(false, &ids.weathering), (true, &ids.waxed)] {
                    if *variants.pick(weather) == id {
                        return Some(Self {
                            family,
                            weather,
                            waxed,
                        });
                    }
                }
            }
        }
        None
    }

    pub fn id(self) -> &'static str {
        let ids = self.family.ids();
        if self.waxed {
            *ids.waxed.pick(self.weather)
        } else {
            *ids.weathering.pick(self.weather)
        }
    }

    pub fn next(self) -> Option<Self> {
        if self.waxed {
            return None;
        }
        Some(Self {
            weather: self.weather.next()?,
            ..self
        })
    }
    pub fn previous(self) -> Option<Self> {
        if self.waxed {
            return None;
        }
        Some(Self {
            weather: self.weather.previous()?,
            ..self
        })
    }
    pub const fn first(self) -> Self {
        if self.waxed {
            self
        } else {
            Self {
                weather: WeatherState::Unaffected,
                ..self
            }
        }
    }
    pub const fn with_wax(self, waxed: bool) -> Self {
        Self { waxed, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn parallel_color_orders_and_registration() {
        let ids = ColorCollection::vanilla_block_ids("stained_glass");
        assert_eq!(
            ids.pick(DyeColor::LightGray),
            "minecraft:light_gray_stained_glass"
        );
        assert_eq!(ids.as_list().iter().collect::<HashSet<_>>().len(), 16);
        let names = ColorCollection::create("pane").prefix_with_color();
        let items = names.register_block_items(ids, |item, block, color| (item, block, color));
        assert_eq!(
            items.pick(DyeColor::Black),
            &(
                "black_pane".into(),
                "minecraft:black_stained_glass".into(),
                DyeColor::Black
            )
        );
    }

    #[test]
    fn copper_variants_are_bijective_and_preserve_stage_when_waxed() {
        let mut known = HashSet::new();
        for &family in CopperFamily::ALL {
            for id in family.ids().as_list() {
                assert!(known.insert(*id));
                let variant = CopperVariant::from_id(id).unwrap();
                assert_eq!(variant.id(), *id);
                assert_eq!(
                    variant.with_wax(!variant.waxed).with_wax(variant.waxed),
                    variant
                );
                if let Some(next) = variant.next() {
                    assert_eq!(next.previous(), Some(variant));
                }
                if variant.waxed {
                    assert_eq!(variant.next(), None);
                }
            }
        }
        assert_eq!(known.len(), 120);
        assert_eq!(
            CopperVariant::from_id("minecraft:waxed_exposed_copper")
                .unwrap()
                .with_wax(false)
                .id(),
            "minecraft:exposed_copper"
        );
        assert_eq!(
            CopperVariant::from_id("minecraft:weathered_lightning_rod")
                .unwrap()
                .next()
                .unwrap()
                .id(),
            "minecraft:oxidized_lightning_rod"
        );
    }
}
