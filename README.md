# Obfusku

![Obfusku banner](docs/assets/obfusku-banner.png)

![Version](https://img.shields.io/badge/version-2.0.0-blue)
![License](https://img.shields.io/badge/License-MIT-green)
[![CI](https://github.com/core-red-project/obfusku/actions/workflows/ci.yml/badge.svg)](https://github.com/core-red-project/obfusku/actions/workflows/ci.yml)
![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey)
![MSRV](https://img.shields.io/badge/MSRV-1.101-orange)
[![crates.io](https://img.shields.io/crates/v/obfusku-cli)](https://crates.io/crates/obfusku-cli)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2)](https://discord.gg/h3hhNY8VTE)
[![Patreon](https://img.shields.io/badge/Patreon-SxnnysideProject-F96854)](https://www.patreon.com/SxnnysideProject)

<p align="center">
  <strong>Symbolic Primacy ✦ Strict Hindley-Milner ✦ Tail-Call Optimized</strong><br>
  <em>An esoteric programming language where symbols embody meaning and ritual execution defines semantics.</em>
</p>

<p align="center">
  <a href="#about">About</a> ✦
  <a href="#features">Features</a> ✦
  <a href="#installation">Installation</a> ✦
  <a href="#usage">Usage</a> ✦
  <a href="#architecture">Architecture</a> ✦
  <a href="#contributing">Contributing</a>
</p>

---

## About

**Obfusku** is an esoteric programming language where symbols carry semantic primacy rather than serving as syntactic shortcuts.

Obfusku investigates symbolic purity in programming language design. Rather than layering keywords on top of ASCII syntax, it grounds computation in immutable Core semantics: curried functions, algebraic data types, tail-call optimization, and sound Hindley-Milner type inference.

Source code is tokenized with multi-byte Unicode preservation, parsed into surface AST, desugared into frozen Core AST, verified through strict Hindley-Milner inference, and executed by a register bytecode virtual machine.

### Philosophy

> _"Symbols do not merely represent operations—they embody semantics."_

Part of the Core Red Project realm within the Sxnnyside Project ecosystem.

## Features

- **Symbol Primacy & Concrete Grammar**: Computation is expressed through a frozen symbolic alphabet (`λ`, `≔`, `⟡`, `⟢`, `▷`, `☄`, `☊`, `❧`) where glyphs embody semantic primacy rather than acting as ASCII cosmetic sugar.
- **Principal Hindley-Milner Type Inference**: Sound, complete Algorithm W inference engine with parametric polymorphism, polymorphic generalization under value restriction, and explicit monomorphic annotations when desired.
- **First-Class Algebraic Data Types**: Custom sum types with named constructor functions, recursive self-referential types (`⊘ ▷ t`), and parameterized generic variants.
- **Static Pattern Exhaustiveness**: High-assurance pattern matching compiler that statically verifies matrix coverage over constructors, literals, booleans (`◉`/`◎`), and wildcards (`_`), rejecting non-exhaustive branches before runtime.
- **Constant-Stack Tail-Call Optimization (TCO)**: Trampoline-based evaluation runtime eliminating call stack growth on self and mutual tail calls, enabling unbounded recursive computations.
- **Scoped Mutability & Explicit Reference Capture**: Immutable-by-default architecture with explicit mutable cells (`≔˚`), in-place rebind operations (`⚙︎`), and strict lexical closure capture sigils (`˚`).
- **Loops and Tuples**: `↻ cond { … }`, `↻ { … } cond` and `∀ x ← xs { … }`, running as jumps without stack growth; unnamed `(a, b)` products as values, types and patterns.
- **Dynamic-Extent Exception Architecture**: Structured, unwinding error model built around an open `☈` ADT that programs extend with typed variants (`☈`), featuring clean `☄` (raise) and `☊` (catch) expression semantics.
- **Records and Generated Operations**: Record field access (`p.x`) and persistent update (`p.{x: v}`); equality, ordering (`<`, `⍋`) and rendering (`⍕`) are generated for every type without function parts and checked through generic functions.
- **Collections**: lists (`⊘`), a persistent array (`[t]`; 32-way trie: O(log n) get/set/push), and ordered persistent maps (`⍬`) and sets (`⍭`), with construction, slicing, sorting and conversion natives.
- **Ambient Functional Prelude**: Zero-dependency standard library (`stdlib.obk`) providing inductive collections (`⊘ ▷ t`) and verified higher-order combinators (`map`, `filter`, `fold`) out of the box, visible to every module.
- **Sandboxed Capability I/O**: Host interface providing console streaming (`print`), terminal input (`readLine`), and path-validated filesystem primitives (`readFile`, `writeFile`) scoped securely to entry directory roots.
- **Networking**: TCP and TLS connections (`⌁⊕⊶`, `⌁⊕⊷`), listening ports (`⌁⊕⊸`) and an HTTP client (`⌁⇅`), granted by the `net` capability.
- **Tasks and channels**: `⋔⊕` starts a task on its own thread and `≋` channels carry values between tasks.
- **Programs**: `⌁⇅⏵` runs another program without a shell, granted by the `run` capability.
- **Deterministic Formatter**: Dedicated `obfusku-fmt` engine that canonizes source layout, operator precedence spacing, and semantic indentation with strict roundtrip fidelity.
- **Profiler and Debugger**: `obfusku profile` samples where the time goes; `obfusku debug` steps with breakpoints, locals and the call chain.
- **Language Server Protocol (LSP)**: Dedicated `obfusku-lsp` server providing real-time syntax and type diagnostics for editor integrations over JSON-RPC.
- **Multi-Crate Workspace Architecture**: Strict separation of concerns across 8 decoupled workspace crates (`core`, `diagnostics`, `syntax`, `typecheck`, `runtime`, `fmt`, `lsp`, `cli`) forming an acyclic dependency graph.

## Installation

### Quick Install (Linux & macOS)

```bash
curl -fsSL https://raw.githubusercontent.com/core-red-project/obfusku/main/install.sh | bash
```

### Quick Install (Windows PowerShell)

In PowerShell, run:

```powershell
irm https://raw.githubusercontent.com/core-red-project/obfusku/main/install.ps1 | iex
```

### Pre-built Binaries

Download standalone executables directly from [GitHub Releases](https://github.com/core-red-project/obfusku/releases):

- **Linux (x86_64)**: `obfusku-linux-x86_64` & `obfusku-lsp-linux-x86_64`
- **macOS (Apple Silicon / ARM64)**: `obfusku-macos-aarch64` & `obfusku-lsp-macos-aarch64`
- **Windows (x86_64)**: `obfusku-windows-x86_64.exe` & `obfusku-lsp-windows-x86_64.exe`

On Linux/macOS, make the binary executable and move it into your `PATH`:

```bash
chmod +x obfusku-<target>
sudo mv obfusku-<target> /usr/local/bin/obfusku
```

### Via Homebrew (macOS & Linux)

```bash
brew tap sxnnyside-project/tap
brew install obfusku
```

### Via Cargo (crates.io or Git)

Install directly from crates.io:

```bash
cargo install obfusku-cli
cargo install obfusku-lsp
```

Or install the latest commit from source:

```bash
cargo install --git https://github.com/core-red-project/obfusku.git obfusku-cli
cargo install --git https://github.com/core-red-project/obfusku.git obfusku-lsp
```

### Build from Source

```bash
git clone https://github.com/core-red-project/obfusku.git
cd obfusku
cargo build --release -p obfusku-cli
```

This produces a standalone `obfusku` executable at `target/release/obfusku`. Place it on your `PATH` and everything below uses `obfusku` directly, with no further dependency on Cargo, the Rust toolchain, or this repository.

## Usage

Every command below accepts either a single `.obk` file or an Obfusku Project directory (one containing `obfusku.toml`) — a bare file needs no manifest at all.

```bash
# Run a program or a Project
obfusku run spell.obk
obfusku run my-project/

# Pass arguments to the program (read with ⌁↓⌥, environment via ⌁↓⎈)
obfusku run spell.obk -- --depth 10

# Write a standalone executable (interpreter + sources)
obfusku bundle my-project/ -o ouroboros

# See where the time goes, or step through with breakpoints
obfusku profile spell.obk
obfusku debug spell.obk

# Type-check without running
obfusku check spell.obk

# Format source code
obfusku fmt spell.obk

# Certify a Project as a valid, distributable Source Artifact
obfusku build my-project/

# Interactive REPL
obfusku repl
```

A Project directory needs an `obfusku.toml`. The smallest one names the entry module; `format = 2` also declares what the program may use and what it depends on:

```toml
format = 2

[project]
name = "ouroboros"
version = "0.1.0"

[entry]
module = "main"

[capabilities]          # absent means everything is allowed
console = true
fs = "project"
args = true
net = "client"          # false, "client" or "all" (listen too)
run = ["git"]           # false, true or the programs it may start

[dependencies]
utils = { github = "owner/repo", tag = "v1.2.0" }
```

`obfusku fetch` pins git dependencies in `obfusku.lock`; `run` never uses the network. A denied capability is reported by `obfusku check` before the program runs. See [`spec/adr/ADR-029-manifest-format-2-capabilities-and-dependencies.md`](spec/adr/ADR-029-manifest-format-2-capabilities-and-dependencies.md) and `examples/project/` for a complete, runnable Project.

## Architecture

For a detailed breakdown of components, data flow, and design constraints, see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

```
obfusku/
├── crates/
│   ├── obfusku-core/         # Core AST & frozen semantic types
│   ├── obfusku-diagnostics/  # Spans, diagnostics, SourceMap
│   ├── obfusku-syntax/       # Lexer, parser, surface AST, desugaring
│   ├── obfusku-typecheck/    # Hindley-Milner type inference & exhaustiveness
│   ├── obfusku-runtime/      # Bytecode compiler and virtual machine
│   ├── obfusku-fmt/          # Canonical source code formatter
│   ├── obfusku-lsp/          # Language Server Protocol (LSP) daemon
│   └── obfusku-cli/          # CLI interface, stdlib, REPL
├── examples/                 # Executable canonical example suite
└── spec/                     # Formal normative language specifications & ADRs
```

## Contributing

Contributions are accepted. See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

Before contributing, read the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

This project is licensed under **MIT License** — see the [LICENSE](LICENSE) file for details.

---

<p align="center">
  <strong>Obfusku</strong> — A Core Red Project<br>
  <em>&copy; 2026 Sxnnyside Project</em>
</p>
