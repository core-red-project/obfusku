//! Freeing cells that only reference each other (`ADR-035`).
//!
//! Every other value is immutable, so a reference cycle can only be closed by
//! writing a cell. Written cells are remembered, and from time to time what
//! is reachable from them is examined by *trial deletion*: an allocation with
//! more references than the examined graph accounts for is held from
//! outside, and so is whatever it reaches. A cell that is neither is garbage
//! and is emptied, which lets reference counting free the rest.
//!
//! No root set is needed, and anything this does not look inside (a native's
//! captured state) reads as an outside holder: it can only keep too much.

use crate::persistent::{HashTable, MapNode, Repr, TrieNode};
use crate::value::{Adt, ClosureData, Group, NativeFn, Value};
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::{Rc, Weak};

/// Written cells to wait for before the first collection.
const FIRST_COLLECTION: usize = 1024;

/// Hashes an address by spreading it once: the default hasher resists chosen
/// keys, which allocation addresses are not.
#[derive(Default)]
struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_usize(usize::from(*byte));
        }
    }

    fn write_usize(&mut self, address: usize) {
        self.0 = (self.0 ^ address as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 ^= self.0 >> 32;
    }
}

/// Objects keyed by address.
type ByAddress<T> = HashMap<usize, T, BuildHasherDefault<AddressHasher>>;

/// What this thread must scan to find unreachable cycles.
struct Registry {
    /// Every live cell, by address.
    cells: ByAddress<Weak<RefCell<Value>>>,
    /// Collect when this many are remembered.
    next: usize,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry {
        cells: ByAddress::default(),
        next: FIRST_COLLECTION,
    });
}

/// One shared allocation that can hold references.
pub(crate) enum Handle {
    /// A mutable cell.
    Cell(Rc<RefCell<Value>>),
    /// A constructed value.
    Adt(Rc<Adt>),
    /// A closure.
    Closure(Rc<ClosureData>),
    /// The values a frame or closure captured.
    Captured(Rc<[Value]>),
    /// A recursive group.
    Group(Rc<Group>),
    /// A host function holding arguments.
    Native(Rc<NativeFn>),
    /// An array.
    Vector(Rc<Repr>),
    /// An inner node of an array.
    Trie(Rc<TrieNode>),
    /// A leaf of an array.
    Leaves(Rc<Vec<Value>>),
    /// A node of an ordered map or set.
    Tree(Rc<MapNode>),
    /// A hash map.
    Hash(Rc<HashTable>),
}

/// Applies `$f` to whichever `Rc` a [`Handle`] holds.
macro_rules! with_rc {
    ($handle:expr, $rc:ident => $f:expr) => {
        match $handle {
            Handle::Cell($rc) => $f,
            Handle::Adt($rc) => $f,
            Handle::Closure($rc) => $f,
            Handle::Captured($rc) => $f,
            Handle::Group($rc) => $f,
            Handle::Native($rc) => $f,
            Handle::Vector($rc) => $f,
            Handle::Trie($rc) => $f,
            Handle::Leaves($rc) => $f,
            Handle::Tree($rc) => $f,
            Handle::Hash($rc) => $f,
        }
    };
}

impl Handle {
    /// The object's identity.
    fn address(&self) -> usize {
        with_rc!(self, rc => Rc::as_ptr(rc).cast::<u8>() as usize)
    }

    /// References to the object.
    fn holders(&self) -> usize {
        with_rc!(self, rc => Rc::strong_count(rc))
    }

    /// The allocation behind `value`, if it can hold references.
    pub(crate) fn of(value: &Value) -> Option<Handle> {
        Some(match value {
            Value::Cell(c) => Handle::Cell(c.clone()),
            Value::Adt(a) => Handle::Adt(a.clone()),
            Value::Closure(c) => Handle::Closure(c.clone()),
            Value::Native(n) => Handle::Native(n.clone()),
            Value::Array(v) => Handle::Vector(v.shared()),
            Value::Map(m) | Value::Set(m) => Handle::Tree(m.shared()?),
            Value::Hash(m) => Handle::Hash(m.shared()),
            _ => return None,
        })
    }

    /// One handle per reference this allocation owns.
    fn edges(&self, out: &mut Vec<Handle>) {
        let values = |items: &[Value], out: &mut Vec<Handle>| {
            out.extend(items.iter().filter_map(Handle::of));
        };
        match self {
            Handle::Cell(c) => {
                if let Ok(v) = c.try_borrow() {
                    out.extend(Handle::of(&v));
                }
            }
            Handle::Adt(a) => values(&a.args, out),
            Handle::Closure(c) => {
                values(&c.args, out);
                out.push(Handle::Captured(c.captured.clone()));
                out.extend(c.group.clone().map(Handle::Group));
            }
            Handle::Captured(items) => values(items, out),
            Handle::Group(g) => out.push(Handle::Captured(g.captured.clone())),
            Handle::Native(n) => values(&n.args, out),
            Handle::Vector(repr) => repr.edges(out),
            Handle::Trie(node) => node.edges(out),
            Handle::Leaves(items) => values(items, out),
            Handle::Tree(node) => node.edges(out),
            Handle::Hash(table) => table.edges(out),
        }
    }
}

/// Remembers `cell` if what was just stored in it could lead back to it.
pub(crate) fn note_write(cell: &Rc<RefCell<Value>>) {
    let can_hold = matches!(
        *cell.borrow(),
        Value::Cell(_)
            | Value::Adt(_)
            | Value::Closure(_)
            | Value::Native(_)
            | Value::Array(_)
            | Value::Map(_)
            | Value::Set(_)
            | Value::Hash(_)
    );
    if !can_hold {
        return;
    }
    let is_due = REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        r.cells
            .insert(Rc::as_ptr(cell) as usize, Rc::downgrade(cell));
        r.cells.len() >= r.next
    });
    if is_due {
        collect();
    }
}

/// Empties every remembered cell that nothing outside can reach.
pub(crate) fn collect() {
    let mut cells = REGISTRY.with(|r| std::mem::take(&mut r.borrow_mut().cells));
    let mut graph: ByAddress<(Handle, usize)> = cells
        .values()
        .filter_map(Weak::upgrade)
        .map(|c| (Rc::as_ptr(&c) as usize, (Handle::Cell(c), 0)))
        .collect();

    let mut pending: Vec<usize> = graph.keys().copied().collect();
    let mut edges = Vec::new();
    while let Some(at) = pending.pop() {
        graph[&at].0.edges(&mut edges);
        for child in edges.drain(..) {
            match graph.entry(child.address()) {
                Entry::Occupied(mut known) => known.get_mut().1 += 1,
                Entry::Vacant(new) => {
                    pending.push(*new.key());
                    new.insert((child, 1));
                }
            }
        }
    }

    // One of the holders is the graph itself.
    pending.extend(
        graph
            .iter()
            .filter(|(_, (handle, inside))| handle.holders() > inside + 1)
            .map(|(at, _)| *at),
    );
    let mut reached: HashSet<usize, BuildHasherDefault<AddressHasher>> =
        pending.iter().copied().collect();
    while let Some(at) = pending.pop() {
        graph[&at].0.edges(&mut edges);
        for child in edges.drain(..) {
            let at = child.address();
            if reached.insert(at) {
                pending.push(at);
            }
        }
    }

    let mut emptied = Vec::new();
    for (at, (handle, _)) in &graph {
        if let Handle::Cell(c) = handle
            && !reached.contains(at)
        {
            if let Ok(mut v) = c.try_borrow_mut() {
                emptied.push(std::mem::replace(&mut *v, Value::Unit));
            }
            cells.remove(at);
        }
    }
    cells.retain(|_, c| c.strong_count() > 0);

    // Examining costs what survives each time, so wait at least that many
    // writes.
    let wait = reached.len().max(FIRST_COLLECTION);
    drop(emptied);
    drop(graph);
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        r.next = cells.len() + wait;
        r.cells = cells;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistent::{PMap, PVec};

    fn cell() -> Rc<RefCell<Value>> {
        Rc::new(RefCell::new(Value::Unit))
    }

    /// Stores in `c` a container of kind `shape` that holds `c`.
    fn tie(c: &Rc<RefCell<Value>>, shape: usize) {
        let me = Value::Cell(c.clone());
        *c.borrow_mut() = match shape {
            0 => me,
            1 => Value::adt("Box", vec![me]),
            // Long enough to fill trie leaves besides the tail.
            2 => Value::Array(PVec::from_vec(vec![me; 100])),
            _ => Value::Map((0..20).fold(PMap::new(), |m, i| m.insert(Value::Int(i), me.clone()))),
        };
        note_write(c);
    }

    #[test]
    fn a_cycle_nothing_reaches_is_freed_through_every_container() {
        for shape in 0..4 {
            let c = cell();
            tie(&c, shape);
            let probe = Rc::downgrade(&c);
            drop(c);
            assert!(probe.upgrade().is_some(), "shape {shape} is a cycle");
            collect();
            assert!(probe.upgrade().is_none(), "shape {shape} leaked");
        }
    }

    #[test]
    fn what_is_held_from_outside_is_left_alone() {
        let held = cell();
        tie(&held, 1);
        // Reached only through a value that is itself held.
        let inner = cell();
        tie(&inner, 2);
        let outer = Value::adt("Box", vec![Value::Cell(inner)]);
        collect();
        assert!(matches!(*held.borrow(), Value::Adt(_)));
        let Value::Adt(a) = &outer else {
            panic!("built as an Adt");
        };
        let Value::Cell(inner) = &a.args[0] else {
            panic!("holds a cell");
        };
        assert!(matches!(*inner.borrow(), Value::Array(_)));
    }
}
