# ADR-039: Loops

## Status

Accepted.

## Context

Repetition was recursion only: every variable that changed had to become a
parameter of a helper function.

## Forms

```
↻ cond { body }          while
↻ { body } cond          do … while: the body runs before the first test
∀ x ← array { body }     for: x is each element in turn
```

- `body` is one or more statements: `name ≔ value`, `name ≔˚ value`, another
  loop, or an expression whose value is discarded (usually `⚙︎`). A name bound
  in the body lasts until the end of that pass.
- A loop is a statement. It stands in another loop's body, or before the rest
  of a local chain: `(n ≔˚ 0  ↻ n < 10 { n ⚙︎ n ✚ 1 }  n)`. The rest is
  required; write `∅` when there is nothing to return.
- In `↻ { body } cond` the test is part of the pass, so it sees the body's names.
- `cond` is `○`. `array` is `Array ▷ t`, evaluated once; `⍳(n)` counts from 0.
- There is no `break` or `continue`. A loop that stops early tests a flag in
  `cond`.
- A lambda that rebinds an outer mutable name inside a loop captures it with
  `˚`, as it would outside one.

## Meaning

A loop is sugar for a local function that calls itself in tail position, so it
uses no stack and adds nothing to the Core or the checker. The evaluator runs
that function as a jump in the enclosing frame, and keeps a mutable variable no
closure or `˚name` can see in the frame rather than in a cell.
