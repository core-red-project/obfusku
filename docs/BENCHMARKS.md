# Benchmarks

Obfusku against other languages that run bytecode on a virtual machine. Node runs
with `--jitless`, so none of the five compiles to machine code while running.

```bash
just pgo
OBFUSKU=target/<host-triple>/release/obfusku python3 benches/compare/run.py
```

Programs: [`benches/compare/`](../benches/compare/), one folder per language.
Each figure is the best of five runs; times include process startup and, for
Obfusku, type checking.

Measured 2026-12-28 on an Apple M4 Pro (macOS, arm64): Obfusku 1.1.0 built with
Rust 1.101.0, Lua 5.5.1, Python 3.15.2, Ruby 3.3.1, Node 26.15.0.

Releases are built with profile-guided optimization (PGO), and so are these
figures. The profile comes from these same programs, which flatters them: on
the Advent of Code solutions, which take no part in training, the PGO build
runs no faster than a plain `cargo build --release` (day 9: 28.8 s against
28.3 s). Without PGO, `fib` takes 0.068 s, the maps 0.042 s and the trees
0.264 s.

## Time (seconds, lower is better)

| Workload | Obfusku | Lua | Python | Ruby | Node `--jitless` |
|---|---|---|---|---|---|
| Startup | 0.002 | 0.002 | 0.011 | 0.058 | 0.032 |
| `fib(30)` | 0.059 | 0.025 | 0.057 | 0.096 | 0.069 |
| 10M-step loop | 0.110 | 0.075 | 0.230 | 0.217 | 0.104 |
| Map, filter, fold over 1M | 0.093 | 0.039 | 0.085 | 0.118 | 0.082 |
| 1M array updates | 0.033 | 0.009 | 0.034 | 0.080 | 0.045 |
| Map: 200k inserts and lookups | 0.038 | 0.004 | 0.024 | 0.077 | 0.047 |
| Binary trees | 0.256 | 0.232 | 0.175 | 0.189 | 0.166 |
| 100k string appends | 0.006 | 0.120 | 0.014 | 0.163 | 0.034 |
| 200k-deep recursion | 0.011 | 0.010 | fails | fails | fails |

"Fails" means the program stops with a stack-overflow error under the default
settings.

## Peak memory (MB)

| Workload | Obfusku | Lua | Python | Ruby | Node `--jitless` |
|---|---|---|---|---|---|
| Startup | 4 | 2 | 13 | 16 | 37 |
| `fib(30)` | 4 | 2 | 13 | 16 | 37 |
| 10M-step loop | 4 | 2 | 13 | 16 | 38 |
| Map, filter, fold over 1M | 64 | 28 | 57 | 35 | 67 |
| 1M array updates | 4 | 2 | 14 | 16 | 37 |
| Map: 200k inserts and lookups | 19 | 6 | 39 | 27 | 54 |
| Binary trees | 8 | 10 | 16 | 19 | 59 |
| 100k string appends | 11 | 4 | 14 | 356 | 45 |
| 200k-deep recursion | 50 | 22 | fails | fails | fails |

## Where Obfusku is behind

| Gap to Lua | Cause |
|---|---|
| Maps, 10× | `Map` is a persistent ordered tree (`ADR-025`). The hash map `⧈` (`ADR-037`) runs the same program in 0.03 s; Lua stores its consecutive integer keys as an array. |
| Array updates, 4× | A persistent 32-way trie against a flat array. |
| `fib`, 2.4× | Each call moves a frame record and counts references to the code and its captures. |
| Map, filter, fold, 2.4× | Each element re-enters the machine from the host. |
| Loop, 1.5× | Instructions check the operand types and overflow. |
| Binary trees, 1.1× | One reference-counted allocation per node. |

The causes follow from the design and the profiler output; no change has been
measured to close them yet.

## What closed part of the gap

Seconds on the same machine:

| Workload | Before | Now | Changes |
|---|---|---|---|
| 1M array updates | 0.176 | 0.033 | in-place update of unshared collections; `⊙`, `⊕` and `#` are instructions |
| Map | 0.123 | 0.038 | in-place update; integer keys compared directly; PGO |
| 10M-step loop | 0.283 | 0.110 | direct top-level calls; `⌗` instruction; smaller call frames |
| `fib(30)` | 0.101 | 0.059 | direct calls, smaller frames, PGO |
| Binary trees | 0.372 | 0.256 | direct calls, smaller frames |

## Tried and dropped

| Change | Result |
|---|---|
| B-tree in place of the AVL tree behind `Map` | Slower on random keys (up to 35 % on reads) at node widths 7, 15 and 31. |
| Keeping the running frame's code and counters in locals of the loop | Day 9 ran 8 % slower: every call to another function reloaded them. |
