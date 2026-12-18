#!/usr/bin/env bash
# Run at the repo root or from any directory. --java rebuilds the ignored Java trees.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -gt 1 || ( $# -eq 1 && "$1" != --java ) ]]; then
    echo "Usage: $0 [--java]" >&2
    exit 2
fi
if ! command -v cargo >/dev/null && [[ -f "$HOME/.cargo/env" ]]; then
    source "$HOME/.cargo/env"
fi

python3 parity/inventory check
python3 parity/inventory/test_inventory.py
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
if command -v rustup >/dev/null && rustup target list --installed | grep -Fxq wasm32-wasip2; then
    cargo build --locked -p hello-folia --target wasm32-wasip2 --no-default-features --features wasm
fi
cargo run --locked --quiet -- demo
cargo run --locked --quiet -- runtime 14

if [[ "${1:-}" == --java ]]; then
    if [[ -n "${JAVA_HOME:-}" ]]; then export PATH="$JAVA_HOME/bin:$PATH"; fi
    ./gradlew applyAllPatches
    python3 parity/inventory assembled
    # Generate and verify the locally exported vanilla data before play tests.
    cargo test --locked --test registry_parity -- --ignored
    ./gradlew --quiet --no-configuration-cache -I parity/registry/map_colors.gradle :canvas-server:rustoliaMapColorsDump
    cargo test --locked --test loot_parity --test crafting_parity --test consumption_parity --test furnace_parity --test fluids_parity --test armor_parity --test enchanting_parity --test anvil_parity --test grindstone_parity --test smithing_parity --test stonecutter_parity --test brewing_parity --test targeting_parity -- --ignored
    cargo test --locked --test climate_parity --test terrain_parity --test terrain_ores_parity --test terrain_structures_parity -- --ignored
    cargo test --locked --workspace -- --ignored \
        --skip canvas_consume_eligibility_timing_nutrition_remainders_and_hand_flags \
        --skip canvas_ordered_recipe_manager_assembly_and_remainders \
        --skip canvas_damage_modifiers_equipment_wear_and_attribute_packets \
        --skip canvas_grindstone_disenchantment_repair_and_experience \
        --skip canvas_smithing_transform_trim_and_menu \
        --skip canvas_stonecutter_recipes_selection_and_takes \
        --skip canvas_brewing_recipes_ticks_and_menu \
        --skip canvas_anvil_inputs_repairs_renames_and_takes \
        --skip canvas_enchanting_selection_bookshelves_menu_and_costs \
        --skip structure_candidates_match_canvas \
        --skip canvas_liquid_ticks_flow_vectors_and_spread_orders \
        --skip canvas_outline_and_source_rays_match_loaded_block_getter \
        --skip canvas_server_tick_nbt_and_menu_clicks \
        --skip ore_placements_match_canvas_across_chunk_boundaries \
        --skip monster_rooms_match_canvas_across_chunk_boundaries \
        --skip player_harvest_matches_loaded_vanilla_tables \
        --skip vanilla_runtime_ids_and_configuration_packets \
        --skip vanilla_overworld_and_nether_climate_indexes_match_canvas \
        --skip scalar_and_full_chunk_densities_match_canvas
    parity/jvm/test.sh
fi
