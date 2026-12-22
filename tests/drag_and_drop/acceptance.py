"""Build test plugins, then drive the packaged console from isolated server directories."""

from concurrent.futures import ThreadPoolExecutor
import gzip
import os
from pathlib import Path
import re
import shutil
import signal
import struct
import subprocess
import sys
import time
import zipfile
import zlib

CURRENT = 5023
LEGACY = 99
REGION = Path("region/r.4.4.mca")
START_TIMEOUT = 180
COMMAND_TIMEOUT = 30
PLUGIN_ERROR = re.compile(
    r"RUSTOLIA FAILED|SEVERE:|generated an exception|\[.*?/ERROR\]|AssertionError|Command failed:"
)


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def nbt_field(kind, name, value):
    key = name.encode()
    return bytes([kind]) + struct.pack(">H", len(key)) + key + value


def nbt_int(name, value):
    return nbt_field(3, name, struct.pack(">i", value))


def nbt_string(name, value):
    raw = value.encode()
    return nbt_field(8, name, struct.pack(">H", len(raw)) + raw)


def compound(name, *fields):
    return nbt_field(10, name, b"".join(fields) + b"\0")


def write_world(world, version):
    """Write Java level metadata and an occupied Anvil region away from spawn."""
    legacy = version == LEGACY
    release = "1.8.9" if legacy else "26.3"
    metadata = compound("", compound(
        "Data",
        nbt_int("version", 19133),
        nbt_int("DataVersion", version),
        compound("Version", nbt_int("Id", version), nbt_string("Name", release),
                 nbt_string("Series", "main")),
        nbt_string("LevelName", "Drag and drop acceptance"),
        nbt_field(4, "RandomSeed", struct.pack(">q", 123)),
        nbt_string("generatorName", "default"),
        nbt_int("generatorVersion", 1),
        nbt_int("SpawnY", 80),
    ))
    (world / "level.dat").write_bytes(gzip.compress(metadata, mtime=0))
    write_region(world, version)


def write_region(world, version, x=128, z=128, *, min_section=-4):
    coordinates = (nbt_int("xPos", x), nbt_int("zPos", z))
    if version == LEGACY:
        fields = (compound("Level", *coordinates, nbt_field(9, "Sections", b"\x0a" + bytes(4))),)
    else:
        fields = (*coordinates, nbt_int("yPos", min_section), nbt_string("Status", "minecraft:full"),
                  nbt_field(9, "sections", b"\x0a" + bytes(4)))
    raw = compound("", nbt_int("DataVersion", version), *fields)
    chunk = b"\x02" + zlib.compress(raw)
    # A region header has 1024 locations and timestamps. The only occupied
    # chunk is one sector at offset 2, immediately after those two tables.
    index = 4 * ((x % 32) + 32 * (z % 32))
    header = bytearray(8192)
    header[index:index + 4] = b"\x00\x00\x02\x01"
    struct.pack_into(">I", header, 4096 + index, 42)
    path = world / "region" / f"r.{x // 32}.{z // 32}.mca"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(header + (struct.pack(">I", len(chunk)) + chunk).ljust(4096, b"\0"))


def write_entities(world):
    """Write a 26.3 entities/r.0.0.mca chunk with custom-NBT mobs, non-mobs, passengers and unknown IDs."""
    def int_array(name, values):
        return nbt_field(11, name, struct.pack(">i", len(values)) + b"".join(struct.pack(">i", v) for v in values))

    def double_list(name, values):
        return nbt_field(9, name, b"\x06" + struct.pack(">i", len(values)) + b"".join(struct.pack(">d", v) for v in values))

    def float_list(name, values):
        return nbt_field(9, name, b"\x05" + struct.pack(">i", len(values)) + b"".join(struct.pack(">f", v) for v in values))

    def entity_body(name, uid, x, *extra):
        return (
            nbt_string("id", name)
            + int_array("UUID", uid)
            + double_list("Pos", [x, 64.0, 8.5])
            + double_list("Motion", [0.0, 0.0, 0.0])
            + float_list("Rotation", [0.0, 0.0])
            + nbt_field(1, "OnGround", b"\x01")
            + b"".join(extra)
            + b"\0"
        )

    villager = entity_body(
        "minecraft:villager",
        [1, 0, 0, 1],
        2.5,
        nbt_field(5, "Health", struct.pack(">f", 20.0)),
        nbt_field(2, "HurtTime", struct.pack(">h", 0)),
        nbt_field(1, "PersistenceRequired", b"\x01"),
        compound("CustomCompound", nbt_int("Score", 42)),
    )
    passenger = entity_body(
        "minecraft:cow",
        [2, 0, 0, 2],
        6.5,
        nbt_field(5, "Health", struct.pack(">f", 10.0)),
        nbt_field(2, "HurtTime", struct.pack(">h", 0)),
        nbt_field(1, "PersistenceRequired", b"\x01"),
        nbt_string("CustomRider", "cow-ok"),
    )
    boat = entity_body(
        "minecraft:oak_boat",
        [3, 0, 0, 3],
        6.5,
        nbt_string("CustomVehicle", "boat-ok"),
        nbt_field(9, "Passengers", b"\x0a" + struct.pack(">i", 1) + passenger),
    )
    stand = entity_body(
        "minecraft:armor_stand",
        [4, 0, 0, 4],
        10.5,
        nbt_field(1, "ShowArms", b"\x01"),
        nbt_field(5, "Health", struct.pack(">f", 20.0)),
        nbt_string("CustomStand", "stand-ok"),
    )
    unknown = entity_body(
        "somemod:unknown",
        [5, 0, 0, 5],
        14.5,
        nbt_string("SomeModData", "keep-me"),
    )
    raw = compound(
        "",
        nbt_int("DataVersion", CURRENT),
        int_array("Position", [0, 0]),
        nbt_field(9, "Entities", b"\x0a" + struct.pack(">i", 4) + villager + boat + stand + unknown),
    )
    chunk = b"\x02" + zlib.compress(raw)
    header = bytearray(8192)
    header[0:4] = b"\x00\x00\x02\x01"
    struct.pack_into(">I", header, 4096, 42)
    path = world / "entities" / "r.0.0.mca"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(header + (struct.pack(">I", len(chunk)) + chunk).ljust(4096, b"\0"))


def write_zip_datapack(world):
    """Write a standard MC 26.3 .zip datapack covering registries, tags, recipes, functions and worldgen."""
    packs = world / "datapacks"
    packs.mkdir(parents=True, exist_ok=True)
    files = {
        "pack.mcmeta": '{"pack":{"description":"Acceptance","min_format":[121,0],"max_format":[121,1]}}',
        "data/demo/painting_variant/custom.json": '{"asset_id":"demo:custom","width":2,"height":2}',
        "data/demo/jukebox_song/custom.json": (
            '{"sound_event":"minecraft:music_disc.cat","description":{"text":"Custom"},'
            '"length_in_seconds":40,"comparator_output":4}'
        ),
        "data/demo/tags/item/custom.json": '{"values":["minecraft:stone"]}',
        "data/demo/recipe/custom.json": (
            '{"type":"minecraft:crafting_shaped","pattern":["a"],'
            '"key":{"a":"#demo:custom"},"result":{"id":"minecraft:dirt","count":1}}'
        ),
        "data/demo/worldgen/density_function/flat_sky.json": '{"type":"minecraft:constant","value":0.5}',
        "data/demo/dimension_type/sky.json": (
            '{"min_y":0,"height":256,"logical_height":256,"coordinate_scale":1.0,'
            '"has_skylight":true,"has_ceiling":false,"ultrawarm":false,"natural":true,'
            '"ambient_light":0.0,"infiniburn":"#minecraft:infiniburn_overworld",'
            '"monster_spawn_block_light_limit":0,"monster_spawn_light_level":0}'
        ),
        "data/demo/dimension/sky_islands.json": (
            '{"type":"demo:sky","generator":{"type":"minecraft:flat","settings":'
            '{"biome":"minecraft:plains","layers":[{"block":"minecraft:stone","height":4}]}}}'
        ),
        "data/minecraft/tags/function/load.json": '{"values":["demo:load"]}',
        "data/demo/function/load.mcfunction": "data merge storage demo:state {loaded:1b}\n",
        "data/demo/function/ping.mcfunction": "data merge storage demo:state {ping:42}\n",
    }
    with zipfile.ZipFile(packs / "acceptance.zip", "w", zipfile.ZIP_DEFLATED) as archive:
        for name, body in files.items():
            archive.writestr(name, body)


def assert_version(raw, version, label):
    # Match the typed NBT field name and value in this controlled fixture.
    require(nbt_int("DataVersion", version) in raw, f"{label} is missing DataVersion {version}")


def assert_upgraded(world, backup, original):
    for path, contents in original.items():
        require((backup / path).read_bytes() == contents, f"backup changed {path}")
    assert_version(gzip.decompress((world / "level.dat").read_bytes()), CURRENT, "level.dat")
    region = (world / "dimensions/minecraft/overworld" / REGION).read_bytes()
    offset = int.from_bytes(region[:3], "big") * 4096
    require(offset >= 8192, "upgraded region lost its occupied chunk")
    length = struct.unpack_from(">I", region, offset)[0]
    compression = region[offset + 4]
    payload = region[offset + 5:offset + 4 + length]
    codecs = {1: gzip.decompress, 2: zlib.decompress, 3: bytes}
    require(compression in codecs, f"unexpected Anvil compression {compression}")
    assert_version(codecs[compression](payload), CURRENT, "legacy region chunk")


def build_plugins(work, root, java_home):
    fixture = root / "parity/plugins/fixture"
    sources = work / "sources"
    sources.mkdir()
    # Foundation's parity tests use a synthetic world called fixture.
    foundation = sources / "Foundation.java"
    original = (fixture / foundation.name).read_text()
    updated = original.replace('Bukkit.getWorld("fixture")',
                               'Bukkit.getWorld(org.bukkit.NamespacedKey.minecraft("overworld"))')
    require(updated != original, "expected a parity world lookup in Foundation")
    foundation.write_text(updated)
    classes = work / "classes"
    host = work / "bundle/plugin-host"
    # Compile the plugins against Canvas API and its dependencies only.
    api_jars = ("canvas-api-", "adventure-", "slf4j-api-", "annotations-", "bungeecord-chat-", "guava-")
    classpath = os.pathsep.join(
        str(host / entry) for entry in (host / "classpath.txt").read_text().splitlines()
        if Path(entry).name.startswith(api_jars)
    )
    subprocess.run([
        java_home / "bin/javac", "--release", "25", "-proc:none", "-classpath", classpath,
        "-d", classes, foundation,
        *(fixture / f"{name}.java" for name in ("PaperWorkflowPlugin", "ServiceBase", "ServiceClient")),
        root / "tests/drag_and_drop/LibraryProbe.java",
        root / "tests/drag_and_drop/SchedulingProbe.java",
        root / "tests/drag_and_drop/WorkflowBootstrap.java",
    ], check=True)
    plugins = work / "plugin-fixtures"
    plugins.mkdir()
    for jar_name, descriptor, types in (
        ("foundation", "plugin.yml", ("Foundation",)),
        ("folia", "plugin.yml", ("SchedulingProbe",)),
        ("paper-workflow", "paper-plugin.yml", ("PaperWorkflowPlugin", "WorkflowBootstrap")),
        ("servicebase", "plugin.yml", ("ServiceBase",)),
        ("serviceclient", "plugin.yml", ("ServiceClient",)),
    ):
        yaml = (fixture / f"{jar_name}.yml").read_text()
        if jar_name == "paper-workflow":
            yaml += "\nbootstrapper: fixture.WorkflowBootstrap\n"
        with zipfile.ZipFile(plugins / f"{jar_name}.jar", "w", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr(descriptor, yaml)
            for path in sorted((classes / "fixture").glob("*.class")):
                if path.stem.split("$")[0] in types:
                    archive.write(path, path.relative_to(classes))

    def library_jar(path, *suffixes, descriptor=None, manifest=None):
        path.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(path, "w") as archive:
            if manifest:
                archive.writestr("META-INF/MANIFEST.MF", f"Manifest-Version: 1.0\r\nClass-Path: {manifest}\r\n\r\n")
            if descriptor:
                archive.writestr(*descriptor)
            for suffix in suffixes:
                entry = f"fixture/LibraryProbe{suffix}.class"
                archive.write(classes / entry, entry)

    common = "main: fixture.LibraryProbe\nversion: '1'\napi-version: '26.3'\nfolia-supported: true\n"
    library_jar(plugins / "libs/local.jar", "$Local")
    library_jar(plugins / "libs/manifest.jar", "$Manifest")
    library_jar(plugins / "paper-libs.jar", "", "$Loader", descriptor=(
        "paper-plugin.yml", common + "name: PaperLibraries\nloader: fixture.LibraryProbe$Loader\n"))
    legacy = ("plugin.yml", common + "name: ManifestLibraries\n")
    library_jar(plugins / "manifest.jar", "", descriptor=legacy,
                manifest="missing-optional.jar libs/manifest.jar missing-dir/absent.jar")
    library_jar(work / "rejected/plugins/manifest.jar", "", descriptor=legacy, manifest="../../escape.jar")
    library_jar(work / "escape.jar", "$Manifest")
    library_jar(plugins / "spigot-libs.jar", "", "$Loader", descriptor=(
        "plugin.yml", common + "name: SpigotLibraries\npaper-plugin-loader: fixture.LibraryProbe$Loader\n"
        "libraries: [fixture:cached:1]\n"), manifest="libs/combined.jar")
    library_jar(plugins / "libs/combined.jar", "$Combined")
    cache = work / "libraries/fixture/cached/1"
    library_jar(cache / "cached-1.jar", "$Cached")
    (cache / "cached-1.pom").write_text(
        "<project><modelVersion>4.0.0</modelVersion><groupId>fixture</groupId>"
        "<artifactId>cached</artifactId><version>1</version></project>")
    return plugins


def runtime_environment(work, name, java_home=None):
    runtime = work / name
    tools = runtime / "bin"
    tools.mkdir(parents=True)
    for command in ("bash", "cat", "dirname", "mkdir", "mktemp", "uname"):
        target = shutil.which(command)
        require(target, f"missing required command {command}")
        (tools / command).symlink_to(Path(target).resolve())
    if java_home is not None:
        (tools / "java").symlink_to(java_home / "bin/java")
    for directory in ("home", "tmp"):
        (runtime / directory).mkdir()
    return {"PATH": str(tools), "HOME": str(runtime / "home"),
            "TMPDIR": str(runtime / "tmp"), "LC_ALL": "C"}


def boot(root, server, env, label, checks, *flags, jvm=False, refused=False):
    work = server.parent
    log = work / f"{label}.log"
    argv = [
        shutil.which("bwrap"), "--die-with-parent", "--unshare-net", "--ro-bind", "/", "/",
        "--tmpfs", root, "--tmpfs", "/tmp", "--bind", work, work, "--dev-bind", "/dev", "/dev",
        "--proc", "/proc", "--chdir", server, "--", "bash", "-c",
        'printf "Acceptance server PID %s\\n" "$$"; exec ./start.sh "$@"',
        "acceptance", *flags, "--accept-eula",
    ]
    with log.open("wb") as output, subprocess.Popen(
        argv, cwd=server, env=env, stdin=subprocess.PIPE,
        stdout=output, stderr=subprocess.STDOUT, start_new_session=True,
    ) as process:
        def read_log():
            return log.read_text(errors="replace")

        def expect(pattern, timeout=COMMAND_TIMEOUT, offset=0):
            deadline = time.monotonic() + timeout
            while True:
                contents = read_log()
                if jvm:
                    require(not PLUGIN_ERROR.search(contents), f"{label}: plugin error (see {log})")
                if re.search(pattern, contents[offset:], re.MULTILINE):
                    return
                require(process.poll() is None and time.monotonic() < deadline,
                        f"{label}: expected {pattern!r} (see {log})")
                time.sleep(0.05)

        try:
            if label == "classpath-refusal":
                require(process.wait(timeout=START_TIMEOUT) != 0, "unsafe Class-Path accepted")
                expect(r"RUSTOLIA FAILED .*Invalid Class-Path entry '\.\./\.\./escape\.jar'")
                require("RUSTOLIA READY" not in read_log(), "unsafe plugin reached startup")
                return
            if refused:
                require(process.wait(timeout=START_TIMEOUT) != 0, "legacy world started without upgrade")
                expect(r"DataVersion 99\).*Restart with --force-upgrade")
                require("Ready on " not in read_log(), "legacy refusal exposed a listener")
                print("PASS legacy refusal | DataVersion 99 and --force-upgrade hint", flush=True)
                return
            expect(r"^RUSTOLIA READY 127\.0\.0\.1:\d+" if jvm else r"^Ready on ", START_TIMEOUT)
            # start.sh execs the server; in the sidecar case each launcher execs
            # the next stage too, so the held-open console belongs to this PID.
            pid = re.search(r"^Acceptance server PID (\d+)$", read_log(), re.MULTILINE)
            require(pid, f"{label}: missing server PID")
            proc = Path("/proc") / pid[1]
            executable = (proc / "exe").resolve(strict=True)
            if jvm:
                args = (proc / "cmdline").read_bytes().split(b"\0")
                bundled = os.fsencode(server / "plugin-host")
                classpath = args[args.index(b"-cp") + 1].split(b":")
                require(executable.name == "java" and bundled + b"/rustolia-plugin-host.jar" in classpath,
                        f"{label}: expected Java using the packaged host")
                require(all(path.startswith(bundled + b"/") for path in classpath),
                        f"{label}: Java classpath escaped the packaged host")
                require(any(arg.startswith(b"-javaagent:" + bundled + b"/lib/") for arg in args),
                        f"{label}: expected agent from the packaged host")
            else:
                require(executable == server / "rustolia", f"{label}: expected a native process")
                require(b"libjvm" not in (proc / "maps").read_bytes(), f"{label}: JVM mapped")
            for command, expected in checks:
                offset = len(read_log()) if command else 0
                if command:
                    process.stdin.write((command + "\n").encode())
                    process.stdin.flush()
                expect(expected, offset=offset)
            process.stdin.write(b"stop\n")
            process.stdin.flush()
            require(process.wait(timeout=COMMAND_TIMEOUT) == 0, f"{label}: stop failed (see {log})")
            expect("RUSTOLIA STOPPED" if jvm else "Stopping server and saving players and world")
            if jvm:
                expect("Foundation disabled")
                expect("Folia legacy scheduler cleanup verified")
                expect("Workflow disabled with shutdown task cancelled")
        finally:
            # A failed assertion must not leave a listening server or a JVM.
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()


def write_properties(server):
    (server / "server.properties").write_text(
        "# Existing operator settings\nserver-ip=127.0.0.1\nserver-port=0\nonline-mode=false\n"
        "level-name=world\nlevel-seed=123\nmax-players=17\nview-distance=3\n"
        "simulation-distance=3\nmotd=Standalone acceptance\n"
    )


def drop_bundle(work, server):
    shutil.copytree(work / "bundle", server, dirs_exist_ok=True)


def run(work, root, java_home):
    native_env = runtime_environment(work, "native-runtime")
    java_env = runtime_environment(work, "java-runtime", java_home)
    native_console = [
        ("version", r"Rustolia \(Canvas 26\.3 implementation, Minecraft 26\.3, Protocol \d+\)"),
        ("save-all", "Saved the game"),
    ]
    fresh = work / "fresh"
    fresh.mkdir()
    drop_bundle(work, fresh)
    # The two boots use independent server directories and network namespaces.
    with ThreadPoolExecutor(max_workers=1) as pool:
        native_boot = pool.submit(boot, root, fresh, native_env, "fresh", native_console)
        plugins = build_plugins(work, root, java_home)
        rejected = work / "rejected"
        write_properties(rejected)
        drop_bundle(work, rejected)
        boot(root, rejected, java_env, "classpath-refusal", [])
        native_boot.result()
    require((fresh / "server.properties").is_file() and (fresh / "world/rustolia.terrain").is_file(),
            "fresh boot did not save a new server.properties and terrain world")
    print("PASS fresh install | native startup, version, save-all, stop", flush=True)

    existing = work / "existing"
    world = existing / "world"
    world.mkdir(parents=True)
    write_world(world, CURRENT)
    dimensions = ("", "DIM-1", "DIM1")
    for dimension in dimensions:
        if dimension:
            write_region(world / dimension, CURRENT, min_section=0)
        write_region(world / dimension, CURRENT, 2, 2, min_section=0 if dimension else -4)
    write_properties(existing)
    configs = {
        "canvas-server.yml": "# Existing Canvas server\nlogs: {strip-ansi: true}\n",
        "canvas-worlds.yml": "# Existing Canvas worlds\nentities: {fast-orbs: true}\n",
        "config/paper-world-defaults.yml": (
            "# Existing Paper defaults\n_version: 31\nmisc:\n  redstone-implementation: alternate-current\n"
        ),
    }
    (existing / "config").mkdir()
    for relative, contents in configs.items():
        (existing / relative).write_text(contents)
    shutil.copytree(work / "libraries", existing / "libraries")
    shutil.copytree(plugins, existing / "plugins")
    preserved = [existing / path for path in (*configs, "server.properties")]
    preserved.extend(world / dimension / REGION for dimension in dimensions)
    before = {path: path.read_bytes() for path in preserved}
    drop_bundle(work, existing)

    plugin_console = [
        ("", "Workflow bootstrapped on Java 25"),
        ("", "Foundation loaded"),
        ("", "Foundation enabled"),
        ("", "PaperLibraries enabled with local"),
        ("", "ManifestLibraries enabled with manifest"),
        ("", "SpigotLibraries enabled with local cached combined"),
        ("", "Folia server API verified"),
        ("", "Startup trace SchedulingProbe "),
        ("", "Startup trace PaperWorkflow "),
        ("", "Startup trace ServiceBase "),
        ("", "Startup trace ServiceClient "),
        ("", "Disabling ServiceClient v1.0"),
        ("plugins", r"Plugins \(\d+\): [^\n]*Foundation[^\n]*PaperWorkflow[^\n]*SchedulingProbe[^\n]*ServiceBase"),
        ("version", r"Rustolia \(MC: 26\.3\) \(Bukkit API 26\.3\)"),
        ("list", "There are 0 of a max of 17 players online:"),
        ("help", r"Available console commands: [^\n]*paperworkflow:workflow[^\n]*stop"),
    ]
    names = ("world", "world_nether", "world_the_end")
    for name in names:
        for phase in ("execute", "delay", "cancel"):
            plugin_console.append(("", rf"Foundation region {name} {phase}\b"))
    for label, reopened in (("existing", "false"), ("restart", "true")):
        markers = [("", f"Folia region marker {name} reopened={reopened}") for name in names]
        boot(root, existing, java_env, label, plugin_console + markers, jvm=True)
        for path, contents in before.items():
            require(path.read_bytes() == contents, f"{label}: changed {path.relative_to(existing)}")
        assert_version(gzip.decompress((world / "level.dat").read_bytes()), CURRENT, "existing level.dat")
        require(not (existing / "world.upgrade-backup").exists(), "current save was upgraded")
    print("PASS offline plugin libraries and Class-Path confinement", flush=True)
    print("PASS existing install and restart | Java 25, Bukkit/Folia, Paper bootstrap, services,"
          " three dimensions, console, Alternate Current config and world files preserved", flush=True)

    legacy = work / "legacy"
    world = legacy / "world"
    world.mkdir(parents=True)
    write_world(world, LEGACY)
    write_properties(legacy)
    before = {path: (world / path).read_bytes() for path in (Path("level.dat"), REGION)}
    backup = legacy / "world.upgrade-backup"
    drop_bundle(work, legacy)
    boot(root, legacy, native_env, "legacy-refusal", [], refused=True)
    require(not backup.exists(), "refusal created an upgrade backup")
    for path, contents in before.items():
        require((world / path).read_bytes() == contents, f"refusal changed {path}")
    boot(root, legacy, native_env, "legacy-upgrade", native_console, "--force-upgrade")
    assert_upgraded(world, backup, before)
    print("PASS legacy upgrade | DataVersion 99 -> 5023 in level and chunk, intact backup, clean boot and stop",
          flush=True)

    sandbox = work / "sandbox"
    world = sandbox / "world"
    world.mkdir(parents=True)
    write_world(world, CURRENT)
    write_region(world, CURRENT, x=0, z=0)
    write_entities(world)
    write_zip_datapack(world)
    write_properties(sandbox)
    drop_bundle(work, sandbox)
    sandbox_console = [
        ("datapack list", r"Enabled data packs \(2\): vanilla, file/acceptance\.zip"),
        ("data get storage demo:state", r"contents: \{\}"),
        ("function demo:load", r"Executed 1 function command"),
        ("data get storage demo:state loaded", r"1b"),
        ("function demo:ping", r"Executed 1 function command"),
        ("data get storage demo:state ping", r"42"),
        ("reload", r"Reloaded data packs\."),
        ("datapack disable acceptance.zip", r'Disabled data pack "file/acceptance\.zip"'),
        ("datapack list available", r"Available data packs \(1\): file/acceptance\.zip"),
        ("datapack enable acceptance.zip", r'Enabled data pack "file/acceptance\.zip"'),
        ("save-all flush", "Saved the game"),
    ]
    boot(root, sandbox, native_env, "sandbox-datapack-entities", sandbox_console)
    require(not (world / "rustolia.mobs.dat").exists(),
            "mounted Java world created rustolia.mobs.dat instead of saving to entities/")
    require((world / "entities/r.0.0.mca").is_file(), "entities/r.0.0.mca missing after save")
    print("PASS sandbox parity | custom-NBT entities + passengers, .zip datapack registries/tags/recipes/functions/worldgen, reload and disable/enable",
          flush=True)
    print("PASS drag-and-drop acceptance (5 scenarios)", flush=True)


if __name__ == "__main__":
    run(*(Path(arg).resolve() for arg in sys.argv[1:]))
