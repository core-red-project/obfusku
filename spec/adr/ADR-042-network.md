# ADR-042: Network

## Status

Accepted.

## Context

A program could reach nothing beyond its own machine.

## Forms

Four glyphs join the `⌁` family (`GLYPH_SYSTEM_DESIGN.md` §10.2): `⊶` a
connection, `⊷` an encrypted one, `⊸` a listening port, and `⇅` an HTTP
exchange. `⊶` and `⊸` also name the types of what they open.

```
⌁⊕⊶ : ⌘ → ⟁ → ⊶          connect (host, port)
⌁⊕⊷ : ⌘ → ⟁ → ⊶          connect over TLS
⌁↓⊶ : ⊶ → ⟁ → ⌭          read at most n bytes; empty once the peer has closed
⌁↑⊶ : ⊶ → ⌭ → ∅          send all of it
⌁⊖⊶ : ⊶ → ∅              close
⌁⊕⊸ : ⌘ → ⟁ → ⊸          listen (address, port)
⌁↓⊸ : ⊸ → ⊶              wait for the next connection
⌁⊖⊸ : ⊸ → ∅              stop listening
⌁⇅  : ⌘ → ⌘ → ⍬ ▷ ⌘ ▷ ⌘ → ⌭ → (⟁, ⍬ ▷ ⌘ ▷ ⌘, ⌭)
      method, URL, headers, body → status, headers, body
```

## Meaning

- A failure raises `☇("⌁⊶", …)`.
- Connecting, reading and sending each wait at most 30 seconds. Waiting for a
  connection to accept has no limit.
- `⌁⇅` speaks HTTP/1.1 to `http` and `https` URLs, one connection per call.
  Response header names are lowercased and repeated ones joined by `, `. It
  does not follow redirects or decompress. A response is at most 256 MiB.
- TLS is `rustls`, trusting the certificate authorities the operating system lists.
- Capability `net`: `false`, `"client"` (connect, `⌁⇅`) or `"all"` (listen
  too). As for the others, an undeclared key in `[capabilities]` is denied.
- A `⊶` or `⊸` belongs to the thread that opened it, so a `⇶` worker cannot use
  its caller's.

## Consequences

A server handles one connection at a time until the language has tasks.
