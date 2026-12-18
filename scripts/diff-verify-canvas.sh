#!/usr/bin/env bash
# Differential verification runner.
#   Standalone (default): runs the Rustolia parity regression suites.
#   Live (--canvas-jar + --rustolia-bin): boots both servers, feeds the same
#   console script, and compares normalized responses and clean shutdown.
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
    cat <<'EOF'
Usage: scripts/diff-verify-canvas.sh [options]

Modes:
  --standalone              Run the parity regression suites (default when
                            --canvas-jar is not given).
  --canvas-jar <path>       Live mode: pinned Canvas server jar.
  --rustolia-bin <path>     Live mode: Rustolia server binary (required with
                            --canvas-jar).

Options:
  --json <path>             Write a machine-readable report (standalone mode).
  --timeout <seconds>       Per-server ready/shutdown timeout (default 180).
  -h, --help                Show this help.

Exit status is non-zero on any suite failure, behavioral mismatch, or hang.
EOF
}

CANVAS_JAR=""
RUSTOLIA_BIN=""
JSON_OUT=""
TIMEOUT=180
while [[ $# -gt 0 ]]; do
    case "$1" in
        --standalone) shift ;;
        --canvas-jar) CANVAS_JAR="${2:?--canvas-jar needs a path}"; shift 2 ;;
        --rustolia-bin) RUSTOLIA_BIN="${2:?--rustolia-bin needs a path}"; shift 2 ;;
        --json) JSON_OUT="${2:?--json needs a path}"; shift 2 ;;
        --timeout) TIMEOUT="${2:?--timeout needs seconds}"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done

if ! command -v cargo >/dev/null && [[ -f "$HOME/.cargo/env" ]]; then
    source "$HOME/.cargo/env"
fi

# ---------------------------------------------------------------- standalone
run_standalone() {
    local names=() cmds=() results=() failed=0
    names+=("parity_harness (combat, blocks, entities, items, redstone, commands, world_and_canvas)")
    cmds+=("cargo test --locked -p rustolia --lib parity_harness::")
    local crate
    for crate in rustolia-entity-models rustolia-world-models rustolia-compat-models rustolia-jvm; do
        names+=("$crate")
        cmds+=("cargo test --locked -p $crate --lib")
    done

    local i
    for i in "${!cmds[@]}"; do
        echo "==> ${names[$i]}"
        if ${cmds[$i]}; then results+=(pass); else results+=(fail); failed=1; fi
    done

    echo
    echo "Differential parity summary"
    echo "---------------------------"
    for i in "${!names[@]}"; do
        printf '%-6s %s\n' "${results[$i]^^}" "${names[$i]}"
    done

    if [[ -n "$JSON_OUT" ]]; then
        {
            echo '{"mode":"standalone","suites":['
            for i in "${!names[@]}"; do
                local sep=","; [[ $i -eq $((${#names[@]} - 1)) ]] && sep=""
                printf '  {"suite":"%s","command":"%s","result":"%s"}%s\n' \
                    "${names[$i]//\"/\\\"}" "${cmds[$i]}" "${results[$i]}" "$sep"
            done
            printf '],"passed":%s}\n' "$([[ $failed -eq 0 ]] && echo true || echo false)"
        } > "$JSON_OUT"
        echo "JSON report: $JSON_OUT"
    fi
    return "$failed"
}

# ---------------------------------------------------------------------- live
WORK=""
PIDS=()
cleanup() {
    local p
    for p in "${PIDS[@]:-}"; do
        [[ -n "$p" ]] && kill "$p" 2>/dev/null || true
    done
    exec 3>&- 4>&- 2>/dev/null || true
    [[ -n "$WORK" ]] && rm -rf "$WORK"
}

wait_for_line() { # file pattern pid timeout
    local file=$1 pattern=$2 pid=$3 limit=$4 waited=0
    until grep -q -- "$pattern" "$file" 2>/dev/null; do
        if ! kill -0 "$pid" 2>/dev/null; then return 2; fi
        if (( waited >= limit * 10 )); then return 1; fi
        sleep 0.1
        waited=$((waited + 1))
    done
}

write_props() { # dir port
    cat > "$1/server.properties" <<EOF
server-port=$2
query.port=$2
online-mode=false
level-seed=123456789
difficulty=normal
enable-rcon=false
EOF
    echo "eula=true" > "$1/eula.txt"
}

normalize() { # log file -> normalized response lines
    sed -E 's/\x1b\[[0-9;]*m//g; s/^\[[0-9:]+( [A-Z]+)?\]( \[[^]]*\])?:? ?//' "$1" |
        grep -E 'Seed: \[|doDaylightCycle|difficulty is|data packs? (are|is) enabled|There are .* data pack|vanilla|Saved the game|Saving' |
        sed -E 's/[[:space:]]+$//' | sort -u
}

run_one() { # name dir port cmd...
    local name=$1 dir=$2 port=$3; shift 3
    write_props "$dir" "$port"
    mkfifo "$dir/stdin"
    (cd "$dir" && "$@" < "$dir/stdin" > "$dir/out.log" 2>&1; echo $? > "$dir/exit") &
    local pid=$!
    PIDS+=("$pid")
    exec 3<> "$dir/stdin"
    local rc=0
    wait_for_line "$dir/out.log" 'Done (' "$pid" "$TIMEOUT" || rc=$?
    if [[ $rc -ne 0 ]]; then
        echo "$name: did not reach 'Done (' (rc=$rc)" >&2
        tail -n 20 "$dir/out.log" >&2 || true
        return 1
    fi
    printf '%s\n' seed difficulty 'gamerule doDaylightCycle' 'datapack list' save-all stop >&3
    local waited=0
    while [[ ! -f "$dir/exit" ]]; do
        if (( waited >= TIMEOUT * 10 )); then
            echo "$name: shutdown hang after 'stop'" >&2
            return 1
        fi
        sleep 0.1
        waited=$((waited + 1))
    done
    exec 3>&-
    local code; code=$(cat "$dir/exit")
    if [[ "$code" != 0 ]]; then
        echo "$name: exited with code $code" >&2
        return 1
    fi
}

free_port() {
    python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'
}

run_live() {
    [[ -f "$CANVAS_JAR" ]] || { echo "Canvas jar not found: $CANVAS_JAR" >&2; return 2; }
    [[ -x "$RUSTOLIA_BIN" ]] || { echo "Rustolia binary not executable: $RUSTOLIA_BIN" >&2; return 2; }
    CANVAS_JAR=$(readlink -f "$CANVAS_JAR")
    RUSTOLIA_BIN=$(readlink -f "$RUSTOLIA_BIN")
    WORK=$(mktemp -d)
    trap cleanup EXIT
    mkdir "$WORK/canvas" "$WORK/rustolia"

    local status=0
    echo "==> Canvas"
    run_one canvas "$WORK/canvas" "$(free_port)" java -Xmx1G -jar "$CANVAS_JAR" --nogui || status=1
    echo "==> Rustolia"
    run_one rustolia "$WORK/rustolia" "$(free_port)" "$RUSTOLIA_BIN" --accept-eula --no-plugins || status=1

    normalize "$WORK/canvas/out.log" > "$WORK/canvas.norm" || true
    normalize "$WORK/rustolia/out.log" > "$WORK/rustolia.norm" || true

    echo
    echo "Side-by-side (normalized responses)"
    printf '%-60s | %s\n' "CANVAS" "RUSTOLIA"
    printf '%-60s-+-%s\n' "$(printf '%.0s-' {1..60})" "$(printf '%.0s-' {1..40})"
    local lines; lines=$(wc -l < "$WORK/canvas.norm")
    (( $(wc -l < "$WORK/rustolia.norm") > lines )) && lines=$(wc -l < "$WORK/rustolia.norm")
    local i a b
    for ((i = 1; i <= lines; i++)); do
        a=$(sed -n "${i}p" "$WORK/canvas.norm"); b=$(sed -n "${i}p" "$WORK/rustolia.norm")
        printf '%-60.60s | %s\n' "$a" "$b"
    done

    if ! grep -q '123456789' "$WORK/canvas.norm" || ! grep -q '123456789' "$WORK/rustolia.norm"; then
        echo "MISMATCH: seed 123456789 not reported by both servers" >&2
        status=1
    fi
    if ! diff -q "$WORK/canvas.norm" "$WORK/rustolia.norm" >/dev/null; then
        echo "MISMATCH: normalized responses differ" >&2
        diff "$WORK/canvas.norm" "$WORK/rustolia.norm" >&2 || true
        status=1
    fi
    if [[ $status -eq 0 ]]; then echo "RESULT: PASS"; else echo "RESULT: FAIL"; fi
    return "$status"
}

if [[ -n "$CANVAS_JAR" || -n "$RUSTOLIA_BIN" ]]; then
    if [[ -z "$CANVAS_JAR" || -z "$RUSTOLIA_BIN" ]]; then
        echo "--canvas-jar and --rustolia-bin must be given together" >&2
        exit 2
    fi
    run_live
else
    run_standalone
fi
