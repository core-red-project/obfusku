# ADR-037: Hash maps

## Status

Accepted.

## Context

`Map` is a persistent ordered tree (`ADR-025`). With 200,000 integer keys,
inserting and then looking up each one takes 33 to 38 ms in the tree and about
5 ms in a hash table of the same values; in that program the tree is nearly all
of the run time. Making its nodes wider (a B-tree) was slower on random keys.

`Map` cannot become a hash table underneath: `⌸` and `⌹` list in key order and
`⍇` returns the smallest key, which programs use as a priority queue.

## Glyph

`⧈` ("a box of slots") names the container. Alone it is the empty hash map;
before a `Map` verb it is that operation on a hash map, so the verbs are
learned once (the composition of `GLYPH_SYSTEM_DESIGN.md` §10.2).

```
⧈     empty    Hash ▷ k ▷ v
⧈⊎    insert   Hash ▷ k ▷ v → k → v → Hash ▷ k ▷ v
⧈⊖    remove   Hash ▷ k ▷ v → k → Hash ▷ k ▷ v
⧈⌕    lookup   Hash ▷ k ▷ v → k → Optional ▷ v
⧈⊛    size     Hash ▷ k ▷ v → ⟁
⧈⌸    keys     Hash ▷ k ▷ v → List ▷ k
⧈⌹    values   Hash ▷ k ▷ v → List ▷ v
```

There is no `⧈⍇`: a hash map has no smallest key without looking at all of
them, and `Map` is the container for that.

## Semantics

- Persistent, like every collection: an operation returns a new value and no
  earlier value changes.
- `⧈⌸` and `⧈⌹` list in **insertion order**. Replacing the value of a key
  keeps its place; a key removed and inserted again goes last. The order never
  depends on a hasher or a machine.
- Keys need what `Map` keys need (the generated order), and two keys are the
  same key exactly when `≡` says so: `-0.0` and `0.0` are one key, and so is
  every `NaN`.
- `≡` and `<` between hash maps compare their entries in key order, so two maps
  with the same bindings are equal however they were built.

## Representation

A hash index over a vector of entries in insertion order, behind one reference
count. A removal leaves a gap, and the entries are compacted when gaps
outnumber them. It is built on the standard library's table; no new dependency.

## Consequences

Measured end to end, inserting and then looking up every key, in seconds:

| Keys | `⧈`, consecutive | `Map`, consecutive | `⧈`, scattered | `Map`, scattered |
|---|---|---|---|---|
| 200,000 | 0.03 | 0.04 | 0.03 | 0.05 |
| 1,000,000 | 0.24 | 0.20 | 0.25 | 0.30 |
| 3,000,000 | 0.86 | 0.64 | 0.87 | 1.32 |

- A large `Map` filled and read in key order touches neighbouring nodes and
  beats the hash map, which scatters every key. The hash map also takes 1.3 to
  2 times the memory: it holds each key twice.
- Insert, remove and lookup are O(1) on average when the map is not shared,
  which is the case when each version replaces the last.
- **An update to a shared hash map copies all of it, O(n).** A program that
  keeps old versions, as a backtracking search does, should use `Map`, whose
  updates copy O(log n).
- Keys chosen to collide can make lookups slow unless the hasher is seeded per
  process. It is seeded: order does not come from the hash, so results stay the
  same across runs.
- `⇶` copies hash maps between threads, `⍕` renders them, and the cycle
  collector looks inside them, as with `Map`.
- There is no hash set; `Hash ▷ k ▷ ◎` serves until a program needs more.

## Rejected

| Alternative | Why |
|---|---|
| Hash trie (HAMT), persistent at O(log n) | Its listing order follows the hash, and keeping insertion order needs a second structure; it is also slower than a flat table. |
| `Map` with a hash index beside the tree | Every insert pays for both. |
| Hash order for listing | Output would vary between runs. |
