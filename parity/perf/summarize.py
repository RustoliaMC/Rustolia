"""Recalculate the medians of the loopback per-round statistics."""
import csv
from itertools import groupby
from operator import itemgetter
from statistics import median
import sys

if __name__ == "__main__":
    group = itemgetter("operation", "build")
    rows = sorted(csv.DictReader(sys.stdin), key=group)
    print("operation,build,rounds,samples,min_bytes,max_bytes,median_us,p95_us,p99_us")
    for key, group_rows in groupby(rows, key=group):
        batch = list(group_rows)
        if len({row["round"] for row in batch}) != len(batch):
            raise ValueError(f"duplicate round for {key}")
        times = [median(float(row[field]) for row in batch)
                 for field in ("median_us", "p95_us", "p99_us")]
        print(*key, len(batch), sum(int(row["samples"]) for row in batch),
              min(int(row["min_reply_bytes"]) for row in batch),
              max(int(row["max_reply_bytes"]) for row in batch),
              *(f"{time:.2f}" for time in times), sep=",")
