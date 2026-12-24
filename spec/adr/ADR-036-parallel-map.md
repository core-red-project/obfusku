# ADR-036: Parallel map

## Status

Accepted.

## Context

Programs could use one core only. Values are reference counted without atomic
operations, and making every program pay for atomics to share them is not
worth it.

## Glyph

`⇶` ("three streams at once"), an ambient function:

```
⇶ : (a → b) → Array ▷ a → Array ▷ b
```

## Semantics

- `⇶(f)(xs)` is the array of `f` applied to each element, in the order of
  `xs`. Applications may run at the same time on different threads.
- Each thread works on its own copy of `f`, of everything it can reach and of
  its elements, so no thread can observe another.
- A mutable cell cannot be copied without changing what a write means: if one
  is reachable from `f` or `xs`, `⇶` raises `InvalidOperation`.
- If any application raises, `⇶` raises what the lowest-indexed one did.
- Effects such as console output happen in no defined order between elements.
- `⇶` inside `f` runs one element after another.

## Consequences

- The result never depends on the number of cores.
- Copying has a cost: `⇶` pays off when each element is substantial work.
- There are no tasks, channels or shared state.
