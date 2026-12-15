//! DyeRecipe and DyedItemColor.applyDyes in the pinned server.
use super::{Ingredient, Input};
use crate::nbt::Tag;
use crate::player_data::Item;

pub(crate) const COMPONENT: &str = "minecraft:dyed_color";

// Items.DYE attaches a DyeColor to each vanilla dye. These are the
// textureDiffuseColor values, with the alpha channel discarded.
fn texture_color(id: &str) -> Option<i32> {
    Some(match id {
        "minecraft:white_dye" => 0xf9fffe,
        "minecraft:orange_dye" => 0xf9801d,
        "minecraft:magenta_dye" => 0xc74ebd,
        "minecraft:light_blue_dye" => 0x3ab3da,
        "minecraft:yellow_dye" => 0xfed83d,
        "minecraft:lime_dye" => 0x80c71f,
        "minecraft:pink_dye" => 0xf38baa,
        "minecraft:gray_dye" => 0x474f52,
        "minecraft:light_gray_dye" => 0x9d9d97,
        "minecraft:cyan_dye" => 0x169c9c,
        "minecraft:purple_dye" => 0x8932b8,
        "minecraft:blue_dye" => 0x3c44aa,
        "minecraft:brown_dye" => 0x835432,
        "minecraft:green_dye" => 0x5e7c16,
        "minecraft:red_dye" => 0xb02e26,
        "minecraft:black_dye" => 0x1d1d21,
        _ => return None,
    })
}

#[derive(Default)]
struct Mix {
    sums: [i32; 3],
    intensity: i32,
    count: i32,
}

impl Mix {
    fn add(&mut self, color: i32) {
        let [_, r, g, b] = color.to_be_bytes().map(i32::from);
        self.intensity += r.max(g).max(b);
        for (sum, channel) in self.sums.iter_mut().zip([r, g, b]) {
            *sum += channel;
        }
        self.count += 1;
    }

    fn rgb(self) -> i32 {
        // Java truncates the channel averages before scaling by the
        // average intensity, and rounds each float operation separately.
        let [r, g, b] = self.sums.map(|sum| sum / self.count);
        let average = self.intensity as f32 / self.count as f32;
        let peak = r.max(g).max(b) as f32;
        let scale = |c: i32| (c as f32 * average / peak) as u8;
        i32::from_be_bytes([0, scale(r), scale(g), scale(b)])
    }
}

/// SetRandomDyesFunction uses the same texture colors and brightness
/// correction as DyeRecipe. Repeated colors contribute repeatedly.
pub(crate) fn mixed_dyes(colors: impl IntoIterator<Item = &'static str>) -> Option<i32> {
    let mut mix = Mix::default();
    for color in colors {
        mix.add(texture_color(&format!("minecraft:{color}_dye"))?);
    }
    (mix.count > 0).then(|| mix.rgb())
}

pub(super) fn assemble(
    input: &Input<'_>,
    target: &Ingredient,
    dye: &Ingredient,
    result: &Item,
) -> Option<Item> {
    let mut base = None;
    let mut mix = Mix::default();
    for (id, stack) in input.occupied() {
        if target.test(id) {
            if base.replace(stack).is_some() {
                return None;
            }
        } else if dye.test(id) {
            mix.add(texture_color(&stack.id)?);
        } else {
            return None;
        }
    }
    // At least two occupied slots and exactly one target imply a dye.
    let mut output = base?.clone();
    if let Some(Tag::Int(color)) = output.components().get(COMPONENT) {
        mix.add(*color);
    }
    output.id.clone_from(&result.id);
    output.count = result.count;
    output.set_dyed_color(mix.rgb());
    Some(output)
}
