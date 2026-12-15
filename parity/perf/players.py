"""Compare the game clock and responses of four already joined Java players."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from math import ceil
from pathlib import Path
import statistics
import struct
import threading
import time

from loopback import ROOT, local_server, packet, request, varint


class Session:
    def __init__(self, seconds):
        self.start = 0
        self.players = [None] * 4
        self.count = seconds * 10
        self.ready = threading.Barrier(4, timeout=90, action=self.begin)
        self.finished = threading.Barrier(4, timeout=10)

    def begin(self):
        if None in self.players or len(set(self.players)) != 4:
            raise ValueError("expected four unique players")
        # Everyone is now loaded. Read and discard clock packets from startup.
        self.start = time.perf_counter() + 3.0

    def peer(self, port, index):
        try:
            return request(port, "play", player=f"Player{index}".encode(),
                           run=lambda client, read, entity: self.measure(index, client, read, entity))
        except Exception:
            self.ready.abort()
            self.finished.abort()
            raise

    def measure(self, index, client, read, entity):
        self.players[index] = entity
        self.ready.wait()
        sent = {}
        latencies = []
        clocks = []
        rotations = 0
        movement_bytes = 0
        cancel = threading.Event()

        def turns():
            for i in range(self.count):
                # Four clients rotate in place 10 times/s each, 25 ms apart.
                due = self.start + i / 10 + index * .025
                if cancel.wait(max(0, due - time.perf_counter())):
                    return
                rotation = struct.pack(">ffB", float((i * 15 + 90 * index) % 360), 0., 1)
                payload = packet(b"\x20" + rotation) + packet(b"\x26" + struct.pack(">q", i))
                sent[i] = time.perf_counter_ns()
                client.sendall(payload)

        with ThreadPoolExecutor(max_workers=1) as sender:
            result = sender.submit(turns)
            try:
                while len(latencies) < self.count:
                    kind, data, when, size = read()
                    if when * 1e-9 < self.start:
                        continue
                    if when * 1e-9 > self.start + self.count / 10 + 5:
                        raise TimeoutError("incomplete play responses")
                    if kind == 115:
                        tick, = struct.unpack(">q", data.read(8))
                        clocks.append((when, tick))
                    if kind in (35, 54, 55, 57, 85, 128):
                        peer = varint(data)
                        if peer in self.players and peer != entity:
                            rotations += 1
                            movement_bytes += size
                    if kind == 63:
                        token, = struct.unpack(">q", data.read())
                        if token != len(latencies):
                            raise ValueError(f"unexpected reply {token}")
                        latencies.append((when - sent.pop(token)) * 1e-3)
            finally:
                cancel.set()
            result.result()
        self.finished.wait()
        if len(clocks) < 3:
            raise ValueError(f"missing time updates {clocks}")
        if any(b[1] <= a[1] for a, b in zip(clocks, clocks[1:])):
            raise ValueError("non-monotonic game clock")
        if not rotations:
            raise ValueError("no remote movement received")
        return clocks, latencies, rotations, movement_bytes


def measure(port, seconds):
    session = Session(seconds)
    with ThreadPoolExecutor(max_workers=4) as pool:
        results = [pool.submit(session.peer, port, i) for i in range(4)]
        for i, result in enumerate(results):
            clocks, samples, updates, movement_bytes = result.result()
            ticks = clocks[-1][1] - clocks[0][1]
            elapsed = (clocks[-1][0] - clocks[0][0]) * 1e-9
            samples.sort()
            yield (i, len(clocks), ticks, f"{elapsed:.6f}", f"{ticks / elapsed:.3f}",
                   updates, movement_bytes, len(samples), f"{statistics.median(samples):.2f}",
                   f"{samples[ceil(.95 * len(samples)) - 1]:.2f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rustolia", type=Path, default=ROOT / "target/release/rustolia")
    parser.add_argument("--pumpkin", type=Path)
    parser.add_argument("--seconds", type=int, default=20)
    parser.add_argument("--rounds", type=int, default=4)
    args = parser.parse_args()
    if args.seconds < 5 or args.rounds < 1:
        parser.error("requires at least five seconds and one round")
    builds = [("rustolia", args.rustolia.resolve(strict=True))]
    if args.pumpkin:
        builds.append(("pumpkin", args.pumpkin.resolve(strict=True)))
    print("round,build,player,clock_packets,ticks,seconds,clock_hz,peer_packets,peer_bytes,pongs,median_us,p95_us",
          flush=True)
    for r in range(args.rounds):
        for label, binary in builds[::1 if r % 2 == 0 else -1]:
            with local_server(binary, label == "pumpkin") as port:
                for row in measure(port, args.seconds):
                    print(r + 1, label, *row, sep=",", flush=True)


if __name__ == "__main__":
    main()
