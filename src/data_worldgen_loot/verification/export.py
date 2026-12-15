import argparse
import json
import re
from collections import defaultdict, Counter
from pathlib import Path

parser = argparse.ArgumentParser(description="Export the Canvas 26.3 worldgen, loot, and advancement registries")
parser.add_argument("--trace", type=Path, required=True)
parser.add_argument("--java-data", type=Path, required=True, help="net/minecraft/data source directory")
parser.add_argument("--canvas-output", type=Path, required=True, help="output of net.minecraft.data.Main --server")
parser.add_argument("--inventory", type=Path, required=True)
parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parents[1] / "data")
args = parser.parse_args()
assets = args.output
assets.mkdir(parents=True, exist_ok=True)
java = args.java_data
biomes = {name.lower(): source for name, source in re.findall(r'Biomes\.(\w+), (\w+)\.', (java / 'worldgen/biome/BiomeData.java').read_text())}
rows = defaultdict(list)
required = []
groups = {}
dependencies = set()
checks = set()
for line in args.trace.read_text().splitlines():
    line = line.split('[STDOUT]: ')[-1]
    if line.startswith('REQUIRED\t'):
        required.append(line.split('\t')[1])
    if line.startswith('BIOME_DEFAULT\t'):
        _, group, data = line.split('\t', 2)
        assert group not in groups
        groups[group] = data
    if line.startswith('CHECK\t'):
        checks.add(line.removeprefix('CHECK\t'))
    if line.startswith('DEPENDENCY\t'):
        dependencies.add(line.removeprefix('DEPENDENCY\t'))
    if not line.startswith('ENTRY\t'):
        continue
    _, pack, registry, identifier, source = line.split('\t')
    namespace, name = identifier.split(':')
    data = args.canvas_output / 'data'
    if pack == 'TradeRebalance':
        data = data / 'minecraft/datapacks/trade_rebalance/data'
    registry_path = registry.removeprefix('minecraft:')
    path = data / namespace / registry_path / (name + '.json')
    body = json.loads(path.read_text())
    if source == 'worldgen.biome.BiomeData':
        source += ',worldgen.biome.' + biomes[name]
    if source == 'loot.LootTableProvider,loot.BlockLootSubProvider':
        source += ',loot.packs.VanillaBlockLoot'
    if source == 'loot.LootTableProvider,loot.EntityLootSubProvider':
        source += ',loot.packs.VanillaEntityLoot'
    if registry_path == 'loot_table':
        source += ',loot.packs.' + ('TradeRebalanceLootTableProvider' if pack == 'TradeRebalance' else 'VanillaLootTableProvider')
    if registry_path == 'advancement':
        source += ',advancements.packs.VanillaAdvancementProvider'
    rows[(pack, registry_path)].append((identifier, source.split(','), body))

assert checks == {"forward_holder", "missing_required_loot", "duplicate_advancement"}
assert len(required) == len(set(required)) == 153
assert len(groups) == 84
assert len(dependencies) == 781
assert sum(map(len, rows.values())) == 2646
assert set(required) <= {i for i, _, _ in rows['Vanilla', 'loot_table']}
for (pack, registry), records in rows.items():
    assert len(set(i for i,_,_ in records)) == len(records)
    root = args.canvas_output / 'data/minecraft'
    if pack == 'TradeRebalance':
        root = root / 'datapacks/trade_rebalance/data/minecraft'
    paths = {str(p.relative_to(root / registry).with_suffix('')) for p in (root / registry).rglob('*.json')}
    if registry == 'advancement':
        paths = {p for p in paths if not p.startswith('recipes/')}
    assert paths == {i.split(':')[1] for i,_,_ in records}, (registry, paths ^ {i.split(':')[1] for i,_,_ in records})
    filename = 'trade_rebalance_loot' if pack == 'TradeRebalance' else registry.split('/')[-1]
    if registry == 'loot_table':
        # EntityLootSubProvider emits secondary drops from a Java HashMap.
        records.sort(key=lambda record: record[0])
    with (assets / (filename + '.jsonl')).open('w') as out:
        for row in records:
            print(json.dumps(row, separators=(',', ':'), ensure_ascii=True), file=out)
(assets / 'required_loot.txt').write_text('\n'.join(required) + '\n')
(assets / 'biome_default_features.tsv').write_text(''.join(f'{group}\t{data}\n' for group, data in sorted(groups.items())))
(assets / 'worldgen_dependencies.tsv').write_text('\n'.join(sorted(dependencies)) + '\n')
scope = Counter()
with (assets / 'unmapped_sources.txt').open('w') as out:
    for line in args.inventory.read_text().splitlines():
        path, status, *_ = line.split('\t')
        prefix = 'canvas-server/src/minecraft/java/net/minecraft/data/'
        if path.startswith(tuple(prefix + domain+'/' for domain in ('loot', 'advancements', 'worldgen'))) and status == 'unmapped':
            relative = path.removeprefix(prefix)
            assert (java / relative).is_file()
            print(relative, file=out)
            scope[relative.split('/')[0]] += 1
assert scope == {'worldgen':45, 'loot':15, 'advancements':8}, scope
print(scope, sum(map(len, rows.values())), len(required))
