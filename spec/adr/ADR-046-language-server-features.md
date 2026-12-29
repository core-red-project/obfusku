# ADR-046: What the language server answers

## Status

Accepted.

## Context

The server only published diagnostics, so an editor extension formatted
through a temporary file and could show neither types nor definitions.

## Decision

Besides diagnostics it answers formatting, document and workspace symbols, go
to definition, references, rename, hover, inlay hints, semantic tokens,
completion and folding. The answers come from `obfusku-cli`'s `editor` module
and pipeline; the server only translates positions.

- A diagnostic of an imported module is published on that module's file, and
  also marked on the first line of the importer. An open file reports its own.
- Rename only touches what nothing outside the file can name: parameters,
  locals and unexported bindings. It refuses a new name already used in the
  file, rather than reason about capture.
- Completion offers ambient, imported and file names, the locals in scope and
  the glyphs under an ASCII word each (`lambda`, `match`). While the file does
  not parse, the scope is read from a repair of the buffer around the cursor;
  if none parses, locals are left out rather than guessed.
- Every answer reads other modules as the editor holds them, saved or not, and
  a change to any open document has all of them checked again.
- Workspace symbols cover each workspace folder and the Project of every open
  document.
- Every other answer needs a buffer that parses. The outline keeps its last
  readable version while it does not.
- A request the server does not offer is answered `MethodNotFound`.
- `obfusku test --json` prints one object, so an editor's test panel does not
  scrape text: `{"ok","passed","failed","tests":[{"file","ok","ms",
  "timed_out","message"}]}`. A test is a file (`ADR-030`).

## Consequences

Names inside type annotations, record fields and built-ins have no definition
to go to, and types and constructors cannot be renamed. Completion of record
fields, signature help and quick fixes need a parser that recovers from
unfinished code or diagnostics that carry corrections. A debug adapter is left
for later.
