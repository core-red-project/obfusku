# ADR-040: Profiler and debugger

## Status

Accepted.

## Context

A slow or wrong program could only be studied by editing it. Neither question
needs a construct in the language.

## Forms

```
obfusku profile <file|project> [-- args]
obfusku debug   <file|project> [-- args]
```

No new symbols. `profile` runs the program and then reports to stderr the lines
and functions its time went to, and how often each function was entered.
`debug` stops before the first line and reads commands:

| Command | Effect |
|---|---|
| `b N`, `d N` | set, remove a breakpoint on line `N` of the entry file |
| `c` | run to the next breakpoint |
| `s`, `n`, `o` | step into, step over, step out |
| `p name`, `l` | show one value, every local value |
| `bt` | show the calls that led here |
| `q` | stop the program |

An empty line repeats the last step.

## Meaning

Both are one hook the machine calls before each instruction. The loop is
compiled twice, with and without it, so an unobserved run pays nothing.

The profiler samples: a clock thread ticks every millisecond and the ticks go to
the instruction that was running, so time inside a host function counts for the
line that called it. Under the debugger values are never moved out of a register
early, so every local can still be read.

## Limits

- Workers of `⇶` are not observed; their time counts for the `⇶` line.
- The debugger stops in the entry file only.
- A line holding only a name or a literal has no instruction, so nothing stops
  there.
- Calls made by a host function (`⟐`) show no caller beyond that function.
- A program that reads standard input shares it with the debugger.
