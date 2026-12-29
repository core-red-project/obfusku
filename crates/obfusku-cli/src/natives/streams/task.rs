//! The natives of tasks and channels (`ADR-045`); the runtime does the work.

use super::super::Natives;
use super::super::marshal::{func, int_arg, optional, optional_of};
use super::super::registry::Registry;
use obfusku_typecheck::Type;
use std::rc::Rc;

/// `⋔` and `≋` with their operations.
#[must_use]
pub fn load() -> Natives {
    let mut r = Registry::default();
    let a = || Type::Var(obfusku_typecheck::TypeVarId(0));
    let task = || Type::Adt("⋔".to_string(), vec![a()]);
    let channel = || Type::Adt("≋".to_string(), vec![a()]);
    r.add(
        "⋔⊕",
        &[0],
        &[],
        func(func(Type::Unit, a()), task()),
        1,
        Rc::new(|v| obfusku_runtime::spawn(&v[0])),
    );
    r.add(
        "⋔↓",
        &[0],
        &[],
        func(task(), a()),
        1,
        Rc::new(|v| obfusku_runtime::join(&v[0])),
    );
    r.add(
        "≋⊕",
        &[0],
        &[],
        func(Type::Int, channel()),
        1,
        Rc::new(|v| obfusku_runtime::channel(int_arg("≋⊕", &v[0])?)),
    );
    r.add(
        "≋↑",
        &[0],
        &[],
        func(channel(), func(a(), Type::Unit)),
        2,
        Rc::new(|v| obfusku_runtime::send(&v[0], &v[1])),
    );
    r.add(
        "≋↓",
        &[0],
        &[],
        func(channel(), optional_of(a())),
        1,
        Rc::new(|v| obfusku_runtime::receive(&v[0]).map(optional)),
    );
    r.add(
        "≋⊖",
        &[0],
        &[],
        func(channel(), Type::Unit),
        1,
        Rc::new(|v| obfusku_runtime::close(&v[0])),
    );
    r.finish()
}
