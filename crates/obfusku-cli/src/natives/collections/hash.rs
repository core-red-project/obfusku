//! `⧈` hash maps (`ADR-037`): the `Map` verbs on an insertion-ordered table.

use super::{invalid, var};
use crate::natives::marshal::{func, hash_of, list_from, list_of, optional, optional_of};
use crate::natives::registry::Registry;
use obfusku_runtime::eval::Raised;
use obfusku_runtime::{HMap, Value};
use obfusku_typecheck::{Constraint, Type};
use std::rc::Rc;

/// `v` as a hash map, or `☇∄` naming `op`.
fn hash_arg(op: &str, v: &Value) -> Result<HMap, Raised> {
    match v {
        Value::Hash(m) => Ok(m.clone()),
        other => Err(invalid(format!("'{op}' expects a Hash, found {other:?}"))),
    }
}

/// Registers the `⧈` verbs.
pub(super) fn add(r: &mut Registry) {
    let (k, v) = (var(0), var(1));
    let map = hash_of(k.clone(), v.clone());
    let ord = [(0, Constraint::Ord)];
    r.add(
        "⧈",
        &[0, 1],
        &[],
        map.clone(),
        0,
        Rc::new(|_| Ok(Value::Hash(HMap::new()))),
    );
    r.add(
        "⧈⊎",
        &[0, 1],
        &ord,
        func(map.clone(), func(k.clone(), func(v.clone(), map.clone()))),
        3,
        Rc::new(|a| {
            let table = hash_arg("⧈⊎", &a[0])?;
            // Its own reference goes, so an unshared table is updated in place.
            a[0] = Value::Unit;
            Ok(Value::Hash(table.insert(a[1].clone(), a[2].clone())))
        }),
    );
    r.add(
        "⧈⊖",
        &[0, 1],
        &ord,
        func(map.clone(), func(k.clone(), map.clone())),
        2,
        Rc::new(|a| {
            let table = hash_arg("⧈⊖", &a[0])?;
            a[0] = Value::Unit;
            Ok(Value::Hash(table.remove(&a[1])))
        }),
    );
    r.add(
        "⧈⌕",
        &[0, 1],
        &ord,
        func(map.clone(), func(k.clone(), optional_of(v.clone()))),
        2,
        Rc::new(|a| Ok(optional(hash_arg("⧈⌕", &a[0])?.get(&a[1]).cloned()))),
    );
    r.add(
        "⧈⊛",
        &[0, 1],
        &[],
        func(map.clone(), Type::Int),
        1,
        Rc::new(|a| Ok(Value::Int(hash_arg("⧈⊛", &a[0])?.len() as i64))),
    );
    r.add(
        "⧈⌸",
        &[0, 1],
        &[],
        func(map.clone(), list_of(k)),
        1,
        Rc::new(|a| {
            let table = hash_arg("⧈⌸", &a[0])?;
            Ok(list_from(table.iter().map(|(k, _)| k.clone()).collect()))
        }),
    );
    r.add(
        "⧈⌹",
        &[0, 1],
        &[],
        func(map, list_of(v)),
        1,
        Rc::new(|a| {
            let table = hash_arg("⧈⌹", &a[0])?;
            Ok(list_from(table.iter().map(|(_, v)| v.clone()).collect()))
        }),
    );
}
