# ADR-045: Tasks and channels

## Status

Accepted.

## Context

`⇶` maps over an array and returns. Nothing could run alongside the rest of a
program, so a server handled one connection at a time.

## Forms

`⋔` a task and `≋` a channel, each with the directions of the `⌁` family. They
also name the types.

```
⋔⊕ : (∅ → a) → ⋔ ▷ a      start a task
⋔↓ : ⋔ ▷ a → a             wait for its result
≋⊕ : ⟁ → ≋ ▷ a             a channel holding up to n values
≋↑ : ≋ ▷ a → a → ∅         send, waiting while it is full
≋↓ : ≋ ▷ a → ⦰ ▷ a         receive; ⦰ once closed and empty
≋⊖ : ≋ ▷ a → ∅             close
```

## Meaning

- A task is a system thread. It gets copies of what it captures and of what is
  sent to it, as a worker of `⇶` does; a mutable cell cannot cross.
- A channel, a task, a connection and a listening port are shared, not copied,
  and are closed when the last holder lets go.
- What a task raises is raised by `⋔↓`, every time it is asked.
- Sending on a closed channel raises `☇∄`.
- When the program ends, tasks still running are cut off.

## Consequences

Tens or hundreds of tasks are cheap; tens of thousands are not. There is no
waiting on several channels at once, and tasks that all wait on each other
stay waiting. One task at a time reads or writes a connection.
