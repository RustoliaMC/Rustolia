use crate::advancements::{Advancements, VANILLA_ADVANCEMENTS};
use crate::anvil::{Anvils, VANILLA_ANVIL};
use crate::armor::{Armor, VANILLA_ARMOR};
use crate::assets_path::resolve;
use crate::brewing::{Brewing, VANILLA_BREWING};
use crate::consumption::{Consumables, VANILLA_CONSUMABLES};
use crate::crafting::{RecipeBook, VANILLA_RECIPES};
use crate::enchanting::{Enchanting, VANILLA_ENCHANTING};
use crate::fluids::{Fluids, VANILLA_FLUIDS};
use crate::furnace::{Furnaces, VANILLA_FURNACES};
use crate::grindstone::{Grindstones, VANILLA_GRINDSTONE};
use crate::loot::{LootTables, VANILLA_LOOT};
use crate::play::PlaySettings;
use crate::registry::RegistrySnapshot;
use crate::smithing::{Smithing, VANILLA_SMITHING};
use crate::stonecutter::{Stonecutters, VANILLA_STONECUTTER};
use crate::targeting::{Targeting, VANILLA_TARGETS};
use std::io;
use std::sync::Arc;

fn require(paths: &[&str]) -> io::Result<()> {
    let mut missing = Vec::new();
    for path in paths {
        if !resolve(path).try_exists()? {
            missing.push(*path);
        }
    }
    if !missing.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "Missing vanilla assets: {}. Run scripts/start-rustolia.sh to generate them.",
                missing.join(", ")
            ),
        ));
    }
    Ok(())
}

/// Load the pinned gameplay tables from the runtime snapshot search path.
/// Required mode rejects missing tables, except the optional map palette for older caches.
pub fn load(
    settings: &mut PlaySettings,
    registry: &RegistrySnapshot,
    required: bool,
) -> io::Result<()> {
    // Check the entire set before decoding any table in required mode.
    macro_rules! tables {
        ($($field:ident => $table:ident($path:ident $(, $arg:expr)?), $disabled:literal, $dump:literal;)+) => {
            if required {
                require(&[$($path),+])?;
            }
            $(
                if required || resolve($path).try_exists()? {
                    settings.$field = Some(Arc::new($table::load(resolve($path) $(, $arg)?)?));
                } else {
                    eprintln!("{} Generate {} with {}.", $disabled, $path, $dump);
                }
            )+
        };
    }

    tables! {
        loot => LootTables(VANILLA_LOOT),
            "Survival loot is disabled.", "rustoliaLootDump to enable it";
        advancements => Advancements(VANILLA_ADVANCEMENTS, registry),
            "Advancements are disabled.", "rustoliaAdvancementDump to enable them";
        recipes => RecipeBook(VANILLA_RECIPES, registry),
            "Crafting is disabled.", "rustoliaCraftingDump to enable it";
        consumables => Consumables(VANILLA_CONSUMABLES, registry),
            "Eating is disabled.", "rustoliaConsumptionDump to enable it";
        grindstones => Grindstones(VANILLA_GRINDSTONE, registry),
            "Grindstones are disabled.", "rustoliaGrindstoneDump to enable them";
        smithing => Smithing(VANILLA_SMITHING, registry),
            "Smithing is disabled.", "rustoliaSmithingDump to enable it";
        stonecutters => Stonecutters(VANILLA_STONECUTTER, registry),
            "Stonecutting is disabled.", "rustoliaStonecutterDump to enable it";
        anvils => Anvils(VANILLA_ANVIL, registry),
            "Anvils are disabled.", "rustoliaAnvilDump to enable them";
        enchanting => Enchanting(VANILLA_ENCHANTING, registry),
            "Enchanting is disabled.", "rustoliaEnchantingDump to enable it";
        brewing => Brewing(VANILLA_BREWING, registry),
            "Brewing is disabled.", "rustoliaBrewingDump to enable it";
        furnaces => Furnaces(VANILLA_FURNACES, registry),
            "Cooking is disabled.", "rustoliaFurnaceDump to enable it";
        fluids => Fluids(VANILLA_FLUIDS, registry),
            "Fluid updates are disabled.", "rustoliaFluidDump to enable them";
        targeting => Targeting(VANILLA_TARGETS, registry),
            "Bucket interactions are disabled.", "rustoliaTargetDump to enable them";
        armor => Armor(VANILLA_ARMOR, registry),
            "Armor mitigation is disabled.", "rustoliaArmorDump to enable it";
    }

    let trades = resolve(crate::trading::VANILLA_TRADES);
    if required || trades.try_exists()? {
        settings.trading = Some(Arc::new(crate::trading::Trading::read(&trades, registry)?));
    }

    // Caches exported before the map palette was introduced can still
    // serve existing colors without sampling live blocks.
    use crate::maps::colors::{Colors, VANILLA_MAP_COLORS};
    let colors = resolve(VANILLA_MAP_COLORS);
    if colors.try_exists()? {
        settings.map_colors = Some(Arc::new(Colors::load(colors, registry)?));
    }
    Ok(())
}
