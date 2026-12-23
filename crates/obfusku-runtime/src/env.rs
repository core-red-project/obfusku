//! Activation frames: [`Env`].
//!
//! One frame per function activation holds its parameters and every local
//! binder of its body, so a variable is one indexed load and `≔` allocates
//! nothing. A closure copies the outer values it uses rather than keeping
//! the frame alive (`ADR-031`).

use crate::value::{Group, Value};
use std::fmt;
use std::rc::Rc;

/// The frame of one activation.
#[derive(Clone)]
pub struct Env {
    /// Parameters, then the binders currently in scope, in binding order.
    pub(crate) slots: Vec<Value>,
    /// What the running closure captured.
    pub(crate) captured: Rc<[Value]>,
    /// The recursive group of the running function.
    pub(crate) group: Option<Rc<Group>>,
}

impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Values may hold closures that hold frames: printing them recurses.
        f.write_str("Env(..)")
    }
}

impl Env {
    /// The frame of a top-level expression: nothing bound or captured.
    #[must_use]
    pub fn root() -> Env {
        Env {
            slots: Vec::new(),
            captured: Rc::from(Vec::new()),
            group: None,
        }
    }

    pub(crate) fn new(slots: Vec<Value>, captured: Rc<[Value]>, group: Option<Rc<Group>>) -> Env {
        Env {
            slots,
            captured,
            group,
        }
    }

    /// Binds `v` at `slot`, dropping the binders that went out of scope above
    /// it. Scopes nest, so every slot below `slot` is already bound.
    pub(crate) fn bind(&mut self, slot: u32, v: Value) {
        self.slots.truncate(slot as usize);
        self.slots.push(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(env: &Env) -> Vec<i64> {
        env.slots
            .iter()
            .map(|v| match v {
                Value::Int(i) => *i,
                other => panic!("expected Int, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn binding_replaces_everything_from_its_slot_up() {
        let mut env = Env::root();
        env.bind(0, Value::Int(1));
        env.bind(1, Value::Int(2));
        env.bind(2, Value::Int(3));
        env.bind(1, Value::Int(4));
        assert_eq!(ints(&env), [1, 4]);
    }
}
