//! Execution of the Core AST.
//!
//! Takes a *checked* [`Module`](obfusku_core::ast::Module) and runs it:
//! values, closures, `Cell`s, `Raise`/`Catch` unwinding and constant-stack
//! tail calls (`spec/SEMANTIC_CORE.md` §12–§15).
//!
//! **Why independent of the syntax crate.** By the time a program runs it is
//! fully desugared Core; there is nothing here that needs to know surface
//! syntax exists (`IMPLEMENTATION_ARCHITECTURE.md` §6, §11). That also lets
//! the tests build Core directly, with no parser in the loop.
//!
//! **Why natives are values.** Effects and combinators the language cannot
//! express are host functions wrapped as [`Value::Native`]; the evaluator
//! calls them with the same one-argument convention as closures and knows
//! nothing about what they do (`ADR-021`).
//!
//! # Pipeline inside the crate
//!
//! ```text
//! Core AST ──ir::Compiler──▶ ir::Node ──eval::eval──▶ Value
//!   (names)                  (slots, cells,   (bytecode,  (persistent data,
//!                             interned tags)   VM)         closures, natives)
//! ```
//!
//! # Map
//!
//! | Module | Role |
//! |---|---|
//! | `program` | entry points: [`evaluate`], [`evaluate_with_prelude`], … |
//! | `value` | [`Value`], closures and natives |
//! | `ir` | the resolved tree the evaluator runs |
//! | `eval` | bytecode, the virtual machine, limits, traces |
//! | `ops` | generated ordering and rendering ([`show`]) |
//! | `persistent` | immutable data structures: [`PVec`], [`PMap`], [`HMap`], [`Text`] |
//! | `variants` | constructor order and record fields, known at run time |
//! | `parallel` | `⇶`, tasks and channels, each thread working on its own copy |

#![warn(missing_docs)]
#![cfg_attr(not(test), warn(clippy::missing_docs_in_private_items))]

mod cycles;
pub mod eval;
pub mod ir;
pub mod ops;
mod parallel;
pub mod persistent;
mod program;
pub mod value;
pub mod variants;

pub use ops::show;
pub use parallel::{Host, channel, close, join, parallel_map, receive, send, set_host, spawn};
pub use persistent::{HMap, PMap, PVec, Text};
pub use program::{
    Evaluated, Fault, closure_from_core, evaluate, evaluate_with_prelude,
    evaluate_with_prelude_traced,
};
pub use value::{Adt, Group, NativeFn, NativeImpl, Value};
