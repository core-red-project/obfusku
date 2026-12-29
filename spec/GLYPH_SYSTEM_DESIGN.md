# Obfusku — Glyph System Design

<!-- Structural rationale, semantic roots, and modifier axes for Obfusku's concrete symbolic vocabulary. -->

Status: **established** — built on the frozen `SEMANTIC_CORE.md` and the
established `ABSTRACT_GRAMMAR.md`. The vocabulary here is the one
`CONCRETE_SYMBOLIC_GRAMMAR.md` (frozen) assigns concrete tokens to.

The old catalog (`src/symbols/meaning.rs`, `src/lexer/symbols.rs`) is
inventoried below as historical material only. It is not a vocabulary to
preserve. Every glyph in this document earns its place by a stated semantic
relationship to the Abstract Grammar — never by appearance alone.

---

## 0. Design principles

1. **Families and modifiers, not a dictionary.** A learner should acquire
   a small set of roots and a small set of modifier axes, then be able to
   read compositions of them they've never seen.
2. **Not every semantic concept needs a glyph.** If a construct is sugar
   over another (per `SEMANTIC_CORE.md` §16's desugaring table), it should
   normally *reuse* the family it desugars into rather than mint its own —
   the same discipline that made `if` sugar over `Match` at the semantic
   level should show up at the glyph level too. Tested per construct below,
   not assumed.
3. **The inference test, applied concretely, not just claimed.** For every
   family proposed, at least one worked example shows a *new*, previously
   unseen composition and argues whether a learner who knows the root and
   modifiers could plausibly read it. If a family can't clear this, it's
   rejected or reworked.
4. **Peers are not always modifiers of each other.** Root+modifier
   composition fits things that are genuinely variations on one concept
   (mutability of a binding). It does not fit things that are independent
   peers of equal standing (`Int` and `String` are not variants of one
   another) — those need a coherent *matched set*, not a forced
   root/modifier relationship. Both patterns are legitimate; using the
   wrong one for a given case is itself a design mistake.
5. **Historical identity is a point in a glyph's favor, not a veto on
   removing it, and not a reason to keep it if it never had real semantic
   grounding to begin with** (rule 5/6 from the brief).

---

## 1. Typography and practical constraints (real, not decorative)

- **No Unicode combining diacritics as modifiers.** Combining marks
  normalize inconsistently (NFC/NFD), behave unpredictably in terminals
  and editors, and can silently break copy/paste and equality checks.
  Every modifier proposed below is a **standalone codepoint**, positioned
  adjacent to its root, never combined into one grapheme cluster.
- **Modifiers must stay visually light.** A mark that appears on every
  mutable binding in a program cannot carry the visual weight of a
  standalone glyph, or the page turns to noise (rule 8 — no modifier
  stacking that reads as clutter).
- **Distinguishability at typical monospace sizes and common terminal
  fonts is a hard requirement**, not an aesthetic preference — a family
  whose members are only distinguishable when zoomed in has failed before
  it starts. Where this document proposes visually close variants (the
  primitive-type set, §5), it says explicitly why they stay distinguishable
  at normal size.
- **No ASCII fallbacks for symbolic operators — Obfusku is glyph-pure.**
  Every operator this document and `CONCRETE_SYMBOLIC_GRAMMAR.md` assign a
  dedicated glyph to (`✚ ☠︎ ✱ ÷ ⌗ − ¬ ∧ ∨ ⊻ ≡ ≠ ≤ ≥`, …) has no ASCII
  spelling; this is a permanent design choice, not a gap awaiting a
  table. `<`/`>` are the one pair kept as plain characters rather than
  retired in favor of a minted Unicode glyph (§8.1) — not a fallback for
  anything, since they were never displaced from anywhere; they are the
  relational family's own roots.

---

## 2. What the old catalog actually contains (authoritative source)

Pulled directly from `src/symbols/meaning.rs` and `src/lexer/symbols.rs`,
not from `LANGUAGE_SPEC.md`/grimoires, which the earlier audit already
found to have drifted from the real implementation. One more instance of
that same drift turned up here, worth naming as evidence for principle 5:
the file's own doc comments claim `Continue` is `⊕` and describe `Xor` as
`⊕` too, while the actual `register()` calls bind `Continue` to `↺` and
`Xor` to `⊻` — drift *inside a single file*, between its comments and its
own registrations. This is exactly the failure mode of accumulating
glyphs one at a time without a system holding them together, and it's
part of why this pass doesn't treat the old catalog as authoritative
vocabulary even where it's internally consistent.

The catalog has ~90 entries across type sigils, arithmetic/comparison/
logical operators (each with an ASCII alias), control-flow block pairs,
I/O, exceptions, modules, stack ops, and delimiters — organized by
*implementation category* (how the VM dispatches on them), not by any
learner-facing semantic family. That's the structural problem this
redesign exists to fix, independent of whether any individual glyph is
good.

---

## 3. Enclosure and grouping — the biggest structural finding

The old catalog has **five separate paired block delimiters**: `λ…Λ`,
`⟨…⟫` (with `⟩` for else in between), `⊂…⊃`, `⟡…⟣`, and an effectively
unclosed `☄…☊`. Each pair is a bespoke, unrelated glyph pair memorized
independently — the single clearest instance of the "vocabulary, not
family" problem named in the brief.

**This entire pattern is a symptom of a statement-oriented mental model**
(blocks that must be explicitly opened and closed) that the frozen Core
doesn't have. `ABSTRACT_GRAMMAR.md` is fully expression-oriented: a
`Lambda`'s body is just "the expression that follows," not a block
requiring a terminator. Under that grammar, most of these closing glyphs
have nothing to close *against* — there's no block, only a value.

**Resolution:**
- **No paired closing glyph for `Lambda`, `Conditional`, or single-body
  constructs.** A function's body ends where the expression ends,
  determined by ordinary precedence — the same way `a + b * c`'s parse
  needs no explicit "end of addition" marker. `Λ` is dropped entirely, not
  replaced.
- **One generic grouping/list mechanism**, reused everywhere the grammar
  needs a *delimited list of items* rather than a single trailing
  expression — `Match` arms, ADT variant lists, record fields, argument
  lists. This needs exactly two things: a light separator mark between
  items, and ordinary parenthesis-like enclosure where grouping must be
  explicit (the same role ordinary parens already play in expressions).
  No construct-specific enclosure pair is needed beyond this one, generic,
  reused shape.

**Inference test:** a learner who knows "commas separate list items,
parens group when needed" already knows how to read a `Match`'s arm list,
a variant declaration's field list, and a function call's argument list —
one mechanism, not four bespoke ones. This directly satisfies principle 2:
the old design gave `Match`, loops, and conditionals each their own
closing glyph because nothing forced the question of whether they actually
needed one; the expression-oriented Core answers that question for free.

---

## 4. Binder family

**Root: `≔`, cherry-picked from the old catalog's `Bind` ("creates
immutable binding").** Strong candidate on its own terms, independent of
history: it already reads as "defined as" in existing mathematical
convention, which is exactly `Let`'s meaning (Core §11) — not an arbitrary
shape, a borrowed one with real prior meaning.

**Modifier axis: mutability and export, as two independent light postfix
marks — not two unrelated replacement glyphs.**

```
name ≔ value              -- ordinary immutable ValueDeclaration
name ≔˚ value              -- mutable (Cell-producing) binding
name ≔⟳ value              -- exported binding
name ≔˚⟳ value             -- mutable AND exported
```

- **Mutability mark**: a new, small ring-like postfix mark (illustrated
  as `˚`, a standalone spacing character, not a combining diacritic —
  exact codepoint is Concrete Grammar work). Genuinely new, because
  nothing in the old catalog was designed to function as a light modifier
  at all — everything there is a standalone token. This is exactly the
  case principle 5/§9 anticipates: new glyphs only where the catalog
  can't supply the *role*, not just the meaning.
- **Export mark**: cherry-picked from `⟳` (`Export`) — but repositioned
  from a standalone statement-level glyph to a light postfix modifier.
  The semantic fit (outward circulation = made available elsewhere) is
  real and worth keeping; the *role* it plays changes to fit the family
  structure.

**`FunctionDeclaration` gets its own root, deliberately not a `≔`
variant** — `Abstract_Grammar.md` §2.2 makes `FunctionDeclaration` a
separate production from `ValueDeclaration` specifically so the `LetRec`
`Lambda`-only restriction is structurally enforced, and the glyph system
should preserve that visible distinction rather than paper over it with
one shared binder root.

**Root: `λ`, cherry-picked — the strongest possible historical/cultural
candidate in the entire catalog.** Directly named in the Core's own
grammar (`Lambda`), universally recognized outside Obfusku too. Kept
without its old closing partner `Λ`, per §3.

**Reserved/invalid combination:** the mutability mark cannot attach to
`λ` — a function slot in a `LetRec` group is never a `Cell` (Core §11's
restriction is exactly that recursive bindings are `Lambda`s, never
mutable cells), so `λ˚` is not a legal combination and is rejected at the
grammar level.

The export mark applies to a top-level function the same as any other
module-boundary binding. Its exact position is `λf(...): T →⟳ body` —
immediately after the return-type arrow, per `CONCRETE_SYMBOLIC_GRAMMAR.md`
§8.4 (the canonical position; see ADR-005) — never immediately after `λ`
and never before the function's name.

**Inference test:** a learner who has only ever seen `x ≔˚ 0` (a mutable
binding) and separately `f ≔⟳ …` (an exported ordinary binding) should be
able to read `y ≔˚⟳ []` correctly as "a mutable, exported binding" without
having seen that exact combination before — the two marks are independent
and their meanings don't interact.

---

## 5. Mutation: reading and rebinding a cell

- **Explicit reference-taking**, required wherever `SEMANTIC_CORE.md` §12
  needs a real handle rather than a snapshot (closures that mutate a
  captured cell, passing a cell by identity): a light prefix mark on the
  name, illustrated as a small superscript ring matching the mutability
  postfix mark's shape (`˚x`) — deliberately drawn from the *same* small
  mark used in the Binder family's mutability modifier, reused in prefix
  position rather than invented fresh, because it's the same underlying
  concept (this cell's mutable identity) appearing at a different
  grammatical position. This is principle 4 in reverse: here, two
  positions genuinely are the same concept, so they should share a mark.
- **Rebind**: cherry-picked `⚙︎` (old `Assign` — "evaluates and assigns to
  variable") for `MutRebind`. Good fit on inspection: the old catalog
  already separated `Assign` from `Bind`, which maps precisely onto the
  Core's own separation of ordinary binding (`Let`) from cell mutation
  (`MutRebind`) — a case where the old catalog's category boundary was
  already correct, just not connected to a coherent family narrative.

```
˚x ⚙︎ x ✚ 1     -- rebind x (must have been captured/declared with ˚) to x+1
```

---

## 6. Type family

### 6.1 Primitive base types — a matched set, not a root+modifier family

`Int`, `Real`, `String`, `Bool`, `Unit` are peers, not variations of one
underlying concept (principle 4) — forcing them into a root+modifier
scheme would be artificial. What they need is mutual, at-a-glance
distinguishability and, ideally, real semantic grounding rather than
imported-for-shape borrowing.

- **`Int` — keep `⟁`.** Reasonably distinct, no collision, no
  demonstrably better alternative; kept on its own footing, not because
  it's old.
- **`String` — keep `⌘`.** Same reasoning.
- **`Real` — keep `⧆`.** Visually distinct enough from `⟁` at normal size
  (different stroke count and silhouette) to survive the distinguishability
  requirement in §1.
- **`Bool` — reject `☍`, replace with a real family.** `☍` (astrological
  opposition) has no stated semantic connection to true/false anywhere in
  the old documentation — it is exactly the "here's a glyph I found"
  pattern the brief names directly. The old catalog's **`True`/`False`
  pair (`◉`/`◎`) is genuinely good** — same base circle, differentiated by
  fill state, a real minimal family. **Promote that logic to cover `Bool`
  itself**: use the unfilled circle `○` as the type, so the three form one
  coherent, inferable set: `○` (the type), `◉` (filled = true), `◎`
  (ring-only = false). This is the single strongest new family in this
  document, because it was already half-built in the old catalog and just
  needed to be completed rather than invented from nothing.
- **`Unit` — repurpose `∅`.** The old catalog spent `∅` on universal null,
  which the frozen Core rejected outright (`Optional<T>` instead — design
  draft §4). That frees a glyph with strong pre-existing mathematical
  grounding (empty set = "nothing of informational content") for exactly
  the role `Unit` needs. Not a new assignment on a whim — a freed, well-fit
  glyph finding its correct home.

**Inference test:** `○`/`◉`/`◎` — a learner seeing `◎` for the first time,
having already learned `◉` = true and `○` = the Bool type, can infer "the
other one" correctly without being told, purely from the shared circle and
the fill-state axis. This is the clearest possible demonstration of the
whole document's stated goal.

### 6.2 Generic/wrapper types — no *new* per-type sigils, but canon names are symbolic

`Array<T>`, `List<T>`, `Optional<T>`, `Result<T,E>`, `Cell<T>`, and
`Exception` are all `TypeReference`s (Abstract Grammar §5) — ordinary
named, generic types, not members of the closed primitive set, combined
via ordinary `TypeApplication` juxtaposition, the same mechanism any
user-defined generic type uses. **The old catalog's `⌬` (Array) and `⌖`
(Map) stay rejected**, and this section's finding stays an elimination of
*bespoke, one-off* sigils, not an addition — giving arbitrary individual
generic types their own dedicated glyph is still the category error §6.2
originally named.

What changes: the *names themselves*, for the wrapper types Obfusku's own
canon ships (`List`, `Optional`, and their constructors — §14), are not
free ASCII identifiers. They are part of the language's own vocabulary,
not user data, the same distinction that separates `map`/`filter`/`print`
from a user's own `positives`/`counter` (§10.2, §10.3). A user's own
`TypeDeclaration` (`Shape`, `Person`, …) is unaffected by this and may be
named in ordinary ASCII; the language *prefers*, but does not require,
that a user spell their own type and constructor names the way the
canon spells `List`/`Optional` — with short symbolic tags rather than
English words — since a mixed surface (canon symbolic, user-code
English) is legible but not the ideal this document argues for.

`ADR-044` carries this through: a built-in type is written with the glyph its
values already carry (`[t] ⊘ ⦰ ✓ ⍬ ⍭ ⧈ ˚ ☈`), and the built-in errors are
`☇ ☇÷ ☇⟁ ☇⟡ ☇∄`. The English names in this section and in the signatures
below name the concepts, not source spellings.

---

## 7. Flow family: `Match`, and what doesn't need its own glyph

**Root: a match-introducer glyph plus a light arm-separator**, replacing
the old catalog's three-part `⟡…⟢…⟣` (start/arm/end). Per §3, no closing
glyph is needed — arms are a delimited list (the generic grouping
mechanism), not a block needing a bespoke terminator. Candidate: keep the
old `⟡` as the match-introducer root (a real, recognizable shape with no
collision), keep `⟢` repurposed as the generic list-separator role from
§3 rather than a match-specific "arm" glyph — i.e., `⟢` graduates from a
one-construct glyph into the shared enclosure family's separator, used
identically for arm lists, variant lists, and field lists. Drop `⟣`
entirely (§3's finding: no closing glyph needed).

**Arm results and function types share one arrow, deliberately — not a
collision.** `→` (freed: its old role, "directs result to target
variable," is now handled entirely by the Binder family, §4) is proposed
for both a `Match` arm's result *and* a `FunctionType`'s arrow
(Abstract Grammar §5). This mirrors `SEMANTIC_CORE.md` §2's own finding
that value- and type-level application are genuinely the same operation
in different registers — arm-result and function-type arrows are both
"leads to," just in different grammatical positions, and Design Law 6
(equivalent concepts, related syntax) argues for sharing rather than
differentiating them.

### 7.1 `Conditional` gets no glyph of its own — the clearest NOTA case

`if`/`else` (Abstract Grammar §3.7) desugars entirely to a two-arm
exhaustive `Match` on `Bool` (Core §16) — and unlike `Pipe` (§8), this
surface form doesn't change reading order or add any compositional power
over what `Match` already provides; it's a pure rename. Per principle 2,
it gets **no dedicated glyphs at all** — a conditional is written using
exactly the `Match` family (§7's root and arm syntax) against the literal
`◉`/`◎` values from §6.1. This is a direct elimination of the old
catalog's `⟨`/`⟩`/`⟫` trio, not a replacement for it.

### 7.2 `Return` and `Call` — eliminated, not replaced

Neither has a place in an expression-oriented Core. `SEMANTIC_CORE.md` has
no `Return` form at all — a `Lambda`'s value *is* its body's value; there
is no mid-body early exit outside the exceptional channel (`Raise`,
already covered, §9). The old `⤶` (`Return`) is dropped with nothing to
replace it. Similarly, `Application` (Abstract Grammar §3.3) is ordinary
juxtaposition/parenthesized calling — nothing requires a prefix
"now-calling" marker before it, so `⤷` (`Call`) is dropped too. Both
eliminations follow directly from applying principle 2 rather than from
any flaw in the original shapes.

---

## 8. Pipeline family

**A real, load-bearing collision was found and resolved, not glossed
over.** Every document in this project so far used `▷` as a placeholder
for pipe/application — but the old catalog already assigns `▷` to
`GreaterThan`, with `◁` for `LessThan`. Reusing `▷` for both would be
exactly the "forces unrelated concepts into the same family" failure the
brief warns against.

**Resolution, which improves both assignments rather than just avoiding
the clash:** `<`/`>` keep their existing, already-correct mathematical
shape rather than being displaced by an exotic new glyph (principle 2's
logic applied one level further: not every concept needs a *newly
minted* symbol — `<`/`>` are outside the English lexicon already and
need no replacement). `==`/`!=`/`<=`/`>=` do not share that exemption;
per ADR-016 they are retired in favor of `≡`/`≠`/`≤`/`≥`, keeping the
relational family fully symbolic — see §8.1. This leaves `▷` — which
already visually reads as a forward/play triangle — entirely free for
**`Pipe`**, where "flowing forward" is exactly the right metaphor and a
far better semantic fit than it ever was for comparison.

```
xs ▷ filter(◈ > 0) ▷ map(◈ ✱ 2)
```

- **`◈` (pipeline-value reference)** — adopted as-is; it was already used
  as a working stand-in throughout this project's design documents, isn't
  claimed by the old catalog, and its light diamond-outline shape suits a
  mark that appears frequently inline (§1's weight requirement).
- **`•` (argument hole)** — a plain bullet, minimal weight, universally
  available, not claimed by the old catalog. Deliberately distinct in
  shape from `◈`, since `SEMANTIC_CORE.md` §8 is explicit that these are
  formally unrelated mechanisms (a hole never opens a lambda scope, a
  pipeline reference always does) — the glyphs should not look like
  variants of one root, because they aren't.

**Reserved/invalid combination:** a `StageExpression` cannot mix `•` and
`◈` referring to the same argument position — presence of `◈` anywhere in
a stage forces the expression-with-reference interpretation (Core §7)
unconditionally; `•` inside such a stage would be ambiguous about which
mechanism governs that position, and is rejected rather than given an
implicit resolution rule.

### 8.1 Relational family (ADR-016)

**Root: `<`/`>`, kept rather than reassigned — see §8.** **Modifier
axis: an "or-equal" mark, shared with the equality root rather than
invented twice.**

```
a < b      -- StrictLessThan
a > b      -- StrictGreaterThan
a ≤ b      -- LessThanOrEqual
a ≥ b      -- GreaterThanOrEqual
a ≡ b      -- Equal
a ≠ b      -- NotEqual
```

`≡`/`≠` are a peer pair (fill-state-style, mirroring `◉`/`◎`), not a
`</`>` variant — equality is not "less-or-greater," it is its own
relation. `≤`/`≥` reuse the strict roots plus the same visual
equality-bar that distinguishes `≡` from `≔`, so a learner who has seen
`<` and `≡` separately can read `≤` correctly on first encounter — the
inference test §0.3 requires.

Per ADR-014's surviving glyph-purity rule, none of `≡ ≠ < > ≤ ≥` take an
ASCII alias.

---

## 8.2 Loop family (ADR-039)

`↻` repeats while a condition holds; `∀ x ← array` repeats for each element,
`←` reading as "taken from". Neither pairs with a closing glyph: the body is
an ordinary `{ }` enclosure (§3). Both are sugar, so the Core has no loop.

## 9. Exception family

**Kept largely as history had it — this is the strongest pre-existing
semantic reasoning anywhere in the old catalog.** `☄` (`TryStart`) and `☊`
(`CatchBlock`) were justified in `grimoires/02_Philosophy_and_Symbol_
Primacy.md` as "comet and ascending node — disruption and containment,"
and that reasoning holds up on independent inspection, not just as
retroactive narrative: a comet is a genuine visual metaphor for an
unpredictable, disruptive event, and an ascending node (where a chaotic
orbit crosses back into a stable reference plane) is a strong metaphor for
"catching" that disruption back into ordinary control flow. Adopted for
`Raise`/`Catch` (Core §15) without change. `⚠` (`Throw`) is dropped as
redundant now that `☄` covers the raising side of the family directly —
one root per concept, not two overlapping ones.

`FinallyBlock` (`☋`) has no place in the frozen Core at all — there is no
`finally` construct anywhere in `SEMANTIC_CORE.md`, and inventing one now
would violate "do not add features" from the standing instructions across
this whole project. Dropped, not replaced.

---

## 10. Delimiters, literals, comments — mostly unremarkable, kept plain

Ordinary brackets/parens/commas stay ASCII, per §3's generic grouping
mechanism — there's no semantic reason to spend a Unicode glyph on
"argument separator." Block comments (`⌈…⌉`) are kept as-is: a
genuinely well-formed pair (visually related open/close shapes, no
collision, no semantic ambiguity) with nothing to fix.

---

## 10.1 `❧` — evaluated as a candidate seal glyph, not restored by default

Explicitly re-examined against §3 rather than reinstated on historical
grounds. The old framing — "end program," mandatory, no exceptions — was
proposed as a candidate for a *general* structural seal: one glyph closing
function bodies, `Match`, module regions, alike. That general version does
**not** survive: §3 already established that `Lambda` bodies, `Match`
arms, and `Conditional` need no closing glyph at all, because each has its
own natural termination signal (an expression's value, or a delimited
list's own structure). Reintroducing `❧` at that level would just be `Λ`
or `⟣` renamed — undoing §3's elimination, not extending it.

A narrower role does survive, and for a structural reason rather than
identity. `Module ::= Declaration*` (Abstract Grammar §1) has no stated
termination mechanism at all — unlike a `Lambda` body or a `Match` arm
list, a module's declaration sequence has no expression *value* to fall
back on for determining its own boundary, so a terminal marker here isn't
redundant with anything else in the grammar. **`❧` is adopted as a
mandatory, once-per-module seal**, closing `Module`'s declaration sequence
specifically — nowhere else. Its function is a completeness assertion, not
a block delimiter: a truncated or accidentally-cut-off source file becomes
a definite parse error instead of an ambiguous "maybe there were supposed
to be more declarations." This is also why it must stay mandatory rather
than optional (matching the old rule's severity, now for a stated reason
rather than ritual insistence) — an optional integrity marker isn't one;
if it's sometimes present and sometimes not, truncation and a deliberately
short module become indistinguishable.

`❧` correctly takes no modifier and joins no family — not a violation of
the family-first principle, just its proper limit. It has no peers or
variants (a "mutable seal" or "exported seal" is meaningless), so forcing
it into a family would be the same mistake in reverse: manufacturing
structure where none exists.

This reveals a small, genuine gap in `ABSTRACT_GRAMMAR.md` §1, not
previously noticed — `Module`'s production is amended minimally to state
the boundary explicitly:

```
Module ::= Declaration* Seal
```

No other production changes; this is not a reopening of the grammar, only
the precise consequence of adopting `❧` in this role.

---

## 10.2 Host-effect family — natives are a family, not four loose names

`print`, `readLine`, `readFile`, `writeFile` (ADR-010) were each a
separate English-spelled native binding, chosen individually rather than
as a family — the same "vocabulary, not system" failure §2 names for the
old catalog's enclosure pairs, just relocated to the host boundary. All
four are the same underlying thing in `SEMANTIC_CORE.md` §15.4: a
curried, arity-1 native that crosses into the host and can fail. They
get one root and two independent axes, the same shape as the Binder
family (§4).

**Root: `⌁`, new — no prior catalog entry names "the host boundary
crossing" as a concept at all**, so this is exactly the case §0
principle 5 anticipates: a new glyph only where nothing in the old
vocabulary can be repurposed for the *role*.

**Direction axis (postfix):** `↑` — value leaves the program toward the
host (an emit). `↓` — a value arrives from the host (a read).

**Medium axis (postfix, present only where the default is overridden):**
console is the unmarked default; `⌬` — freed by §6.2's rejection of the
old Array sigil, reused here for "the medium is a file," a genuine
different role from its old one, not a restoration.

```
⌁↑ : ⌘ → ∅         -- print      (emit to console)
⌁↓ : ∅ → ⌘         -- readLine   (read from console)
⌁↓⌬ : ⌘ → ⌘         -- readFile   (read a file, path in, content out)
⌁↑⌬ : ⌘ → (⌘ → ∅)   -- writeFile  (write a file, curried path then content)
⌁↓⌂ : ⌘ → List<⌘>   -- listDir   (entry names, ADR-024)
⌁↑⌂ : ⌘ → ∅         -- mkdir     (with parents, ADR-024)
⌁⍰⌬ : ⌘ → ○         -- exists    (file or directory, ADR-024)
⌁⍰⌂ : ⌘ → ○         -- isDir     (ADR-024)
⌁↓⌭ : ⌘ → ⌭         -- readBytes (ADR-024, ADR-027)
⌁↑⌭ : ⌘ → ⌭ → ∅      -- writeBytes (ADR-024, ADR-027)
⌁↑⎙ : ⌘ → ∅         -- write     (no newline, flushed, ADR-027)
⌁↓⎙ : ∅ → ⌘         -- readAll   (stdin to end, ADR-027)
⌁⍰⎙ : ∅ → ○         -- atEnd     (stdin exhausted, ADR-027)
⌁↑⎚ : ⌭ → ∅         -- write bytes to stdout (ADR-027)
⌁↓⎚ : ∅ → ⌭         -- read all of stdin as bytes (ADR-027)
⌁⍰⌖ : ∅ → ○         -- stdout is a terminal (ADR-027)
⌁↓⧗ : ∅ → ⟁         -- wall clock, ms since the Unix epoch (ADR-027)
⌁↓⧖ : ∅ → ⟁         -- monotonic clock, ns, differences only (ADR-027)
⌁↑⧗ : ⟁ → ∅         -- sleep, ms (ADR-027)
⌁↓⚀ : ⟁ → ⟁         -- random Int in 0..n (ADR-027)
⌁↓⚁ : ∅ → ⧆         -- random Real in [0, 1) (ADR-027)
⌁⊕⌬ : ⌘ → ⌘ → ∅     -- append file (ADR-027)
⌁⊖⌬ : ⌘ → ∅         -- remove file (ADR-027)
⌁⊖⌂ : ⌘ → ∅         -- remove directory tree (ADR-027)
⌁⇄⌬ : ⌘ → ⌘ → ∅     -- move (ADR-027)
⌁⧉⌬ : ⌘ → ⌘ → ∅     -- copy file (ADR-027)
⌁⍰⌭ : ⌘ → ⟁         -- size in bytes (ADR-027)
⌁⍰⧗ : ⌘ → ⟁         -- modification time, ms since epoch (ADR-027)
⌁↑⍉ : ⌘ → ∅         -- eprint    (emit to the error stream, ADR-023)
⌁↯ : ⟁ → a          -- exit      (terminate, code 0..=255, ADR-023)
⌁↓⌥ : ∅ → List<⌘>   -- arguments (program arguments, ADR-022)
⌁↓⎈ : ⌘ → Optional<⌘> -- env      (environment variable by name, ADR-022)
```

`⌥` (program arguments) and `⎈` (environment) are further medium marks
on the read direction, alongside `⌬` (file); `⍉` (error stream) is a
medium mark on the emit direction, and `↯` (terminate) a third direction.

`⌂` (directory) and `⌭` (bytes) are further medium marks, and `⍰` (query)
a fourth direction (ADR-024). `⚑` classifies arguments into `⌑`: `➤(name, Optional<Str>)` for a flag, `◇(word)` for a positional. The names are glyphs so they cannot collide with a program's own types.
`☈` introduces a user-declared exception variant (ADR-026).

ADR-027 adds direction marks `⊕` (append) `⊖` (remove) `⇄` (move) `⧉`
(copy) and media `⎙` (text stream) `⎚` (byte stream) `⌖` (terminal) `⧗`
(wall clock) `⧖` (monotonic clock) `⚀`/`⚁` (integer/real dice).

Numbers (ADR-027): `Int` `∥` abs, `⋆` pow, `⊓ ⊔ ⊗ ∼` bitwise, `⋘ ⋙`
shifts; `⊥`/`⊤` min/max for any ordered type; `Real` `√ ⌊ ⌃ ⌾ ℯ ℓ ∿ ∾ ∦
⋇ ∠ ⍥` and constants `ϖ ∞`. Text: `⇧ ⇩ ⊢ ⊣ ⍸ ⤳ ⌯ ⌮ ⍂ ⌶`. Bytes: type
`⌭`, operations spelled `⌭` + the twin glyph (`⌭# ⌭⌷ ⌭⍪ ⌭⊠ ⌭⌕ ⌭⇋ ⌭⇌ ⌭⌘
⌭⍕`).

`Str` natives (ADR-023): `⫽` split, `⫴` join, `⌫` trim, `∋` contains,
`⍴` length, `⊏` slice, `↦`/`⇝` parse Int/Real; `⍕` renders any value
(§10.7).

**Inference test:** a learner who has only seen `⌁↑` (print) and `⌁↓`
(readLine) can correctly predict that `⌁↓⌬` reads *from a file* and
`⌁↑⌬` writes *to a file* — both axes compose independently, exactly as
the Binder family's mutability/export marks do.

ADR-042 adds the media `⊶` (connection), `⊷` (encrypted connection) and `⊸`
(listening port) and the direction `⇅` (send and receive, an HTTP exchange):
`⌁⊕⊶ ⌁⊕⊷ ⌁↓⊶ ⌁↑⊶ ⌁⊖⊶ ⌁⊕⊸ ⌁↓⊸ ⌁⊖⊸ ⌁⇅`. `⊶` and `⊸` also name those types.

ADR-043 adds the medium `⏵` (a program): `⌁⇅⏵` runs one to its end.

ADR-045 gives tasks (`⋔⊕ ⋔↓`) and channels (`≋⊕ ≋↑ ≋↓ ≋⊖`) the same
direction marks on roots of their own: neither crosses the host boundary.

Host-native failures keep using the existing tagged-failure mechanism
(ADR-010) unchanged; this section only replaces the four natives'
spelling, not their typing or failure behavior.

## 10.3 Collection-combinator and List/Optional construction

**Combinators are a matched peer set, not a root+modifier family** —
`map`, `filter`, `fold` (and the smaller ambient operations,
`CONCRETE_SYMBOLIC_GRAMMAR.md` "Combinators") are independent
operations on a collection, not variations of one underlying concept
(principle 4), the same reasoning §6.1 applies to the primitive base
types.

```
xs ▷ ⟐(double)        -- map      (⟐: apply to each)
xs ▷ ⌿(isPositive)    -- filter   (⌿: keep matching)
xs ▷ ⌽(sum, 0)        -- fold     (⌽: combine down to one)
```

None of the three collide with an existing glyph or family; they are
adopted as a set rather than singly, so a learner meets them together
rather than accumulating them one at a time as unrelated vocabulary.

**`List`/`Optional` construction extends the presence/absence logic §6.1
already established for `Bool`, rather than inventing a second one.**
`Nil` and `None` are both "the closed, empty case" of their respective
type — structurally the same role `◉`/`◎` play for `Bool`. They do
**not**, however, literally share one codepoint the way `→` serves both
a `Match` arm's result and a `FunctionType`'s arrow (§7) — that arrow
reuse works because `Match`/`FunctionType` are different *grammatical
positions*, disambiguated by the parser before typing ever runs, whereas
`Nil`/`None` would be the same `Constructor` production in the same
position, resolved only afterward by inference. The implementation's
constructor registry (`obfusku-typecheck`'s `AdtRegistry`) indexes every
variant by tag spelling in one flat, module-wide table — a real,
load-bearing constraint discovered while implementing this section, not
a stylistic preference — so two different ADTs cannot register the same
tag text at all, regardless of whether a human reader could disambiguate
them by type. `⊘`/`⦰` are a visually cognate pair instead — same
"circle with a stroke through it" family, distinct codepoints — rather
than one shared glyph:

```
⊘                     -- Nil (List's closed/empty case)
⦰                     -- None (Optional's closed/empty case)
⁝(h, t)                -- Cons(h, t)
⧫(x)                  -- Some(x)
```

**Inference test:** a learner who knows `⊘` means "the empty/absent
case" for `List` can recognize `⦰` as the same *concept* for `Optional`
from the shared circle-and-stroke family, without needing to relearn
the underlying idea — the family carries the inference, the codepoint
identity doesn't have to. A learner who has seen `⁝` build up a `List`
can correctly guess that `⧫` is the "there is a value here" counterpart
to `⦰` for `Optional`, from the shared construction-gives-a-payload
pattern.

Per §6.2, these are the language's own canon names, not user data; a
user's own `TypeDeclaration` may still use English constructor names
(`Circle`, `Rectangle`), though a symbolic spelling in the same style is
preferred, not required.

## 10.4 `Result<T,E>` construction — a disjoint-outcome family, not a presence/absence one

`Result<T,E>` is the standard library's *expected*-failure channel
(`DESIGN_VISION.md` §6), an ordinary two-constructor generic ADT
consumed via pattern matching, deliberately separate from `Exception`'s
unwind mechanism. **It must not reuse `Optional`'s `⊘`/`⦰`/`⧫` family**
— `Err(e)` is not "the empty/absent case," it is a genuine alternative
outcome carrying its own payload; borrowing the presence/absence family
for it would be exactly the "found a shape, applied it to the wrong
concept" mistake this document's whole discipline exists to avoid.

**Root: `✓`/`✗`, cherry-picked for real pre-existing meaning** (the
same standard `GLYPH_SYSTEM_DESIGN.md` has held every prior root to —
`λ`, `≔`, `☄`/`☊`) — a universally recognized approval/rejection pair,
unrelated to any glyph already in this catalog, so no collision and no
manufactured shape:

```
Result t e ≔ { ✓(t) ⟢ ✗(e) }
```

`Bool`'s `◉`/`◎` (truth/falsity) and `Optional`'s `⊘`/`⦰` (presence/
absence) are each their own disjoint pair, not variants of one another;
`✓`/`✗` (successful/failed outcome) joins them as a third, independent
two-outcome family — related in *shape* (each is a minimal binary
pair), never in *meaning*:

```
Bool:      ◉ / ◎   — truth / falsity
Optional:  ⧫ / ⦰   — presence / absence
Result:    ✓ / ✗   — successful outcome / failed outcome
```

**Combinators.** Construction and pattern matching are the base surface,
the same as for `Optional`; a `map`/`andThen`/`unwrapOr`-style vocabulary
for `Optional` and `Result` is a library-content decision recorded in
`docs/ROADMAP.md`, to be made for both types together so they stay symmetric.

## 10.5 `Array<T>` combinators — two families, not one flat list

`Array<T>`'s own type is already frozen at the Core level
(`SEMANTIC_CORE.md` §9.2); what was never decided is its combinator
surface. Two findings shape this section, both load-bearing:

**`⟐`/`⌿`/`⌽` cannot be reused for `Array`.** Obfusku has no ad-hoc
overloading or higher-kinded abstraction (`SEMANTIC_CORE.md` §4's kind
model is explicit that this is a firm boundary, not a gap) — the
prelude binds one name to exactly one `Scheme`, so a single glyph can
never dispatch to a different implementation by argument type. A
family relationship between `List`'s and `Array`'s combinators can
only ever be *visual*, never a shared binding.

**§10.3's `⟐`/`⌿`/`⌽` were themselves already a matched peer set, not
a root+modifier family** — there is no shared root to extend with an
"Array" modifier in the first place (unlike `≔˚⟳`'s genuine modifier
axis). Retrofitting them into one would mean redefining already-shipped
canon for no functional gain, since sharing a token never produced real
dispatch anyway.

**Resolution: `Array` gets its own new peer set, in two families by
role, not one set of five** — `length`/`set` are not the same kind of
operation as `map`/`filter`/`fold` (a metadata query and a persistent
positional write, versus three structural transformations), and
grouping them together would repeat exactly the "vocabulary, not
system" mistake §2 named in the old catalog.

**Transformation triad — a squared-operator family**, distinct in
silhouette from `⟐`/`⌿`/`⌽`'s open shapes, chosen to communicate
`Array`'s bounded, positional structure (the one property that
actually distinguishes it from `List`, per §9.1's own resolved
distinction) rather than to merely look different:

```
⊡  map     — "apply at each position" (·, inner dot: apply)
⊟  filter  — "exclude" (−, inner minus)
⊞  fold    — "combine" (+, inner plus)
```

**Inference test:** a learner who has seen `⊞` (fold, "combine," inner
`+`) and `⊡` (map, "apply," inner `·`) can plausibly infer `⊟`
("exclude," inner `−`) without prior exposure — the family carries the
inference through the shared square silhouette plus the arithmetic
sign inside it, exactly the mechanism `≤`/`≥` already use with the
equality mark.

**Structural pair — deliberately not part of the triad above**, since
`length` and `set` are a different role (query, persistent write), not
a fourth and fifth transformation:

```
#  length : Array<T> → Int
⊙  set    : Array<T> → Int → T → Array<T>
```

`#` is the root of a cardinality/measurement family — its shape
already carries a stable count association independent of this
project, and `length` is simply its first and, for 1.0, only member;
no further members are manufactured just to justify the root. `⊙`
("a marked position with a value deposited into it") is `set`'s own
root, deliberately not visually related to `#` — a query and a write
are different operations, not two axes of one concept, so they do not
share a family the way `≔`'s mutability/export modifiers do.

`set` is persistent, matching §2's "updating a constructed value means
producing a new one" — it never mutates its `Array` argument, and is
unrelated to `Cell<T>`'s mutation mechanism (`⚙︎`), which this section
does not touch. `get` is deliberately not added: `IndexExpr` (`arr[i]`,
already shipped, `SEMANTIC_CORE.md` §9.2) already is read access:
naming a second function for the same operation would duplicate
surface without adding expressiveness. Construction and combination
(`push`, `concat`, `slice`, `range`, `replicate`, `sort`) are specified in
§10.7.

Because `Array` combinators cannot be hand-written in `.obk` source the
way `List`'s were (§9.1 rules out structural destructuring against
`Array`, so there is no `Cons`/`Nil`-style recursion to write them
against), all five are host-provided natives — see the accompanying
ADR for why this extends the native mechanism beyond the I/O boundary
it was originally scoped to.

## 10.6 Numeric conversion family — `Int ↔ Real`

`SEMANTIC_CORE.md` §20.2 forbids implicit `Int`/`Real` coercion at every
operator; §20.3 specifies the two explicit conversions that remain the
only way to cross between them. Two candidates were rejected before
settling on a new pair:

- **Reusing the primitive-type glyphs `⟁`/`⧆` as callable conversion
  names** (`⟁(x)` = "make this an `Int`") was rejected: those are fixed
  lexer tokens (`TokenKind::TyInt`/`TyReal`), permanently type-position
  only — treating them as value-level identifiers too would reopen the
  same class of lexical/grammar surgery already rejected for compound
  import paths (`ADR-018`), for a convenience, not a necessity.
- **Reusing `↑`/`↓`** (the host-effect family's direction axis, §10.2)
  was rejected on metaphor grounds, not token collision: those already
  mean "emit"/"read" for a specific, unrelated family. Reusing their
  *shape* for "widen"/"narrow" here would be exactly the "same glyph,
  different meaning" confusion this document's discipline exists to
  prevent, independent of whether the lexer could technically tell them
  apart by context.

**Root: a new diagonal-arrow pair, unclaimed by any existing family:**

```
↗ : Int → Real   — toReal, widen (Int is the exact/discrete domain; Real, the continuous one)
↘ : Real → Int   — toInt, narrow, partial per §20.3's three-way contract
```

**Inference test:** a learner who has seen `↗` (widen) can correctly
infer `↘` as its inverse without prior exposure — same diagonal axis,
opposite direction, mirroring how `≤`/`≥` share one axis and `⊘`/`⦰`
share one family without sharing one meaning.

This is deliberately a **closed, two-member family** — no third or
fourth conversion (`String↔Int`, a rounding-mode axis, etc.) is implied
by this pair, and none is added here.

---

**Widths (`ADR-033`).** A superscript `³²` or `¹²⁸` qualifies a numeric type
glyph or literal. In expression position a numeric type glyph, with or without
width, is the conversion to that type; `↗` and `↘` keep their meaning.

---

**Interfaces (`ADR-034`).** `⌬` declares an interface and `⊨` implements it:
"a structure of operations" and "this type models it".

---

**Parallel map (`ADR-036`).** `⇶`, "three streams at once".

---

## 10.7 Collections — array construction, `Map`, `Set`, rendering (`ADR-025`)

Every glyph here is an ordinary single-symbol name, curried, host-provided,
and persistent (it returns a new value and never mutates its argument).

```
Array     ⊕ push        Array<t> → t → Array<t>
          ⍪ concat      Array<t> → Array<t> → Array<t>
          ⌷ slice       Int → Int → Array<t> → Array<t>     start, length; clamped
          ⍳ range       Int → Array<Int>                    0 … n-1
          ⊠ replicate   Int → t → Array<t>
          ⍋ sort        Array<t> → Array<t>                 Ord t, stable
          ⇋ fromList    List<t> → Array<t>
          ⇌ toList      Array<t> → List<t>

Map       ⍬ empty       Map<k, v>
          ⊎ insert      Map<k, v> → k → v → Map<k, v>       Ord k, replaces
          ⊖ remove      Map<k, v> → k → Map<k, v>           Ord k
          ⌕ lookup      Map<k, v> → k → Optional<v>         Ord k
          ⊛ size        Map<k, v> → Int
          ⌸ keys        Map<k, v> → List<k>                 ascending
          ⌹ values      Map<k, v> → List<v>                 by key
          ⍇ first key   Map<k, v> → Optional<k>             Ord k, smallest; O(log n)

Set       ⍭ empty       Set<k>
          ⊌ insert      Set<k> → k → Set<k>                 Ord k
          ⊝ remove      Set<k> → k → Set<k>                 Ord k
          ∈ member      Set<k> → k → Bool                   Ord k
          ⊚ size        Set<k> → Int
          ⌻ elements    Set<k> → List<k>                    ascending

Hash      ⧈ empty       Hash<k, v>                              ADR-037
          ⧈⊎ ⧈⊖ ⧈⌕ ⧈⊛ ⧈⌸ ⧈⌹   the Map verbs, on insertion order; Ord k

⍕ render   t → Str                                          Show t
```

**Grounding.** The set-theoretic operators carry their familiar roles
(`∈` membership; `⊎`/`⊌` union-with-one, `⊖`/`⊝` difference-with-one;
`⊛`/`⊚` a counted container); `⍳` (range), `⍪` (catenate), `⌷` (index
into), `⍋` (grade up) and `⍴` (shape) come from the array-language
tradition and keep their meaning there. `⊕`/`⊠` extend the squared
operator family of §10.5 (push is "plus one", replicate is "times n").

**Why separate glyphs for `Map` and `Set`.** Obfusku has no overloading
by user-defined classes (`SEMANTIC_CORE.md` §20.2), so one name cannot
dispatch on the container type; the two containers share a representation
and a vocabulary of roles instead.

**Constraints.** `Ord k`, `Show t` and the equality of `≡` are the three
generated operations (`SEMANTIC_CORE.md` §18, §18.1): satisfied by every
type without a function-typed part, rejected statically otherwise.

## 11. Reserved/invalid combinations — consolidated

- Mutability modifier (`˚`) on `FunctionDeclaration`'s `λ` — invalid (§4).
- `•` and `◈` referring to the same argument position within one stage —
  invalid (§8).
- Export modifier on a `LocalBinding` — invalid; Core §20 only defines
  export at module-boundary declarations, and the grammar should reject
  it locally rather than silently ignore it.
- Any glyph from the closed `BaseType` set (§6.1) used where a
  `TypeReference` is grammatically required, or vice versa — these are
  different productions (Abstract Grammar §5) and shouldn't be
  interchangeable at the surface either.
- `⁝`/`⧫`/`⊘`/`⦰` used against the wrong type (`⁝`/`⊘` are `List`-only;
  `⧫`/`⦰` are `Optional`-only) — rejected as an ordinary unknown- or
  wrong-arity-constructor error from `AdtRegistry`, the same as any
  other misapplied constructor tag; not a special grammar-level rule.

---

## 12. Summary: rejected, kept, and new

| Glyph | Old meaning | Verdict | Why |
|---|---|---|---|
| `λ` | FunctionStart | **Kept** | Strongest historical/cultural fit in the catalog |
| `Λ` | FunctionEnd | **Dropped** | No block to close (§3) |
| `⟨⟩⟫` | If/Else/EndIf | **Dropped** | `Conditional` is pure sugar over `Match` (§7.1) |
| `⊂⊃` | Loop start/end | **Dropped** | Loops are sugar with a `{ }` body, not a glyph pair (§8.2) |
| `↻`, `∀`, `←` | — | **New** | While/do-while, for-each and its source (§8.2) |
| `⟡⟢⟣` | Match start/arm/end | **Partially kept** | `⟡` root kept; `⟢` graduates to generic separator; `⟣` dropped (§3, §7) |
| `☄☊` | Try/Catch | **Kept** | Genuine semantic grounding, not just aesthetic (§9) |
| `⚠` | Throw | **Dropped** | Redundant with `☄` |
| `☋` | Finally | **Dropped** | No such construct in the frozen Core |
| `⤶⤷` | Return/Call | **Dropped** | No place in an expression-oriented Core (§7.2) |
| `≔` | Bind | **Kept, as family root** | Strong pre-existing "defined as" meaning (§4) |
| `⚙︎` | Assign | **Kept, repurposed** | Correct category boundary, now connected to `MutRebind` (§5) |
| `⟳`/`⟲` | Export/Import | **`⟳` kept as modifier; `⟲` finalized for import** | Repositioned from statement to light postfix mark (§4); see `CONCRETE_SYMBOLIC_GRAMMAR.md` §14 |
| `⟁⧆⌘` | Int/Real/String | **Kept** | No collision, no better alternative, judged on their own merits |
| `☍` | Bool | **Rejected** | No stated semantic grounding — the exact "found a glyph" pattern being avoided |
| `◉◎` | True/False | **Kept, promoted** | Genuinely good existing minimal family, extended to cover `Bool` itself (§6.1) |
| `∅` | Null | **Repurposed → Unit** | Freed by rejecting universal null; strong pre-existing "nothing" grounding fits `Unit` better |
| `⌬` | Array | **Rejected as a type sigil, repurposed as effect modifier** | No bespoke-per-type sigil (§6.2); reused as the host-effect family's file-medium mark (§10.2), a different role |
| `⌖` | Map | **Rejected outright** | Category error: bespoke sigils for some generic types and not others (§6.2) |
| `▷◁` | Greater/Less-than | **Reassigned** | `▷` moves to `Pipe`; `<`/`>` kept as the relational family's own roots (§8, §8.1) |
| `==`/`!=`/`<=`/`>=` | Equal/NotEqual/LessOrEqual/GreaterOrEqual | **Symbolized** | `≡`/`≠`/`≤`/`≥` — relational family completed, glyph-purity extended to comparison (ADR-016, §8.1) |
| `→` | Arrow (assignment target) | **Kept, repurposed** | Freed by the Binder family; reused for `Match`-arm/function-type arrow (§7) |
| `◈`, `•` | — | **New** | No prior catalog role exists for a light inline reference/hole mark (§8) |
| `⌁` | — | **New** | No prior catalog role for "the host boundary" as a concept; root of the effect family (§10.2) |
| `↑`, `↓` | — | **New** | Effect-family direction axis (§10.2) |
| `⟐`, `⌿`, `⌽` | — | **New** | Collection-combinator set, replacing `map`/`filter`/`fold` (§10.3) |
| `⊘`, `⦰` | — | **New, cognate pair** | `Nil` (`List`), `None` (`Optional`) — same visual family, distinct tags (§10.3) |
| `⁝`, `⧫` | — | **New** | `Cons` (`List`), `Some` (`Optional`) construction (§10.3) |
| `✓`, `✗` | — | **New, disjoint-outcome pair** | `Ok`/`Err` construction for `Result<T,E>` — peer family to `◉`/`◎` and `⊘`/`⦰`, never sharing meaning with either (§10.4) |
| `⊡`, `⊟`, `⊞` | — | **New, squared-operator triad** | `Array` `map`/`filter`/`fold` — deliberately not `⟐`/`⌿`/`⌽`, no shared binding is possible (§10.5) |
| `⍷` | — | **New** | whether a value is in an `Array`: `∈`, underlined for the ordered sequence; `[t] → t → ○`, `Eq t`, stops at the first match |
| `#`, `⊙` | — | **New, unpaired** | `Array` `length`/`set` — different role from the transformation triad, not visually related to each other either (§10.5) |
| `↗`, `↘` | — | **New, cognate pair** | `Int→Real`/`Real→Int` explicit conversion — deliberately not `⟁`/`⧆` (fixed type-position tokens) nor `↑`/`↓` (already claimed by the host-effect family) (§10.6) |
| `˚` (mutability), postfix `⟳` role | — | **New / repositioned** | No modifier-role precedent in the old catalog at all (§4) |
| `○` (Bool type) | — | **New, minimal extension** | Completes an already-good existing pair rather than inventing from nothing (§6.1) |

---

## Verdict

This was a candidate glyph system at the time this section was written,
not a locked one — several exact codepoints (the mutability mark, the
argument-hole mark's final shape, short names for generic wrapper types)
were explicitly left to a Concrete Symbolic Grammar pass. That pass has
since happened: `CONCRETE_SYMBOLIC_GRAMMAR.md` §20 records the
mutability mark and argument-hole codepoints as resolved (`˚`, `•`), and
`List`/`Optional` are implemented under their full spelled names with
symbolic constructors (§10.2/§10.3 above). `Array`/`Result`/`Cell`
naming is a separate, still-open stdlib-content question now, not a
leftover from this document. What's fixed here is the
*architecture*: fewer
roots, real modifier axes, one generic enclosure mechanism instead of
five bespoke ones, and — per the added instruction this round — a
demonstrated willingness to eliminate a glyph entirely (`Return`, `Call`,
`Conditional`'s trio, `Finally`) rather than assign one out of habit. The
next document downstream should be the Concrete Symbolic Grammar: exact
codepoints and rendering — not another semantics or grammar pass. (ASCII
fallbacks, mentioned here in an earlier draft, are not part of that
handoff — see §1: Obfusku is glyph-pure, by design, not by omission.)

---

*Last updated: 2026-12-29*

