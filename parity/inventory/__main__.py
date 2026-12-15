"""Pin Canvas build inputs and index each patch target for parity testing."""

import argparse
import csv
import hashlib
import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LOCK = HERE / "snapshot.json"
ASSEMBLED = HERE / "assembled.json"
JAVA_ROOTS = (
    "canvas-api/src/main/java", "canvas-server/src/main/java",
    "paper-api/src/main/java", "paper-api/src/generated/java",
    "paper-server/src/main/java", "paper-server/src/generated/java",
    "canvas-server/src/minecraft/java", "paper-server/src/log4jPlugins/java",
)
INPUTS = (
    "canvas-api", "canvas-server", "build-data", "build.gradle.kts",
    "settings.gradle.kts", "gradle.properties", "gradle", "gradlew", "gradlew.bat",
)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT).decode("utf-8")


def targets(path, data):
    # Weaver file patches omit "diff --git" and use underscores in hunk ranges.
    text = data.decode("utf-8")
    pairs = re.findall(r"^--- (a/[^\n]+|/dev/null)\n\+\+\+ (b/[^\n]+|/dev/null)$", text, re.M)
    names = [old[2:] if new == "/dev/null" else new[2:] for old, new in pairs]
    expected = len(re.findall("^diff --git ", text, re.M)) or 1
    if (len(names) != expected or len(names) != len(set(names))
            or ("/dev/null", "/dev/null") in pairs):
        raise ValueError(f"{path} has missing, duplicate or unsupported patch headers")
    return names


def group(path, target):
    if target.endswith(".gradle.kts") or not path.startswith(("canvas-server/", "canvas-api/")):
        return "build"
    if "src/main/resources/" in target:
        return "resources"
    if "/test/" in target or target.startswith("src/test/"):
        return "tests"
    if path.startswith("canvas-api/"):
        return "api"
    if "/threadedregions/" in target:
        return "regions"
    if "/spark/" in target:
        return "profiling"
    package_path = target.removeprefix("src/main/java/")
    if package_path.startswith("net/minecraft/"):
        package, _, subpath = package_path.removeprefix("net/minecraft/").partition("/")
        subpackage = subpath.partition("/")[0]
        if package == "server" and subpackage in ("commands", "network"):
            package = subpackage
        elif package == "world" and subpackage in ("entity", "level"):
            package += "/" + subpackage
        return "minecraft/" + ("core" if package.endswith(".java") else package)
    if package_path.startswith("ca/spottedleaf/"):
        return "moonrise/concurrency"
    if "/io/canvasmc/" in target or target.startswith("io/canvasmc/"):
        return "canvas"
    return "paper/craftbukkit"


def inventory():
    # Include new files before staging, but skip ignored Gradle outputs.
    paths = sorted(git("ls-files", "-z", "--cached", "--others", "--exclude-standard",
                       "--", *INPUTS).split("\0")[:-1])
    digest = hashlib.sha256()
    rows = {}
    patch_targets = 0
    for path in paths:
        data = (ROOT / path).read_bytes()
        digest.update(path.encode() + b"\0" + hashlib.sha256(data).digest())
        if path.endswith(".patch"):
            for name in targets(path, data):
                rows[f"{path}::{name}"] = group(path, name)
                patch_targets += 1
        else:
            rows[path] = group(path, path)
    props = dict(re.findall(r"^(mcVersion|apiVersion|paperRef)\s*=\s*(\S+)",
                            (ROOT / "gradle.properties").read_text(), re.M))
    if len(props) != 3:
        raise ValueError("Missing mcVersion, apiVersion or paperRef in gradle.properties")
    snapshot = {
        **props,
        "inputs_sha256": digest.hexdigest(),
        "files": len(paths),
        "patches": sum(p.endswith(".patch") for p in paths),
        "patch_targets": patch_targets,
        "java_files": sum(p.endswith(".java") for p in paths),
        "groups": dict(sorted(Counter(rows.values()).items())),
    }
    return snapshot, rows


def assembled_sources():
    sources = {}
    for root in JAVA_ROOTS:
        paths = sorted(p for p in (ROOT / root).rglob("*.java") if p.is_file())
        if not paths:
            raise ValueError(f"No Java files in {root}. Run ./gradlew applyAllPatches first.")
        for path in paths:
            sources[path.relative_to(ROOT).as_posix()] = root
    return sources


def evidence(rows):
    records = json.loads((HERE / "evidence.json").read_text(encoding="utf-8"))
    if not isinstance(records, list):
        raise ValueError("Expected a list of evidence records")
    for i, record in enumerate(records, 1):
        if (not isinstance(record, dict) or set(record) != {"source", "behavior", "test", "kind"}
                or not all(isinstance(v, str) and v.strip() for v in record.values())
                or record["kind"] not in ("unit", "integration", "differential")):
            raise ValueError(f"Invalid evidence record {i}")
        if record["source"] not in rows:
            raise ValueError(f"Unknown source in record {i}: {record['source']}")
        file, _, function = record["test"].partition("#")
        path = (ROOT / file).resolve()
        test = r"^\s*#\[test\]\s*(?:#\[[^\n]+\]\s*)*fn\s+" + re.escape(function) + r"\s*\("
        if (not path.is_relative_to(ROOT) or path.suffix != ".rs" or not function
                or not re.search(test, path.read_text(encoding="utf-8"), re.M)):
            raise ValueError(f"Unknown Rust test in record {i}: {record['test']}")
    return records


def coverage(sources, records):
    """Resolve ledger IDs to the assembled paths they actually identify."""
    ids = {r["source"] for r in records}
    direct = ids & sources.keys()
    aliases, ambiguous, unmapped = {}, {}, []
    for source in sorted(ids - direct):
        patch, _, target = source.partition("::")
        matches = []
        if patch.endswith(".patch") and target.endswith(".java"):
            # Match whole path components. A.java must never match NotA.java.
            matches = sorted(path for path in sources
                             if path == target or path.endswith("/" + target))
        if len(matches) == 1:
            aliases[source] = matches[0]
        elif matches:
            ambiguous[source] = matches
        else:
            unmapped.append(source)

    targets = set(aliases.values())
    linked = direct | targets
    counts = Counter(sources[path] for path in linked)

    def measure(numerator, denominator):
        return {"linked_files": numerator, "java_files": denominator,
                "percent": round(100 * numerator / denominator, 2)}

    return {
        "metric": "Assembled Java files referenced by at least one behavior record",
        "scope": ("Source-file reach only. Feature parity, test coverage and line coverage "
                  "require separate measures. Tests run separately."),
        "behavior_records": len(records),
        "source_ids": len(ids),
        "direct_paths": len(direct),
        "patch_ids": sum("::" in source for source in ids),
        "resolved_patch_ids": len(aliases),
        "distinct_patch_paths": len(targets),
        "overlap_with_direct": len(direct & targets),
        "unmapped_source_ids": len(unmapped),
        "ambiguous_source_ids": len(ambiguous),
        "overall": measure(len(linked), len(sources)),
        "roots": {root: measure(counts[root], size)
                  for root, size in Counter(sources.values()).items()},
        "patch_mappings": aliases,
        "unmapped": unmapped,
        "ambiguous": ambiguous,
    }


def print_coverage(report):
    print(f"Canvas {report['canvas']}, Minecraft {report['mcVersion']}, Paper {report['paperRef']}")
    print(report["metric"])
    for name, row in [("Overall", report["overall"]), *report["roots"].items()]:
        print(f"{row['linked_files']}/{row['java_files']} ({row['percent']:.2f}%)  {name}")
    print(f"{report['behavior_records']} behavior records, {report['source_ids']} distinct source IDs")
    print(f"{report['direct_paths']} direct paths, "
          f"{report['resolved_patch_ids']}/{report['patch_ids']} patch IDs resolved to "
          f"{report['distinct_patch_paths']} distinct paths, "
          f"{report['overlap_with_direct']} also linked directly")
    print(f"Excluded {report['unmapped_source_ids']} unmapped and "
          f"{report['ambiguous_source_ids']} ambiguous source IDs")
    for source in report["unmapped"]:
        print(f"  Unmapped  {source}")
    for source, paths in report["ambiguous"].items():
        print(f"  Ambiguous  {source}  ->  {', '.join(paths)}")
    print(report["scope"])


def implementation(args):
    """Report hand-mapped production work. No Java build or tests required."""
    path = HERE / "implementation.tsv"
    with path.open(encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    if args.refresh:
        # Preserve each reviewed mapping when adding new assembled sources.
        # Retired paths need a manual decision before their notes are lost.
        sources = assembled_sources()
        notes = {row["java"]: row for row in rows}
        if notes.keys() - sources.keys() or len(notes) != len(rows):
            raise ValueError("Resolve duplicate or retired Java paths in implementation.tsv first")
        rows = [notes.get(java, dict(java=java, state="unmapped", rust="", scope=""))
                for java in sources]
        with path.open("w", encoding="utf-8", newline="") as f:
            out = csv.DictWriter(f, ("java", "state", "rust", "scope"), delimiter="\t", lineterminator="\n")
            out.writeheader()
            out.writerows(rows)
    if args.find or args.state:
        term = (args.find or "").casefold()
        for row in rows:
            if (not args.state or row["state"] == args.state) and term in " ".join(row.values()).casefold():
                print(*row.values(), sep="\t")
        return
    counts = Counter(row["state"] for row in rows)
    print(f'{len(rows):,} source files in the implementation checklist')
    for state in ("ported", "partial", "bridge", "untouched", "unmapped"):
        print(f"{counts[state]:6,}  {state}")
    print("Unmapped files have not been classified. These counts do not measure feature parity.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list", help="print group and source ID as TSV").add_argument(
        "--assembled", action="store_true", help="list all Java paths after patching")
    commands.add_parser("check", help="check snapshot and evidence references")
    commands.add_parser("update", help="refresh snapshot at a local Canvas revision").add_argument("ref")
    commands.add_parser("assembled", help="check all Java paths after patching").add_argument(
        "--update", action="store_true", help="refresh the assembled snapshot")
    commands.add_parser("coverage", help="measure evidence reach by assembled Java file").add_argument(
        "--json", action="store_true", help="include the pin and patch mappings as JSON")
    work = commands.add_parser("implementation", help="browse the production porting checklist")
    work.add_argument("--find", metavar="TEXT", help="filter by Java or Rust path or scope")
    work.add_argument("--state", choices=("ported", "partial", "bridge", "untouched", "unmapped"))
    work.add_argument("--refresh", action="store_true", help="add newly assembled sources without changing annotations")
    args = parser.parse_args()
    if args.command == "implementation":
        return implementation(args)

    snapshot, rows = inventory()
    if args.command == "list":
        for source, area in (assembled_sources() if args.assembled else rows).items():
            print(area, source, sep="\t")
        return

    if args.command == "update":
        commit = git("rev-parse", "--verify", "--end-of-options", args.ref + "^{commit}").strip()
        if (git("diff", "--name-only", commit, "--", *INPUTS)
                or git("ls-files", "--others", "--exclude-standard", "--", *INPUTS)):
            raise ValueError(f"Local Canvas inputs differ from {commit}")
        LOCK.write_text(json.dumps({"canvas": commit, **snapshot}, indent=2) + "\n", encoding="utf-8")
        print("Updated Canvas inputs. Reapply patches and run python3 parity/inventory assembled --update.")
        return

    expected = json.loads(LOCK.read_text(encoding="utf-8"))
    if not isinstance(expected, dict):
        raise ValueError("Invalid snapshot")
    commit = expected.pop("canvas")
    if not isinstance(commit, str) or not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError("Invalid Canvas commit")
    if expected != snapshot:
        raise ValueError(f"Canvas inputs changed. Review git diff {commit} and new files before updating.")

    baseline = {"canvas": commit, "inputs_sha256": snapshot["inputs_sha256"]}
    if args.command in ("assembled", "coverage"):
        sources = assembled_sources()
        records = evidence(rows.keys() | sources.keys())
        # Generated source contents may differ across builds. Pin sorted paths only.
        assembled = {
            **baseline,
            "paths_sha256": hashlib.sha256("\0".join(sorted(sources)).encode()).hexdigest(),
            "roots": dict(Counter(sources.values())),
            "java_files": len(sources),
            "linked_sources": sorted({r["source"] for r in records} - rows.keys()),
        }
        if args.command == "assembled" and args.update:
            ASSEMBLED.write_text(json.dumps(assembled, indent=2) + "\n", encoding="utf-8")
        elif assembled != json.loads(ASSEMBLED.read_text(encoding="utf-8")):
            raise ValueError("Assembled Java paths or evidence changed. Review before using assembled --update.")
        if args.command == "coverage":
            report = {**baseline, "mcVersion": snapshot["mcVersion"], "paperRef": snapshot["paperRef"],
                      "paths_sha256": assembled["paths_sha256"], **coverage(sources, records)}
            if args.json:
                print(json.dumps(report, indent=2))
            else:
                print_coverage(report)
            return
        print(f"{len(sources)} assembled Java files in {len(JAVA_ROOTS)} roots")
    else:
        # Only the IDs used by evidence need to be available in an unpatched checkout.
        cached = json.loads(ASSEMBLED.read_text(encoding="utf-8"))
        if not isinstance(cached, dict) or any(cached.get(k) != v for k, v in baseline.items()):
            raise ValueError("Assembled snapshot belongs to a different baseline")
        records = evidence(rows.keys() | set(cached["linked_sources"]))
        if cached["linked_sources"] != sorted({r["source"] for r in records} - rows.keys()):
            raise ValueError("Stale evidence links. Review and run assembled --update.")

    print(f"Canvas {commit}, Minecraft {snapshot['mcVersion']}, Paper {snapshot['paperRef']}")
    print(f"{snapshot['files']} inputs, {snapshot['patches']} patches, "
          f"{snapshot['patch_targets']} patch targets, {snapshot['java_files']} Java files")
    print(f"{len(rows)} input source IDs, {len(records)} behavior records. Tests run separately.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"Inventory error: {error}")
