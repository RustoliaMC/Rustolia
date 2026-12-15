"""Compare same-light block replacements with transitions requiring a relight."""
import argparse
import csv
from pathlib import Path
import resource
import statistics
import sys
import time

from loopback import ROOT, local_server, packet, request


def edits(port, materials, count):
    def run(client, read, _entity):
        samples = []
        light_packets = 0
        # Seed a solid block, then measure both directions equally.
        for i in range(count + 1):
            command = ("setblock 42 64 40 " + materials[i % 2]).encode()
            start = time.perf_counter_ns()
            client.sendall(packet(b"\x07" + bytes([len(command)]) + command))
            block = False
            while True:
                kind, payload, end, _ = read()
                if kind == 8:
                    if block:
                        raise RuntimeError("more than one block changed")
                    block = True
                elif kind == 49 and i:
                    light_packets += 1
                elif kind == 124:
                    if not block or b"Changed the block at 42, 64, 40" not in payload.read():
                        raise RuntimeError("missing setblock acknowledgement")
                    if i:
                        samples.append((end - start) / 1e6)
                    break
        return statistics.median(samples), light_packets

    return request(port, "play", run=run)


def cpu():
    totals = resource.getrusage(resource.RUSAGE_CHILDREN)
    return totals.ru_utime + totals.ru_stime


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, default=ROOT / "target/release/rustolia")
    parser.add_argument("--count", type=int, default=32)
    parser.add_argument("--rounds", type=int, default=4)
    args = parser.parse_args()
    if args.count < 2 or args.count % 2 or args.rounds < 1:
        parser.error("expected a positive even edit count and at least one round")
    builds = [("before", args.before.resolve()), ("after", args.after.resolve())]
    cases = [("stone", "dirt"), ("stone", "glowstone")]
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(("round", "version", "alternate", "edits", "light_packets", "median_ms", "process_cpu_ms"))
    for index in range(args.rounds):
        for materials in cases:
            for name, path in builds:
                start = cpu()
                with local_server(path, False) as port:
                    duration, packets = edits(port, materials, args.count)
                if (materials[1] == "dirt") != (packets == 0):
                    raise RuntimeError("light packet count disagrees with block properties")
                out.writerow((index + 1, name, materials[1], args.count, packets,
                              f"{duration:.3f}", f"{1000 * (cpu() - start):.1f}"))
                sys.stdout.flush()
        cases.reverse()
        builds.reverse()


if __name__ == "__main__":
    main()
