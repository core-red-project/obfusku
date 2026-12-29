# ADR-038: Tuples, and `(` or `[` at the start of a line

## Status

Accepted.

## Context

A pair needed a declared type (`Walk ≔ (Array ▷ ○, ○)`), and programs declared
many of them for values that live for one call. Separately, because newlines
did not count, a line starting with `[` or `(` continued the expression above
it, which reads as a new one.

## Tuples

```
value     (a, b)          two to eight elements
type      (⟁, ⌘)
pattern   (x, y)
```

- `(a)` is still grouping; there is no one-element tuple.
- A tuple is an ordinary one-variant type per length: it is matched with `⟡`,
  compared and ordered element by element, rendered `(1, "a")`, and may be a
  `Map` key.
- There is no positional access and no destructuring binding; `⟡` takes a
  tuple apart.
- A declared product (`Pair ≔ (⟁, ⟁)`) is a different type from the tuple
  `(⟁, ⟁)`, as two declared types are from each other.

## Line starts

A `(` or `[` that begins a line does not call or index the expression before
it. Everywhere else newlines still do not count: a line starting with an
operator, `▷` or `.` continues, and so does anything inside an open bracket.

```
f(1,          -- one call: the bracket is open
  2)
x ≔ a
[1, 2]        -- not `a[1, 2]`
```

A call or index split between the callee and its bracket no longer parses as
one; write the bracket on the callee's line.
