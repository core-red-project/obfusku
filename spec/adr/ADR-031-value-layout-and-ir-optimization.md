# ADR-031 — Smaller runtime values and an optimizing pass over the resolved IR

## Status
Accepted. Change 1 is implemented. Of change 2, stages 2 and 4 are implemented, stage 1 was measured and dropped, and stage 3 is pending.

## Context
Programs that do real work in loops, such as puzzle solvers, spend their time in the evaluator and the allocator. The front end is not a factor: checking a program of a few hundred lines takes under 10 ms.

**Value size.** `Value` is 40 bytes, set by `Array` (`PVec`, 32 bytes) and `Adt` (two two-word pointers plus the discriminant). Every environment slot, array element and constructor field pays it, an `Int` included. One 10-million-element `Array ▷ ⟁` holds about 400 MB; building it with `⍳` peaks near 790 MB.

**No optimization.** `ir::compile` resolves names and collapses `λ` chains, nothing else. A `⟡` on a `Bool` is a general pattern match, a saturated native is found and dispatched at run time, a `≔` allocates a frame, an outer variable is reached by walking frames, and the operand tags the checker already proved are tested again. Per loop iteration (release build, 10 million iterations): compare, call and add 77 ns; one more add 93 ns; one more call 109 ns; two `≔` bindings 143 ns.

`ADR-028` left a bytecode VM out because lookups and allocation dominated, not dispatch. Those lookups are gone: a sample of a match-heavy program now attributes about 62 % of CPU time to evaluation itself and 26 % to allocation.

## Decision
Two independent changes, in this order. Neither changes the language, the Core AST or any observable result.

**1. 16-byte `Value`.** Every payload becomes at most one word: `Array` behind one `Rc`, `Adt` a single pointer to its tag and fields, `Str`, `Bytes` and `Cell` likewise. `Int`, `Real` and `Bool` stay inline. A compile-time assertion fixes the size.

**2. Staged passes in `ir::compile`,** each a new or specialized `Node`, in this order:

1. A two-arm `⟡` on `Bool` becomes a conditional node.
2. A call to a known, unshadowed native with all its arguments becomes a direct call.
3. Operators whose operand types the checker proved become typed nodes (`Int` add, compare, and so on). This needs the checker to annotate the Core it returns.
4. `≔` and pattern binders take slots in the enclosing function's frame, and a closure captures the values it uses, so a variable is one indexed load. This is the one stage that changes how frames and closures are represented.

Each stage is kept only if it shows a measurable gain on the benchmarks in `benches/`, with identical program output.

## Alternatives Considered
**Tagged pointers or NaN boxing** (8-byte values) need `unsafe`, which the workspace forbids.

**A bytecode VM now.** It addresses dispatch more directly, but replaces the evaluator, its tail calls, traces and recursion limit at once. Stages 3 and 4 (typed operations, flat frames) are what a VM would need anyway; reconsider it after they are measured.

**Unboxed `Array ▷ ⟁`** (integer leaves) saves more memory for numeric arrays only, and doubles the paths through every array operation. It can follow change 1 if arrays remain the cost.

**Native code generation** is out of proportion to the size of the language.

## Consequences
Change 1, measured on release builds: peak memory of a fold over 10 million elements 790 MB → 329 MB and of a map 1193 MB → 502 MB; loops over arrays, records and constructors 19–23 % faster; a match-heavy program 86 s → 72 s and 459 MB → 202 MB. A constructor with fields now takes two allocations (the node and its fields), which the smaller copies more than repay in these measurements. Stage 1 showed no gain (a loop with one `Bool` `⟡` per iteration: 0.60 s before, 0.61 s after), since a binder-less match on a literal was already cheap, so it is not in the evaluator. Stage 2 is small but measurable: about 6 % on a loop around a two-argument native and 4 % on a program dominated by native calls. Stage 4 made loops with `≔`, constructors and calls 8–18 % faster and match-heavy programs about 12 % faster; 900,000 nested calls take about 6 % more memory. The members of a recursive group declared inside a function reach each other through a shared group that holds no closure, so the group is freed with the last of them; capturing each other would have formed a cycle. The gain of stage 3 is not quantified. Change 2 enlarges the evaluator, since each specialized node is another arm to keep correct. Exported types of `obfusku-runtime` (`Value`, `Adt`, `ClosureData`, `Env`) change shape.

## Related Specification
`spec/SEMANTIC_CORE.md` §13, §14.1, §20; `spec/adr/ADR-025-records-generated-operations-and-collections.md`; `spec/adr/ADR-028-ambient-shadowing-resolved-runtime-and-traces.md`.
