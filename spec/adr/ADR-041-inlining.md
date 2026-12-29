# ADR-041: Copying small functions into their callers

## Status

Accepted.

## Context

The profiler (`ADR-040`) shows real programs spending much of their time
entering functions of one or two operations.

## Decision

A top-level function is compiled again at a call that gives it all its
arguments, when it is small (64 Core expressions, counting what it copies in
turn) and makes no closure, recursive group, cell or handler of its own. A
recursive function never qualifies. Imported and prelude functions are not
copied.

The copy sees its parameters, its own names and the top-level names as they
were where it was written, never the caller's. Arguments are evaluated first,
left to right, as for a call.

## Consequences

- No observable difference in values or order. Call traces still name a copied
  function: each proto records which instructions came from where.
- A copied call uses no frame, so it does not count towards the recursion
  limit.
- `profile` counts no entries for a copied function; its time is its caller's,
  on its own lines.
- `debug` compiles without copying, so stepping follows the source.
