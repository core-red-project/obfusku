#!/usr/bin/env python3
"""Runs every workload under each VM and prints the tables of docs/BENCHMARKS.md."""

import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RUNS = 5

LANGUAGES = {
    "Obfusku": ([os.environ.get("OBFUSKU", str(ROOT / "target/release/obfusku")), "run"], "obfusku", "obk"),
    "Lua": (["lua"], "lua", "lua"),
    "Python": (["python3"], "python", "py"),
    "Ruby": (["ruby"], "ruby", "rb"),
    "Node --jitless": (["node", "--jitless"], "node", "js"),
}

WORKLOADS = {
    "hello": "Startup",
    "fib": "`fib(30)`",
    "loop": "10M-step loop",
    "hof": "Map, filter, fold over 1M",
    "update": "1M array updates",
    "map": "Map: 200k inserts and lookups",
    "trees": "Binary trees",
    "str": "100k string appends",
    "deep": "200k-deep recursion",
}


def measure(command):
    """Best wall time in seconds and peak memory in MB, or None on failure."""
    best, peak = None, 0
    for _ in range(RUNS):
        with tempfile.TemporaryFile() as out:
            start = time.perf_counter()
            child = subprocess.Popen(command, stdout=out, stderr=subprocess.STDOUT)
            _, status, usage = os.wait4(child.pid, 0)
            elapsed = time.perf_counter() - start
            child.returncode = os.waitstatus_to_exitcode(status)
            out.seek(0)
            text = out.read()
        if child.returncode != 0 or b"Error" in text:
            return None
        # `ru_maxrss` is bytes on macOS and KiB elsewhere.
        unit = 1 if sys.platform == "darwin" else 1024
        peak = max(peak, usage.ru_maxrss * unit / 2**20)
        best = elapsed if best is None else min(best, elapsed)
    return best, peak


def table(title, results, column, template):
    print(f"\n### {title}\n")
    print("| Workload | " + " | ".join(LANGUAGES) + " |")
    print("|---" * (len(LANGUAGES) + 1) + "|")
    for name, label in WORKLOADS.items():
        cells = (results[name][lang] for lang in LANGUAGES)
        row = ("fails" if c is None else template.format(c[column]) for c in cells)
        print(f"| {label} | " + " | ".join(row) + " |")


def main():
    for binary in {command[0] for command, _, _ in LANGUAGES.values()}:
        if not shutil.which(binary):
            sys.exit(f"missing: {binary} (build with `cargo build --release` for obfusku)")
    print(f"{platform.system()} {platform.machine()}")
    for command, _, _ in LANGUAGES.values():
        version = subprocess.run([command[0], "--version" if command[0] != "lua" else "-v"],
                                 capture_output=True, text=True)
        print((version.stdout or version.stderr).strip())
    results = {
        name: {
            lang: measure([*command, str(HERE / folder / f"{name}.{ext}")])
            for lang, (command, folder, ext) in LANGUAGES.items()
        }
        for name in WORKLOADS
    }
    table("Time (seconds, lower is better)", results, 0, "{:.3f}")
    table("Peak memory (MB)", results, 1, "{:.0f}")


if __name__ == "__main__":
    main()
