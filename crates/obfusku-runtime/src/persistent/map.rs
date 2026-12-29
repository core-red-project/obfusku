//! [`PMap`]: the persistent ordered map behind `Value::Map` and
//! `Value::Set` (`ADR-025`).

use crate::cycles::Handle;
use crate::ops::cmp_total;
use crate::value::Value;
use std::cmp::Ordering;
use std::rc::Rc;

/// One AVL node. `height` drives balancing and `size` makes `len` O(1).
#[derive(Debug, Clone)]
pub(crate) struct Node {
    /// The key.
    key: Value,
    /// The value.
    val: Value,
    /// Smaller keys.
    left: Link,
    /// Larger keys.
    right: Link,
    /// Height, for balancing.
    height: u8,
    /// Entries in the subtree.
    size: usize,
}

/// A subtree, or nothing.
type Link = Option<Rc<Node>>;

/// Height of a subtree; an empty one has height 0.
fn height(l: &Link) -> u8 {
    l.as_ref().map_or(0, |n| n.height)
}

/// Entry count of a subtree.
fn size(l: &Link) -> usize {
    l.as_ref().map_or(0, |n| n.size)
}

/// Builds a node, computing its height and size from its children.
fn node(key: Value, val: Value, left: Link, right: Link) -> Rc<Node> {
    Rc::new(Node {
        height: 1 + height(&left).max(height(&right)),
        size: 1 + size(&left) + size(&right),
        key,
        val,
        left,
        right,
    })
}

/// Builds a node and restores the AVL invariant (child heights differ by at
/// most one) with the single or double rotation the imbalance calls for.
/// Called by `insert` and `remove` on every node of the changed path.
fn balance(key: Value, val: Value, left: Link, right: Link) -> Rc<Node> {
    let (hl, hr) = (height(&left), height(&right));
    if hl > hr + 1 {
        let l = left.expect("left is taller");
        if height(&l.left) >= height(&l.right) {
            let new_right = node(key, val, l.right.clone(), right);
            node(
                l.key.clone(),
                l.val.clone(),
                l.left.clone(),
                Some(new_right),
            )
        } else {
            let lr = l.right.clone().expect("left-right is taller");
            let new_left = node(
                l.key.clone(),
                l.val.clone(),
                l.left.clone(),
                lr.left.clone(),
            );
            let new_right = node(key, val, lr.right.clone(), right);
            node(
                lr.key.clone(),
                lr.val.clone(),
                Some(new_left),
                Some(new_right),
            )
        }
    } else if hr > hl + 1 {
        let r = right.expect("right is taller");
        if height(&r.right) >= height(&r.left) {
            let new_left = node(key, val, left, r.left.clone());
            node(
                r.key.clone(),
                r.val.clone(),
                Some(new_left),
                r.right.clone(),
            )
        } else {
            let rl = r.left.clone().expect("right-left is taller");
            let new_left = node(key, val, left, rl.left.clone());
            let new_right = node(
                r.key.clone(),
                r.val.clone(),
                rl.right.clone(),
                r.right.clone(),
            );
            node(
                rl.key.clone(),
                rl.val.clone(),
                Some(new_left),
                Some(new_right),
            )
        }
    } else {
        node(key, val, left, right)
    }
}

/// Inserts below `link`, copying only the nodes another map shares; an equal
/// key replaces its entry.
fn insert(link: &mut Link, key: Value, val: Value) {
    let Some(shared) = link else {
        *link = Some(node(key, val, None, None));
        return;
    };
    let n = Rc::make_mut(shared);
    match cmp_total(&key, &n.key) {
        Ordering::Less => insert(&mut n.left, key, val),
        Ordering::Greater => insert(&mut n.right, key, val),
        Ordering::Equal => {
            n.key = key;
            n.val = val;
            return;
        }
    }
    let (hl, hr) = (height(&n.left), height(&n.right));
    if hl.abs_diff(hr) <= 1 {
        n.height = 1 + hl.max(hr);
        n.size = 1 + size(&n.left) + size(&n.right);
    } else {
        *shared = balance(n.key.clone(), n.val.clone(), n.left.take(), n.right.take());
    }
}

/// Removes the minimum, returning the remaining tree and that entry.
fn pop_min(n: &Rc<Node>) -> (Link, Value, Value) {
    match &n.left {
        None => (n.right.clone(), n.key.clone(), n.val.clone()),
        Some(l) => {
            let (rest, k, v) = pop_min(l);
            (
                Some(balance(n.key.clone(), n.val.clone(), rest, n.right.clone())),
                k,
                v,
            )
        }
    }
}

/// Path-copying remove; a missing key leaves the tree as it was.
fn remove(link: &Link, key: &Value) -> Link {
    let n = link.as_ref()?;
    match cmp_total(key, &n.key) {
        Ordering::Less => Some(balance(
            n.key.clone(),
            n.val.clone(),
            remove(&n.left, key),
            n.right.clone(),
        )),
        Ordering::Greater => Some(balance(
            n.key.clone(),
            n.val.clone(),
            n.left.clone(),
            remove(&n.right, key),
        )),
        Ordering::Equal => match (&n.left, &n.right) {
            (None, r) => r.clone(),
            (l, None) => l.clone(),
            (l, Some(r)) => {
                let (rest, k, v) = pop_min(r);
                Some(balance(k, v, l.clone(), rest))
            }
        },
    }
}

/// A persistent ordered map from [`Value`] to [`Value`].
///
/// An AVL tree, not a hash map, for two reasons that come from the language:
/// iteration order must be deterministic (a program's output may not depend
/// on a hasher seed), and keys are ordered by the generated total order
/// ([`cmp_total`]), which is defined for every orderable value but not
/// hashable in general (`NaN`, `-0.0`). Updates copy only the path to the
/// changed node, so older versions stay valid.
///
/// A `Set` is a `PMap` whose values are all `Unit`.
#[derive(Debug, Clone, Default)]
pub struct PMap {
    /// The tree.
    root: Link,
}

impl Node {
    /// Adds what this map holds to a cycle scan.
    pub(crate) fn edges(&self, out: &mut Vec<Handle>) {
        out.extend([&self.key, &self.val].into_iter().filter_map(Handle::of));
        out.extend(
            [&self.left, &self.right]
                .into_iter()
                .flatten()
                .cloned()
                .map(Handle::Tree),
        );
    }
}

impl PMap {
    /// The root allocation, absent when empty.
    pub(crate) fn shared(&self) -> Option<Rc<Node>> {
        self.root.clone()
    }

    /// The empty map.
    #[must_use]
    pub fn new() -> PMap {
        PMap { root: None }
    }

    /// Number of entries; O(1).
    #[must_use]
    pub fn len(&self) -> usize {
        size(&self.root)
    }

    /// Whether the map has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// The value stored under `key`.
    #[must_use]
    pub fn get(&self, key: &Value) -> Option<&Value> {
        let mut cur = self.root.as_ref();
        while let Some(n) = cur {
            match cmp_total(key, &n.key) {
                Ordering::Less => cur = n.left.as_ref(),
                Ordering::Greater => cur = n.right.as_ref(),
                Ordering::Equal => return Some(&n.val),
            }
        }
        None
    }

    /// This map with `key` bound to `val`, replacing any earlier binding.
    #[must_use]
    pub fn insert(mut self, key: Value, val: Value) -> PMap {
        insert(&mut self.root, key, val);
        self
    }

    /// A copy without `key`; the same map if it was absent.
    #[must_use]
    pub fn remove(&self, key: &Value) -> PMap {
        PMap {
            root: remove(&self.root, key),
        }
    }

    /// The smallest key; O(log n), so a map can serve as a priority queue.
    #[must_use]
    pub fn first_key(&self) -> Option<&Value> {
        let mut n = self.root.as_ref()?;
        while let Some(left) = n.left.as_ref() {
            n = left;
        }
        Some(&n.key)
    }

    /// Entries in ascending key order.
    #[must_use]
    pub fn entries(&self) -> Vec<(Value, Value)> {
        let mut out = Vec::with_capacity(self.len());
        // Explicit stack: no recursion depth concern, though the tree is
        // O(log n) deep anyway.
        let mut stack: Vec<&Rc<Node>> = Vec::new();
        let mut cur = self.root.as_ref();
        while cur.is_some() || !stack.is_empty() {
            while let Some(n) = cur {
                stack.push(n);
                cur = n.left.as_ref();
            }
            if let Some(n) = stack.pop() {
                out.push((n.key.clone(), n.val.clone()));
                cur = n.right.as_ref();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(i: i64) -> Value {
        Value::Int(i)
    }

    #[test]
    fn insert_get_remove_keep_order_and_balance() {
        let mut m = PMap::new();
        for i in 0..2000 {
            m = m.insert(int((i * 7919) % 2003), int(i));
        }
        assert_eq!(m.len(), 2000);
        let keys: Vec<i64> = m
            .entries()
            .iter()
            .map(|(k, _)| match k {
                Value::Int(i) => *i,
                _ => unreachable!(),
            })
            .collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(matches!(m.first_key(), Some(Value::Int(i)) if *i == keys[0]));
        assert!(PMap::new().first_key().is_none());
        let k = (5 * 7919) % 2003;
        assert!(matches!(m.get(&int(k)), Some(Value::Int(5))));
        let m2 = m.remove(&int(k));
        assert_eq!(m2.len(), 1999);
        assert!(m2.get(&int(k)).is_none());
        assert!(m.get(&int(k)).is_some(), "old version unchanged");
    }

    #[test]
    fn the_empty_map_has_no_entries() {
        let m = PMap::new();
        assert!(m.is_empty());
        assert_eq!(m.len(), 0);
        assert!(m.get(&int(1)).is_none());
        assert!(m.entries().is_empty());
    }

    #[test]
    fn removing_an_absent_key_changes_nothing() {
        let m = PMap::new().insert(int(1), int(1));
        assert_eq!(m.remove(&int(2)).len(), 1);
    }

    #[test]
    fn removing_every_key_empties_the_map_at_every_step() {
        let mut m = (0..200).fold(PMap::new(), |m, i| m.insert(int(i), int(i)));
        for i in 0..200 {
            m = m.remove(&int(i));
            assert_eq!(m.len(), (199 - i) as usize);
        }
        assert!(m.is_empty());
    }

    #[test]
    fn keys_follow_the_total_order_so_nan_is_a_usable_key() {
        let m = PMap::new()
            .insert(Value::Real(f64::NAN), int(1))
            .insert(Value::Real(1.0), int(2));
        assert!(matches!(m.get(&Value::Real(f64::NAN)), Some(Value::Int(1))));
        let first = m.entries().remove(0).0;
        assert!(matches!(first, Value::Real(r) if r == 1.0));
    }

    #[test]
    fn replacing_a_key_does_not_grow_the_map() {
        let m = PMap::new().insert(int(1), int(1)).insert(int(1), int(2));
        assert_eq!(m.len(), 1);
        assert!(matches!(m.get(&int(1)), Some(Value::Int(2))));
    }
}
