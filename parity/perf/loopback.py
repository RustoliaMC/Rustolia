"""Measure one Java 26.3 client at a time against disposable local servers."""
import argparse
from contextlib import contextmanager
import hashlib
from io import BytesIO
import json
from math import ceil
from pathlib import Path
import random
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import tomllib
import uuid
import zlib

ROOT = Path(__file__).resolve().parents[2]
HOST = "127.0.0.1"
PING = b"\x01" + struct.pack(">q", -23456789012345)
PLAYER = b"Benchmark"



def varint(stream):
    n = 0
    for shift in range(0, 35, 7):
        b = stream.read(1)
        if not b:
            raise EOFError("short VarInt")
        n |= (b[0] & 127) << shift
        if b[0] < 128:
            return n
    raise ValueError("invalid VarInt")


def receive(stream):
    size = varint(stream)
    if not 1 <= size <= 2097151:
        raise ValueError("bad frame length")
    payload = stream.read(size)
    if len(payload) != size:
        raise EOFError("incomplete frame")
    return payload


def packet(body):
    # Only small packets below the compression threshold are sent here.
    return bytes([len(body) + 1, 0]) + body


def configure(client, stream):
    client.sendall(packet(b"\x03") + packet(b"\x00\x05en_us\x02\x00\x01\x7f\x01\x00\x01\x00"))
    ids = []
    compressed = []
    size = 0
    for _ in range(128):
        raw = receive(stream)
        size += len(raw)
        data = BytesIO(raw)
        length = varint(data)
        if length > 8388608:
            raise ValueError("unexpected configuration payload size")
        if length:
            # Classify the packet by its ID. The Canvas parity tests separately
            # decode the full registry, tag and feature contents.
            compressed.append((length, data.read()))
            head = zlib.decompressobj().decompress(compressed[-1][1], 5)
            kind = varint(BytesIO(head))
        else:
            kind = varint(data)
        ids.append(kind)
        if kind == 15:
            client.sendall(packet(b"\x07\x00"))
        if kind == 3:
            stop = time.perf_counter_ns()
            if not (ids.count(15) == 1 and ids.count(7) == 32 and ids.count(14) == 1
                    and ids.index(15) < ids.index(7) < ids.index(14)):
                raise ValueError(f"unexpected configuration sequence {ids}")
            # Validate full compressed frames outside the timed interval.
            for length, payload in compressed:
                decoder = zlib.decompressobj()
                if (len(decoder.decompress(payload, length + 1)) != length
                        or not decoder.eof or decoder.unused_data):
                    raise ValueError("bad compressed frame")
            return stop, size
    raise ValueError("no configuration finish")


def enter_play(client, stream, report=None):
    """Use a single, joined connection. Keep world startup outside the timer."""
    client.settimeout(30)
    client.sendall(packet(b"\x03"))
    chunks = set()
    positioned = False
    entity = None
    chunk_bytes = 0
    first = None

    def read_play():
        nonlocal positioned, entity, chunk_bytes, first
        raw = receive(stream)
        when = time.perf_counter_ns()
        data = BytesIO(raw)
        length = varint(data)
        if length:
            if length > 8388608:
                raise ValueError("oversize play frame")
            contents = zlib.decompressobj().decompress(data.read(), length + 1)
            if len(contents) != length:
                raise ValueError("bad play frame")
            data = BytesIO(contents)
        kind = varint(data)
        if kind == 50:
            entity, = struct.unpack(">i", data.read(4))
        if kind == 32:
            raise ValueError(f"disconnect {data.read(160)}")
        if kind == 73:
            start = data.tell()
            varint(data)
            ack_id = data.getvalue()[start:data.tell()]
            position, rotation, flags = struct.unpack(">24s24x8sI", data.read(60))
            if flags & (7 | 24):
                raise ValueError("relative spawn position")
            client.sendall(packet(b"\x00" + ack_id + position + rotation))
            positioned = True
        if kind == 45:
            client.sendall(packet(b"\x1c" + data.read()))
        if kind == 46:
            first = first or when
            chunk_bytes += len(raw)
            chunks.add(struct.unpack(">ii", data.read(8)))
        if kind == 11:
            client.sendall(packet(b"\x0b" + struct.pack(">f", 10.0)))
        return kind, data, when, len(raw)

    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        kind, *_ = read_play()
        if kind == 11 and positioned and len(chunks) >= 9:
            break
    else:
        raise TimeoutError(f"spawn incomplete after {len(chunks)} chunks")
    if report:
        report(first, time.perf_counter_ns(), sorted(chunks), chunk_bytes)
    client.sendall(packet(b"\x2c"))
    if entity is None:
        raise ValueError("no play login")
    return read_play, entity


def play_pings(client, read_play, count):
    time.sleep(2)
    samples = []
    # Draw over one tick period to avoid a fixed phase relative to 20 TPS.
    pacing = random.Random(777)
    for index in range(count + 25):
        time.sleep(pacing.uniform(.005, .055))
        token = struct.pack(">q", index)
        body = packet(b"\x26" + token)
        start = time.perf_counter_ns()
        client.sendall(body)
        while time.perf_counter_ns() - start < 5_000_000_000:
            kind, data, stop, length = read_play()
            if kind == 63:
                if data.read() != token:
                    raise ValueError("wrong play ping reply")
                if index >= 25:
                    samples.append(((stop - start) / 1000, length))
                break
        else:
            raise TimeoutError("missing play ping response")
    return samples


def request(port, operation, count=0, *, player=PLAYER, run=None, report=None):
    offline_id = uuid.UUID(bytes=hashlib.md5(b"OfflinePlayer:" + player).digest(), version=3).bytes
    login = operation != "status"
    handshake = b"\x10\x00\x89\x06\x09localhost" + struct.pack(">H", port)
    hello = b"\x00" + bytes([len(player)]) + player + offline_id
    first = handshake + (b"\x02" + bytes([len(hello)]) + hello if login else b"\x01\x01\x00")
    extra = 0
    start = time.perf_counter_ns()
    with socket.socket() as client:
        client.settimeout(5)
        client.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        client.connect((HOST, port))
        client.sendall(first)
        with client.makefile("rb") as stream:
            payload = receive(stream)
            if login:
                if payload != b"\x03\x80\x02":
                    raise ValueError(f"expected 256 byte compression threshold, got {payload[:40]}")
                response = receive(stream)
                stop = time.perf_counter_ns()
                prefix = b"\x00\x02" + offline_id + bytes([len(player)]) + player + b"\x00"
                if not response.startswith(prefix) or len(response) != len(prefix) + 16:
                    raise ValueError(f"unexpected login success {response[:64]}")
                if operation in ("config", "play_ping") or run:
                    stop, extra = configure(client, stream)
                if run:
                    return run(client, *enter_play(client, stream, report))
                if operation == "play_ping":
                    return play_pings(client, enter_play(client, stream)[0], count)
            else:
                client.sendall(bytes([len(PING)]) + PING)
                pong = receive(stream)
                stop = time.perf_counter_ns()
                data = BytesIO(payload)
                if pong != PING or varint(data) != 0:
                    raise ValueError("unexpected pong or status packet")
                size = varint(data)
                body = data.read()
                status = json.loads(body)
                if len(body) != size or status["version"]["protocol"] != 777:
                    raise ValueError("wrong Java version or invalid length")
                if status["players"]["online"] or status["players"]["max"] != 4:
                    raise ValueError("unexpected population")
    return (stop - start) / 1000, len(payload) + len(response if login else pong) + extra


def prepare_pumpkin(binary, directory, port):
    path = directory / "pumpkin.toml"
    path.write_text(f"""
seed = "-123456789"
use_favicon = false
allow_nether = false
allow_end = false
[telemetry]
enabled = false
[update_checker]
enabled = false
[networking.java]
enabled = true
address = "{HOST}:{port}"
motd = "Rustolia | Local test world"
online_mode = false
encryption = false
view_distance = 2
simulation_distance = 2
max_players = 4
[networking.java.authentication]
enabled = false
[networking.bedrock]
enabled = false
[networking.lan_broadcast]
enabled = false
[networking.management]
enabled = false
[networking.query]
enabled = false
""")
    init = subprocess.run([binary, "--init-settings"], cwd=directory, capture_output=True,
                          text=True, timeout=30, check=True)
    cfg = tomllib.loads(path.read_text())
    net = cfg["networking"]
    if init.stderr or net["java"]["address"] != f"{HOST}:{port}" or any((
        cfg["telemetry"]["enabled"], cfg["update_checker"]["enabled"],
        net["java"]["online_mode"], net["java"]["encryption"],
        *(net[key]["enabled"] for key in ["bedrock", "lan_broadcast", "management", "query"]),
    )):
        raise RuntimeError(f"unexpected local configuration {init.stderr}")


@contextmanager
def local_server(binary, pumpkin):
    with tempfile.TemporaryDirectory(prefix="rustolia-bench-") as tmp, tempfile.TemporaryFile() as log:
        directory = Path(tmp)
        with socket.socket() as probe:
            probe.bind((HOST, 0))
            port = probe.getsockname()[1]
        args = [binary]
        if pumpkin:
            prepare_pumpkin(binary, directory, port)
        else:
            args.extend(["play", directory / "world", str(port)])
        proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=log, stderr=log,
                                cwd=directory if pumpkin else ROOT)
        try:
            deadline = time.monotonic() + 90
            while proc.poll() is None and time.monotonic() < deadline:
                try:
                    request(port, "status")
                    break
                except ConnectionRefusedError:
                    time.sleep(.05)
            else:
                raise RuntimeError("server failed to start")
            time.sleep(1)
            yield port
        except Exception:
            log.seek(max(0, log.tell() - 2048))
            print(log.read().decode(errors="replace"), file=sys.stderr)
            raise
        finally:
            if proc.poll() is None:
                try:
                    if pumpkin:
                        proc.terminate()
                    else:
                        proc.stdin.write(b"stop\n")
                        proc.stdin.flush()
                    proc.wait(30)
                except (BrokenPipeError, subprocess.TimeoutExpired):
                    proc.kill()
                    proc.wait()
            proc.stdin.close()
            if proc.returncode and not sys.exc_info()[0]:
                raise RuntimeError(f"server exited {proc.returncode}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rustolia", type=Path, default=ROOT / "target/release/rustolia")
    parser.add_argument("--before", type=Path)
    parser.add_argument("--pumpkin", type=Path)
    parser.add_argument("--samples", type=int, default=500)
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--play-pings", type=int, default=0,
                        help="also sample this many paced in-world pings per round")
    args = parser.parse_args()
    if args.samples < 1 or args.rounds < 1 or args.play_pings < 0:
        parser.error("positive counts required")
    builds = [(label, exe.resolve(strict=True)) for label, exe in
              [("before", args.before), ("rustolia", args.rustolia), ("pumpkin", args.pumpkin)]
              if exe is not None]
    print("round,build,operation,samples,min_reply_bytes,max_reply_bytes,median_us,p95_us,p99_us")
    for i in range(args.rounds):
        shift = (i // 2) % len(builds)
        order = builds[shift:] + builds[:shift]
        for name, exe in order[::1 if i % 2 == 0 else -1]:
            with local_server(exe, name == "pumpkin") as port:
                ops = ["status", "login", "config"]
                if args.play_pings:
                    ops.append("play_ping")
                for operation in ops:
                    if operation == "play_ping":
                        samples = request(port, operation, args.play_pings)
                    else:
                        count = min(50, args.samples) if operation == "config" else args.samples
                        for _ in range(min(25, count)):
                            request(port, operation)
                        samples = [request(port, operation) for _ in range(count)]
                    values = sorted(t for t, _ in samples)
                    sizes = {size for _, size in samples}
                    if operation != "config" and len(sizes) != 1:
                        raise ValueError(f"varying response sizes {sizes}")
                    p95, p99 = (values[ceil(p * len(values))-1] for p in (.95, .99))
                    print(f"{i+1},{name},{operation},{len(values)},"
                          f"{min(sizes)},{max(sizes)},{statistics.median(values):.2f},{p95:.2f},{p99:.2f}",
                          flush=True)


if __name__ == "__main__":
    main()
