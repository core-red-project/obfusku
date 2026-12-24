# ADR-033: 32-bit and 128-bit numbers

## Status

Accepted.

## Context

`⟁` (64-bit integer) and `⧆` (64-bit IEEE float) were the only numbers. Work
with hashes, large products or money needs wider integers and exact decimals;
binary formats need 32-bit values.

## Glyphs

A width is written as a superscript after the glyph it qualifies.

| Type | Meaning | Literal |
|---|---|---|
| `⟁³²` | 32-bit signed integer | `42³²` |
| `⟁¹²⁸` | 128-bit signed integer | `42¹²⁸` |
| `⧆³²` | IEEE-754 binary32 | `1.5³²` |
| `⧆¹²⁸` | 128-bit exact decimal | `0.10¹²⁸` |

`⟁` and `⧆` keep their meaning. A suffix applies to any integer form for the
integer types (`0xFF³²`); the float types take a decimal literal, and `⧆¹²⁸`
takes no exponent.

`⧆¹²⁸` is decimal, not binary128: a 96-bit coefficient with a scale of 0 to
28, so tenths and cents are exact and the range is about ±7.9 × 10²⁸.

## Semantics

- No implicit coercion, as in `SEMANTIC_CORE.md` §20.2: both operands of an
  operator have one type.
- `✚ ☠︎ ✱ ÷`, unary `−`, comparison, `≡` and `⍕` apply to all six numeric
  types. `⌗` applies to the three integer types.
- Integer and decimal results outside the type raise `IntegerOverflow`;
  division by zero raises `DivisionByZero`. The float types follow IEEE-754.
- A type glyph in expression position is the conversion to that type:
  `⟁(x)`, `⟁³²(x)`, `⟁¹²⁸(x)`, `⧆(x)`, `⧆³²(x)`, `⧆¹²⁸(x)`. Each accepts
  any number. Converting to an integer truncates toward zero; a non-finite
  input raises `InvalidOperation`, one out of range `IntegerOverflow`.
  Converting to a float rounds to nearest.

## Consequences

- The Core vocabulary gains four types and four literal kinds.
- The library's integer operations (`∥`, `⋆`, bit operations, `⍳`, indices)
  remain over `⟁`; convert at their boundary.
- `⧆¹²⁸` uses the `rust_decimal` crate.
