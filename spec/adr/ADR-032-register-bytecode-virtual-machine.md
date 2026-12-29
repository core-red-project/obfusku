# ADR-032: A register bytecode virtual machine

## Status

Accepted.

## Context

The runtime walked the resolved tree (`ADR-031`). A tail-recursive loop of
ten million iterations took 0.6 s, about three times CPython, because every
node was a Rust call that matched, returned a `Result` and allocated a frame
per activation. Recursion depth was Rust stack depth, so the command line ran
the interpreter on a 1 GiB stack.

## Decision

The resolved tree is lowered once to instructions over registers, and a loop
runs them.

- A function's registers are its slots (parameters and binders) followed by
  temporaries. All frames live in one value stack; a callee's parameters are
  the registers where the caller put the arguments, so a saturated call copies
  and allocates nothing.
- Frames and active `☊` handlers are explicit lists. Obfusku recursion does
  not use the Rust stack; only a native calling back into the program does.
- A `⟡` over a comparison with `◉`/`◎` arms is one compare-and-branch.
- The call trace of a `raise` is read from the frame list when it happens, so
  calls record nothing.

Semantics do not change: `SEMANTIC_CORE.md` §12 to §15 describe observable
behaviour, not the machine. No syntax is added.

## Consequences

- `env` and the tree-walking evaluator are removed; `ClosureData` holds a
  compiled prototype instead of a tree.
- The recursion limit counts frames.
- Prototypes are immutable and reference no runtime state besides top-level
  cells, which is what `ADR-036` relies on to move functions between threads.
- The last read of a register moves the value out, so a collection that flows
  through a call stays unshared and its native updates it in place. Sharing is
  decided by reference count, so an older version is never altered.
- `⊙`, `⊕` and `#` have their own instruction; a case that must raise falls
  back to the native, which words the error.
