# Benchmarks

Obfusku against other languages that run bytecode on a virtual machine. Node runs
with `--jitless`, so none of the five compiles to machine code while running.

```bash
cargo build --release
python3 benches/compare/run.py
```

Programs: [`benches/compare/`](../benches/compare/), one folder per language.
Each figure is the best of five runs; times include process startup and, for
Obfusku, type checking.

Measured 2026-12-28 on an Apple M4 Pro (macOS, arm64): Obfusku 1.1.0 built with
Rust 1.101.0, Lua 5.5.1, Python 3.15.2, Ruby 3.3.1, Node 26.15.0.

## Time (seconds, lower is better)

| Workload | Obfusku | Lua | Python | Ruby | Node `--jitless` |
|---|---|---|---|---|---|
| Startup | 0.003 | 0.002 | 0.012 | 0.059 | 0.032 |
| `fib(30)` | 0.085 | 0.025 | 0.058 | 0.099 | 0.072 |
| 10M-step loop | 0.133 | 0.075 | 0.233 | 0.220 | 0.104 |
| Map, filter, fold over 1M | 0.104 | 0.040 | 0.086 | 0.118 | 0.082 |
| 1M array updates | 0.035 | 0.009 | 0.035 | 0.081 | 0.045 |
| Map: 200k inserts and lookups | 0.045 | 0.004 | 0.025 | 0.078 | 0.048 |
| Binary trees | 0.301 | 0.237 | 0.178 | 0.192 | 0.171 |
| 100k string appends | 0.007 | 0.122 | 0.015 | 0.172 | 0.034 |
| 200k-deep recursion | 0.013 | 0.010 | fails | fails | fails |

"Fails" means the program stops with a stack-overflow error under the default
settings.

## Peak memory (MB)

| Workload | Obfusku | Lua | Python | Ruby | Node `--jitless` |
|---|---|---|---|---|---|
| Startup | 4 | 2 | 13 | 16 | 37 |
| `fib(30)` | 4 | 2 | 13 | 16 | 37 |
| 10M-step loop | 4 | 2 | 13 | 16 | 37 |
| Map, filter, fold over 1M | 64 | 28 | 57 | 35 | 67 |
| 1M array updates | 4 | 2 | 13 | 16 | 38 |
| Map: 200k inserts and lookups | 19 | 6 | 39 | 27 | 54 |
| Binary trees | 9 | 10 | 16 | 19 | 59 |
| 100k string appends | 11 | 4 | 14 | 357 | 45 |
| 200k-deep recursion | 53 | 22 | fails | fails | fails |

## Where Obfusku is behind

| Gap to Lua | Cause |
|---|---|
| Maps, 11× | `Map` is a persistent ordered tree (`ADR-025`); Lua uses a hash table, and here its keys were consecutive integers, which it stores as an array. |
| Array updates, 4× | Each `⊙` is a general host call over a 32-way trie, not an instruction over a flat array. |
| `fib`, 3× | Each call moves a whole frame record and counts references to the code and its captures. |
| Map, filter, fold, 2.6× | Each element re-enters the machine from the host. |
| Loop, 1.8× | Instructions check the operand types and overflow. |
| Binary trees, 1.3× | One reference-counted allocation per node. |

The causes follow from the design and the profiler output; no change has been
measured to close them yet.

## What closed part of the gap

Before and after, same machine, in seconds:

| Workload | Before | After | Change |
|---|---|---|---|
| 1M array updates | 0.176 | 0.035 | an unshared collection is updated in place |
| Map | 0.123 | 0.045 | the same, plus integer keys compared directly |
| 10M-step loop | 0.283 | 0.133 | top-level calls no longer copy the function; `⌗` has its own instruction |
| Binary trees | 0.372 | 0.301 | the same call instructions |
| `fib(30)` | 0.101 | 0.085 | the same call instructions |
