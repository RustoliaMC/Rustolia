"""Measure joins to a fresh server, retaining earlier clients at spawn."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from pathlib import Path
import struct
import sys
import threading
import time

from loopback import ROOT, local_server, packet, request


def views(port):
    release = threading.Event()
    clients = []
    # Serialize joins so later clients encounter a populated view. Existing
    # clients continue to answer keepalives and acknowledge any further batches.
    with ThreadPoolExecutor(max_workers=4) as pool:
        try:
            for index in range(4):
                ready = threading.Event()
                samples = []

                def report(start, first, end, chunks, size, *, result=samples):
                    result.append((start, first, end, chunks, size))

                def stay(client, read, entity, *, signal=ready):
                    signal.set()
                    counter = 0
                    while not release.wait(.1):
                        token = struct.pack(">q", counter)
                        client.sendall(packet(b"\x26" + token))
                        while True:
                            kind, data, *_ = read()
                            if kind == 63:
                                if data.read() != token:
                                    raise ValueError("mismatched play pong")
                                break
                        counter += 1

                def connect(*, name=f"View{index}".encode(), join=stay, record=report, signal=ready):
                    start = time.perf_counter_ns()
                    try:
                        request(port, "play", player=name, run=join,
                                report=lambda *args: record(start, *args))
                    finally:
                        signal.set()

                clients.append(pool.submit(connect))
                if not ready.wait(90):
                    raise TimeoutError("join exceeded 90 seconds")
                for client in clients:
                    if client.done():
                        client.result()
                        raise RuntimeError("previous client disconnected")
                (start, first, end, chunks, size), = samples
                yield (index + 1, len(chunks), size, f"{(first-start)*1e-6:.3f}",
                       f"{(end-start)*1e-6:.3f}")
        finally:
            release.set()
        for client in clients:
            client.result()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rustolia", type=Path, default=ROOT / "target/release/rustolia")
    parser.add_argument("--before", type=Path)
    parser.add_argument("--batched", type=Path)
    parser.add_argument("--pumpkin", type=Path)
    parser.add_argument("--rounds", type=int, default=4)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("requires at least one round")
    builds = [(name, getattr(args, name).resolve(strict=True))
              for name in ("rustolia", "batched", "before", "pumpkin") if getattr(args, name)]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "build", "join", "chunks", "chunk_bytes", "first_ms", "batch_ms"])
    expected = None
    for i in range(args.rounds):
        for label, binary in builds:
            with local_server(binary, label == "pumpkin") as port:
                for row in views(port):
                    if label != "pumpkin":
                        if expected is None:
                            expected = row[1:3]
                        if row[1] != 25 or row[1:3] != expected:
                            raise ValueError("Rustolia view count or chunk size changed")
                    writer.writerow([i + 1, label, *row])
                    sys.stdout.flush()
        builds = builds[1:] + builds[:1]


if __name__ == "__main__":
    main()
