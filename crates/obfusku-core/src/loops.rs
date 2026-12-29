//! Loops (`ADR-039`) reach the Core as a local function; the evaluator knows it
//! by this name and runs it as a jump.

/// The name of a loop's function. No source name can spell it.
pub const LOOP: &str = "$loop";

/// The array length a `∀` asks for: `#` under a name no program can redefine.
pub const LENGTH: &str = "$length";
