# ADR-044: The language's own words become glyphs

## Status

Accepted. Replaces the English spellings used by earlier records.

## Context

Values were built with glyphs and typed with words: `✓(x)` had the type
`Result`.

## Decision

A built-in type is written with the glyph its values already carry, the empty
one where there is one.

| Was | Is |
|---|---|
| `Array ▷ t` | `[t]` (`[]` where `⊨` names the type) |
| `List`, `Optional`, `Result` | `⊘`, `⦰`, `✓` |
| `Map`, `Set`, `Hash`, `Cell` | `⍬`, `⍭`, `⧈`, `˚` |
| `Exception` | `☈` |
| `Failure`, `InvalidOperation` | `☇`, `☇∄` |
| `DivisionByZero`, `IntegerOverflow`, `NonExhaustiveMatch` | `☇÷`, `☇⟁`, `☇⟡` |
| `"IOError"`, `"NetworkError"`, `"ProcessError"` | `"⌁⌬"`, `"⌁⊶"`, `"⌁⏵"` |
| `"PermissionDenied"`, `"EOF"` | `"⌁⊘"`, `"⌁∅"` |

`☇` is one new glyph, a built-in error; the mark after it says which.

Printed values follow: `⍬[k ↦ v]`, `⍭[a, b]`, `⧈[k ↦ v]`.

## Consequences

The old words are ordinary names now, free for a program to declare, and a
program that used them for the built-ins no longer checks.
