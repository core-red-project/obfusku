//! [`HMap`]: the hash map behind `Value::Hash` (`ADR-037`).

use crate::cycles::Handle;
use crate::ops::cmp_total;
use crate::value::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A value as a table key: equal exactly when [`cmp_total`] says so.
#[derive(Debug, Clone)]
struct Key(Value);

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        cmp_total(&self.0, &other.0) == Ordering::Equal
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_value(&self.0, state);
    }
}

/// `-0.0` is `0.0` and every `NaN` is one key, as in the generated order.
fn float_bits(x: f64) -> u64 {
    if x.is_nan() {
        f64::NAN.to_bits()
    } else if x == 0.0 {
        0
    } else {
        x.to_bits()
    }
}

/// Hashes a key consistently with structural equality.
fn hash_value(value: &Value, state: &mut impl Hasher) {
    // The usual keys first, without the worklist.
    match value {
        Value::Int(n) => return state.write_i64(*n),
        Value::Str(s) => return s.as_bytes().hash(state),
        _ => {}
    }
    // A worklist, not recursion: data may nest deeper than the stack.
    let mut pending = vec![value.clone()];
    while let Some(value) = pending.pop() {
        std::mem::discriminant(&value).hash(state);
        match &value {
            Value::Int(n) => n.hash(state),
            Value::Int32(n) => n.hash(state),
            Value::Int128(n) => n.hash(state),
            Value::Real(x) => float_bits(*x).hash(state),
            Value::Real32(x) => float_bits(f64::from(*x)).hash(state),
            Value::Dec128(d) => d.hash(state),
            Value::Str(s) => s.as_bytes().hash(state),
            Value::Bool(b) => b.hash(state),
            Value::Bytes(b) => b.hash(state),
            Value::Adt(a) => {
                a.tag.hash(state);
                pending.extend(a.args.iter().cloned());
            }
            Value::Array(items) => {
                items.len().hash(state);
                pending.extend(items.iter().cloned());
            }
            Value::Map(m) | Value::Set(m) => {
                m.len().hash(state);
                pending.extend(m.entries().into_iter().flat_map(|(k, v)| [k, v]));
            }
            Value::Hash(m) => {
                m.len().hash(state);
                pending.extend(m.sorted().into_iter().flat_map(|(k, v)| [k, v]));
            }
            // No equality in well-typed source, so no key.
            Value::Unit
            | Value::Closure(_)
            | Value::Native(_)
            | Value::Cell(_)
            | Value::Handle(_) => {}
        }
    }
}

/// The entries in insertion order and where each key is among them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    // The checker rejects keys that could change: cells have no order.
    /// Position of each key in the entries.
    index: HashMap<Key, usize>,
    /// `None` where an entry was removed.
    entries: Vec<Option<(Value, Value)>>,
}

impl Table {
    /// Adds what this map holds to a cycle scan.
    pub(crate) fn edges(&self, out: &mut Vec<Handle>) {
        for (key, val) in self.entries.iter().flatten() {
            out.extend([key, val].into_iter().filter_map(Handle::of));
        }
    }

    /// Drops the gaps once they outnumber the entries, so removal stays O(1)
    /// amortized.
    fn compact(&mut self) {
        if self.entries.len() <= 2 * self.index.len() {
            return;
        }
        self.entries.retain(Option::is_some);
        for (at, (key, _)) in self.entries.iter().flatten().enumerate() {
            if let Some(slot) = self.index.get_mut(&Key(key.clone())) {
                *slot = at;
            }
        }
    }
}

/// A hash map from [`Value`] to [`Value`] that lists in insertion order.
///
/// Persistent like every collection: an update changes the table in place
/// when nothing else holds it and copies all of it otherwise.
#[derive(Debug, Clone, Default)]
pub struct HMap(Rc<Table>);

impl HMap {
    /// The empty map.
    #[must_use]
    pub fn new() -> HMap {
        HMap::default()
    }

    /// The table allocation, for the cycle collector.
    pub(crate) fn shared(&self) -> Rc<Table> {
        Rc::clone(&self.0)
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.index.len()
    }

    /// Whether the map has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.index.is_empty()
    }

    /// The value stored under `key`.
    #[must_use]
    pub fn get(&self, key: &Value) -> Option<&Value> {
        let at = *self.0.index.get(&Key(key.clone()))?;
        self.0.entries[at].as_ref().map(|(_, val)| val)
    }

    /// This map with `key` bound to `val`; a replaced key keeps its place.
    #[must_use]
    pub fn insert(mut self, key: Value, val: Value) -> HMap {
        let table = Rc::make_mut(&mut self.0);
        let end = table.entries.len();
        let at = *table.index.entry(Key(key.clone())).or_insert(end);
        if at == end {
            table.entries.push(Some((key, val)));
        } else {
            table.entries[at] = Some((key, val));
        }
        self
    }

    /// This map without `key`.
    #[must_use]
    pub fn remove(mut self, key: &Value) -> HMap {
        let key = Key(key.clone());
        if self.0.index.contains_key(&key) {
            let table = Rc::make_mut(&mut self.0);
            if let Some(at) = table.index.remove(&key) {
                table.entries[at] = None;
                table.compact();
            }
        }
        self
    }

    /// Entries in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.0.entries.iter().flatten().map(|(k, v)| (k, v))
    }

    /// Entries in ascending key order, which is what equality and order use:
    /// two maps with the same bindings are equal however they were built.
    #[must_use]
    pub(crate) fn sorted(&self) -> Vec<(Value, Value)> {
        let mut out: Vec<_> = self.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        out.sort_by(|(a, _), (b, _)| cmp_total(a, b));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(n: i64) -> Value {
        Value::Int(n)
    }

    fn keys(m: &HMap) -> Vec<i64> {
        m.iter()
            .map(|(k, _)| match k {
                Value::Int(n) => *n,
                _ => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn random_updates_agree_with_a_reference_and_keep_old_versions() {
        let mut map = HMap::new();
        let mut model: Vec<i64> = Vec::new();
        let mut kept = Vec::new();
        let mut seed = 1u64;
        for step in 0..5_000 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let key = (seed >> 33) as i64 % 100;
            if (seed >> 20) % 10 < if step < 2_500 { 7 } else { 3 } {
                map = map.insert(int(key), int(key));
                if !model.contains(&key) {
                    model.push(key);
                }
            } else {
                map = map.remove(&int(key));
                model.retain(|k| *k != key);
            }
            assert_eq!(keys(&map), model);
            assert_eq!(map.len(), model.len());
            assert_eq!(map.get(&int(key)).is_some(), model.contains(&key));
            if step % 499 == 0 {
                kept.push((map.clone(), model.clone()));
            }
        }
        for (old, expected) in kept {
            assert_eq!(keys(&old), expected);
        }
    }

    #[test]
    fn keys_the_order_calls_equal_are_one_key() {
        let map = HMap::new()
            .insert(Value::Real(0.0), int(1))
            .insert(Value::Real(-0.0), int(2))
            .insert(Value::Real(f64::NAN), int(3))
            .insert(Value::Real(-f64::NAN), int(4));
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn equality_ignores_insertion_order() {
        let ab = HMap::new().insert(int(1), int(1)).insert(int(2), int(2));
        let ba = HMap::new().insert(int(2), int(2)).insert(int(1), int(1));
        assert!(Value::Hash(ab).structural_eq(&Value::Hash(ba)));
    }
}
