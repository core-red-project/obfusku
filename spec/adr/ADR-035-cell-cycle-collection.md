# ADR-035: Collecting cycles through mutable cells

## Status

Accepted.

## Context

Memory is reference counted. Values are immutable except cells, so a cycle
needs a write to a cell, and once closed it was never freed.

## Decision

Cells written with a value that can hold references are remembered weakly.
When enough have accumulated, the graph reachable from them is examined by
trial deletion: an allocation with more references than the graph accounts
for is held from outside, as is all it reaches. Remembered cells reached by
nothing outside are emptied, and reference counting frees the rest.

## Consequences

- No root set, no write barrier beyond cell writes, no `unsafe`.
- Conservative: what the collector does not look inside, such as state a host
  function captured, can only cause something to be kept.
- A pause examines what is reachable from written cells. The next one waits
  for as many new cells as survived, at least 1024, so the cost per write
  stays constant on average.
