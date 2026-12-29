# ADR-043: Running programs

## Status

Accepted.

## Context

A program could not start another one.

## Forms

`⏵`, a program, joins the `⌁` family (`GLYPH_SYSTEM_DESIGN.md` §10.2) with the
`⇅` direction of `ADR-042`: send, then receive.

```
⌁⇅⏵ : ⌘ → [⌘] → ⌭ → (⟁, ⌭, ⌭)
       program, arguments, input → exit code, output, errors
```

## Meaning

- No shell: each argument reaches the program as written.
- The call returns once the program has ended, however long that takes.
- The program inherits the current directory and the environment.
- Failing to start it, or its ending by a signal, raises
  `☇("⌁⏵", …)`. A non-zero exit code is not an error.
- Capability `run`: `false`, `true` or a list of programs. A listed name must
  match the first argument exactly.

## Consequences

The other capabilities do not reach into a started program, and a listed one
may itself run others (`git` does), so `run` is a grant of trust in each name.
Output is held in memory whole. There is no talking to a program while it runs.
