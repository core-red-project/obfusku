//! The runtime's persistent (immutable, structure-sharing) data structures.
//!
//! **Why persistent.** Obfusku values are immutable, and evaluating a
//! variable *clones* its value. If a clone of a 100 000-element array copied
//! the elements, every read would be O(n). These structures make a clone a
//! reference-count bump and an "update" return a new version that shares
//! everything it did not touch, so the old version stays valid for free
//! (`ADR-025`, `ADR-024`).
//!
//! | Type | Structure | Costs |
//! |---|---|---|
//! | [`PVec`] | 32-way trie with a tail buffer | `get`, `set`, `push` O(log₃₂ n) |
//! | [`PMap`] | AVL tree with path copying | `get`, `insert`, `remove` O(log n) |
//! | [`HMap`] | hash table, copied when shared (`ADR-037`) | `get`, `insert`, `remove` O(1) |
//! | [`Text`] | rope, flattened lazily | `✚` O(1); one O(total) flatten on first read |
//!
//! They are `Rc`-based, so a value never crosses threads as it is: `parallel` copies
//! it (`ADR-036`, `ADR-045`).

mod hash;
mod map;
mod text;
mod vector;

pub use hash::HMap;
pub(crate) use hash::Table as HashTable;
pub(crate) use map::Node as MapNode;
pub use map::PMap;
pub use text::Text;
pub(crate) use vector::Node as TrieNode;
pub use vector::PVec;
pub(crate) use vector::Repr;
