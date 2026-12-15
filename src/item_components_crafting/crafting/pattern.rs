use super::super::{CodecError, ItemStack, ItemTemplate};
use super::{Ingredient, PlacementInfo, RecipeContext, RecipeInput, optional_matches};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

fn dimensions(width: usize, height: usize, length: usize) -> bool {
    (1..=3).contains(&width) && (1..=3).contains(&height) && width * height == length
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftingInput {
    width: usize,
    height: usize,
    items: Vec<ItemStack>,
}
impl CraftingInput {
    /// Constructs a crafting grid and removes empty rows and columns from its edges.
    pub fn new(width: usize, height: usize, items: Vec<ItemStack>) -> Result<Self, CodecError> {
        Self::positioned(width, height, items).map(|(input, _)| input)
    }

    pub fn positioned(
        width: usize,
        height: usize,
        items: Vec<ItemStack>,
    ) -> Result<(Self, (usize, usize)), CodecError> {
        if width == 0 && height == 0 && items.is_empty() {
            return Ok((Self::default(), (0, 0)));
        }
        if !dimensions(width, height, items.len()) {
            return Err(CodecError("invalid crafting grid dimensions"));
        }
        let mut bounds = None;
        for (index, value) in items.iter().enumerate() {
            if value.as_ref().is_some_and(|item| !item.is_empty()) {
                let (x, y) = (index % width, index / width);
                let (left, top, right, bottom) = bounds.unwrap_or((x, y, x, y));
                bounds = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
            }
        }
        let Some((left, top, right, bottom)) = bounds else {
            return Ok((Self::default(), (0, 0)));
        };
        let items = items
            .chunks_exact(width)
            .skip(top)
            .take(bottom - top + 1)
            .flat_map(|row| row[left..=right].iter())
            .map(|stack| stack.as_ref().filter(|item| !item.is_empty()).cloned())
            .collect();
        Ok((
            Self {
                width: right - left + 1,
                height: bottom - top + 1,
                items,
            },
            (left, top),
        ))
    }

    pub fn ingredient_count(&self) -> usize {
        self.items.iter().flatten().count()
    }
    pub fn items(&self) -> &[ItemStack] {
        &self.items
    }
    pub fn get(&self, x: usize, y: usize) -> Option<&ItemTemplate> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.get_item(y * self.width + x)
    }
}
impl RecipeInput for CraftingInput {
    fn get_item(&self, index: usize) -> Option<&ItemTemplate> {
        self.items.get(index).and_then(Option::as_ref)
    }
    fn size(&self) -> usize {
        self.items.len()
    }
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapedRecipePatternData {
    #[serde(deserialize_with = "pattern_key")]
    pub key: BTreeMap<char, Ingredient>,
    pub pattern: Vec<String>,
}

fn pattern_key<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<char, Ingredient>, D::Error> {
    struct Key;
    impl<'de> serde::de::Visitor<'de> for Key {
        type Value = BTreeMap<char, Ingredient>;
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("the symbol keys for a shaped recipe")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut source: A,
        ) -> Result<Self::Value, A::Error> {
            let mut keys = BTreeMap::new();
            while let Some((symbol, ingredient)) = source.next_entry::<char, Ingredient>()? {
                if keys.len() >= 9 || keys.insert(symbol, ingredient).is_some() {
                    return Err(serde::de::Error::custom(
                        "duplicate or excess shaped recipe key",
                    ));
                }
            }
            Ok(keys)
        }
    }
    input.deserialize_map(Key)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapedRecipePattern {
    width: usize,
    height: usize,
    ingredients: Vec<Option<Ingredient>>,
    data: Option<ShapedRecipePatternData>,
    ingredient_count: usize,
    symmetrical: bool,
}

impl ShapedRecipePattern {
    pub const MAX_SIZE: usize = 3;
    pub const EMPTY_SLOT: char = ' ';
    pub fn shrink(pattern: &[String]) -> Result<Vec<String>, CodecError> {
        if pattern.len() > Self::MAX_SIZE {
            return Err(CodecError("shaped recipe has too many rows"));
        }
        let rows: Vec<Vec<char>> = pattern
            .iter()
            .map(|row| row.chars().take(Self::MAX_SIZE + 1).collect())
            .collect();
        let Some(first) = rows.first() else {
            return Err(CodecError("empty shaped pattern"));
        };
        let width = first.len();
        if width > Self::MAX_SIZE
            || rows
                .iter()
                .any(|row| row.len() != width || row.iter().any(|symbol| symbol.len_utf16() != 1))
        {
            return Err(CodecError(
                "shaped pattern must be rectangular and at most 3 by 3",
            ));
        }

        let nonempty = |row: &Vec<char>| row.iter().any(|&cell| cell != Self::EMPTY_SLOT);
        let Some(top) = rows.iter().position(nonempty) else {
            return Ok(Vec::new());
        };
        let bottom = rows.iter().rposition(nonempty).unwrap_or(top);
        let mut left = width;
        let mut right = 0;
        for row in &rows[top..=bottom] {
            if let Some(first) = row.iter().position(|&cell| cell != Self::EMPTY_SLOT) {
                left = left.min(first);
            }
            if let Some(last) = row.iter().rposition(|&cell| cell != Self::EMPTY_SLOT) {
                right = right.max(last);
            }
        }
        Ok(rows[top..=bottom]
            .iter()
            .map(|row| row[left..=right].iter().collect())
            .collect())
    }

    pub fn unpack(data: ShapedRecipePatternData) -> Result<Self, CodecError> {
        if data
            .key
            .keys()
            .any(|&key| key == Self::EMPTY_SLOT || key.len_utf16() != 1)
        {
            return Err(CodecError("invalid shaped recipe key symbol"));
        }
        let pattern = Self::shrink(&data.pattern)?;
        let width = pattern
            .first()
            .ok_or(CodecError("shaped recipe must include an ingredient"))?
            .chars()
            .count();
        let mut used = BTreeSet::new();
        let ingredients = pattern
            .iter()
            .flat_map(|row| row.chars())
            .map(|symbol| {
                if symbol == Self::EMPTY_SLOT {
                    return Ok(None);
                }
                used.insert(symbol);
                data.key
                    .get(&symbol)
                    .cloned()
                    .map(Some)
                    .ok_or(CodecError("undefined shaped recipe symbol"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if used.len() != data.key.len() {
            return Err(CodecError("unused shaped recipe key"));
        }
        let mut result = Self::from_network(width, pattern.len(), ingredients)?;
        result.data = Some(data);
        Ok(result)
    }

    pub fn from_network(
        width: usize,
        height: usize,
        ingredients: Vec<Option<Ingredient>>,
    ) -> Result<Self, CodecError> {
        if !dimensions(width, height, ingredients.len()) {
            return Err(CodecError("invalid shaped recipe dimensions"));
        }
        let ingredient_count = ingredients.iter().flatten().count();
        let symmetrical = ingredients
            .chunks_exact(width)
            .all(|row| row.iter().eq(row.iter().rev()));
        Ok(Self {
            width,
            height,
            ingredients,
            data: None,
            ingredient_count,
            symmetrical,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn symmetrical(&self) -> bool {
        self.symmetrical
    }
    pub fn ingredients(&self) -> &[Option<Ingredient>] {
        &self.ingredients
    }
    pub fn placement_info(&self, context: &dyn RecipeContext) -> PlacementInfo {
        PlacementInfo::create_from_optionals(self.ingredients.iter().cloned(), context)
    }

    pub fn matches(&self, input: &dyn RecipeInput, context: &dyn RecipeContext) -> bool {
        if input.dimensions() != (self.width, self.height)
            || input.size() != self.ingredients.len()
            || (0..input.size())
                .filter(|&i| input.get_item(i).is_some())
                .count()
                != self.ingredient_count
        {
            return false;
        }
        let matches = |mirror| {
            self.ingredients
                .chunks_exact(self.width)
                .enumerate()
                .all(|(y, row)| {
                    row.iter().enumerate().all(|(x, expected)| {
                        let col = if mirror { self.width - x - 1 } else { x };
                        optional_matches(
                            expected.as_ref(),
                            input.get_item(y * self.width + col),
                            context,
                        )
                    })
                })
        };
        (!self.symmetrical && matches(true)) || matches(false)
    }
}
impl Serialize for ShapedRecipePattern {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        self.data
            .as_ref()
            .ok_or_else(|| serde::ser::Error::custom("cannot encode unpacked recipe"))?
            .serialize(out)
    }
}
impl<'de> Deserialize<'de> for ShapedRecipePattern {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Self::unpack(ShapedRecipePatternData::deserialize(input)?).map_err(serde::de::Error::custom)
    }
}
