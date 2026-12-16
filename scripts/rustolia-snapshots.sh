# Shared by the dedicated launcher and the JVM host entry points.
# Hex byte matching RegistrySnapshot format 10 (0x0a) in compatible_snapshot.
RUSTOLIA_REGISTRY_FORMAT=0a

# Inputs for play::assets::load and the registry it decodes against.
gameplay_snapshots() {
    "$1" vanilla.bin      registry/dump      Registry     "$RUSTOLIA_REGISTRY_FORMAT" RREG
    "$1" loot.json        loot/trace         Loot         3
    "$1" advancements.json registry/advancements Advancement 8
    "$1" villager-trades.tsv registry/trades       Trades       1
    "$1" crafting.json    crafting/trace     Crafting     1
    "$1" consumption.json consumption/trace  Consumption  2
    "$1" furnace.json     furnace/trace      Furnace      1
    "$1" fluids.bin       fluids/trace       Fluid        1 RFLD
    "$1" armor.json       armor/trace        Armor        2
    "$1" targets.bin      targeting/trace    Target       1 RTGT
    "$1" enchanting.json  enchanting/trace   Enchanting   1
    "$1" anvil.json       anvil/trace        Anvil        1
    "$1" grindstone.json  grindstone/trace   Grindstone   1
    "$1" smithing.json    smithing/trace     Smithing     1
    "$1" stonecutter.json stonecutter/trace  Stonecutter  1
    "$1" brewing.json     brewing/trace      Brewing      1
    "$1" place.bin        terrain/place      Place        1 RPLC
}

# Optional for older installations running without a JVM.
map_color_snapshot() {
    "$1" map_colors.bin registry/map_colors MapColors 1 RMCO
}

# Both launchers can open generated dimensions. Include the profiles for
# generate-structures=false as well as the default structures.
generation_snapshots() {
    "$1" climate.bin         climate/dump            Climate       2 RCLM
    "$1" terrain.bin         terrain/dump            Terrain       1 RTRN
    "$1" caverns.bin         terrain/caverns         Cavern        4 RVEG
    "$1" structures.bin      terrain/structures      Structure     2 RSTR
    "$1" monster_rooms.bin   terrain/monster_rooms   MonsterRoom  0c RVEG
    "$1" nether_features.bin terrain/nether_features NetherFeature 8 RVEG
    "$1" end_features.bin    terrain/end_features    EndFeature    9 RVEG
    "$1" cities.bin          terrain/cities          City          1 RCIT
    "$1" mansions.bin        terrain/mansions        Mansion       1 RMAN
    "$1" outposts.bin        terrain/outposts        Outpost       1 ROUT
    "$1" ancient_cities.bin   terrain/ancient_cities  AncientCity   1 RANC
    "$1" trail_ruins.bin      terrain/trail_ruins     TrailRuins    1 RTRU
    "$1" abandoned_camps.bin  terrain/abandoned_camps AbandonedCamps 1 RCMP
    "$1" fossils.bin         terrain/fossils         Fossil        1 RFOS
    "$1" fortresses.bin      terrain/fortresses      Fortress      1 RFRT
    "$1" bastions.bin        terrain/bastions        Bastion       1 RBST
    "$1" temples.bin         terrain/temples         Temple        1 RTMP
    "$1" templates.bin       terrain/templates       Template      2 RTPL
    "$1" ruins.bin           terrain/ruins           Ruin          1 RRUI
    "$1" villages.bin        terrain/villages        Village       1 RVIL
    "$1" trial_chambers.bin  terrain/trial_chambers  TrialChamber  1 RTRI
}

# The Java exporters publish files atomically. Check their pinned 26.3
# headers here and leave validation of the full contents to Rust.
compatible_snapshot() {
    local file=$1 format=$2 magic=${3:-} header
    [[ -f $file && -s $file ]] || return 1
    if [[ ${file##*/} == villager-trades.tsv ]]; then
        IFS= read -r header < "$file" && [[ $header == $'RustoliaVillagerTrades\t'"$format" ]] || return 1
        # Early snapshots predate all three wandering trader sets.
        local group
        for group in 1 2 3; do
            LC_ALL=C grep -q "^minecraft:wandering_trader"$'\t'"${group}"$'\t' "$file" || return 1
        done
    elif [[ -n $magic ]]; then
        # Four magic bytes, then big-endian format, protocol 777 and data version 5023.
        printf '%s\0\0\0%b\0\0\x03\x09\0\0\x13\x9f' "$magic" "\\x$format" |
            cmp -s - <(head -c 16 "$file")
    else
        header='{"format":'"$format"',"protocol":777,"data_version":5023,'
        [[ $(head -c "${#header}" "$file") == "$header" ]] || return 1
        # Earlier format-1 exports support manual crafting and cooking,
        # but may lack inventory criteria or station displays.
        if [[ ${file##*/} == crafting.json || ${file##*/} == furnace.json ]]; then
            LC_ALL=C grep -Fq '"unlock":{' "$file" || return 1
            [[ ${file##*/} != crafting.json ]] || LC_ALL=C grep -Fq '"station_displays":[' "$file"
        fi
    fi
}
