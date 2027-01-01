#!/usr/bin/env python3
"""Summarize samply leaf PCs; weight by thread CPU time when available."""

import argparse
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys


def summarize(profile, symbols, thread_tid):
    by_address = {
        (lib["debug_name"], address): symbols["string_table"][lib["symbol_table"][idx]["symbol"]]
        for lib in symbols["data"]
        for address, idx, *_ in lib["known_addresses"]
    }
    functions, addresses = Counter(), Counter()
    for thread in profile["threads"]:
        if thread_tid and str(thread["tid"]) != thread_tid:
            continue
        samples = thread["samples"]
        stacks, frames, funcs = (thread[k] for k in ("stackTable", "frameTable", "funcTable"))
        libs, strings = thread["resourceTable"]["lib"], thread["stringArray"]
        weights = samples.get("threadCPUDelta") or samples.get("weight") or [1] * samples["length"]
        for stack, weight in zip(samples["stack"], weights):
            if stack is None or not weight:
                continue
            frame = stacks["frame"][stack]
            func = frames["func"][frame]
            resource = funcs["resource"][func]
            lib_index = libs[resource] if resource >= 0 else None
            lib = profile["libs"][lib_index]["debugName"] if lib_index is not None else ""
            address = frames["address"][frame]
            name = by_address.get((lib, address), strings[funcs["name"][func]])
            functions[lib, name] += weight
            addresses[lib, address, name] += weight
    return functions, addresses


def source_locations(binary, pcs):
    if not pcs:
        return {}
    if sys.platform == "darwin":
        cmd = ["atos", "-o", binary, "--offset"]
    else:
        cmd = ["addr2line", "-e", binary]
    lines = subprocess.check_output([*cmd, *map(hex, pcs)], text=True).splitlines()
    return dict(zip(pcs, lines))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--tid", help="limit the report to one thread ID")
    args = parser.parse_args()
    profile = json.loads(args.profile.read_bytes())
    symbols = json.loads(args.profile.with_suffix(".syms.json").read_bytes())
    functions, addresses = summarize(profile, symbols, args.tid)
    total = sum(functions.values())
    if not total:
        sys.exit("No CPU samples")
    print("On-CPU leaf functions (% of recorded CPU weight)")
    for (lib, name), count in functions.most_common(20):
        print(f"{100 * count / total:5.1f}%  {name}  [{lib}]")

    binary = args.binary.name
    hot_pcs = [(pc, name, count) for (lib, pc, name), count in addresses.most_common() if lib == binary][:200]
    locations = source_locations(args.binary, [pc for pc, _, _ in hot_pcs])
    by_line = Counter()
    for pc, name, count in hot_pcs:
        by_line[locations.get(pc, f"{name} at {pc:#x}")] += count
    print(f"\nHottest lines in {binary} (including inlined locations among its top 200 PCs)")
    for line, count in by_line.most_common(20):
        print(f"{100 * count / total:5.1f}%  {line}")


if __name__ == "__main__":
    main()
