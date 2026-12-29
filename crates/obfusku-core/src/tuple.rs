//! Tuples (`ADR-038`): a built-in one-variant type for each length, shared by
//! the parser and the checker.

/// The most elements a tuple has.
pub const MAX_TUPLE: usize = 8;

/// The name of the type, and of its only constructor, for tuples of `arity`
/// elements: `(,)` for pairs. No source name can spell it.
#[must_use]
pub fn tuple_tag(arity: usize) -> String {
    format!("({})", ",".repeat(arity.saturating_sub(1)))
}
