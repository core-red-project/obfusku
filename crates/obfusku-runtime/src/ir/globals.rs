//! Storage for top-level names.

use super::Template;
use crate::value::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// A top-level (or prelude) name's storage.
///
/// A cell, not a plain value, so a recursive group can be compiled before
/// any of its members has run: a closure compiled early holds the cell, and
/// sees the value once its binding evaluates (`SEMANTIC_CORE.md` §11).
#[derive(Debug)]
pub struct GlobalCell {
    /// The name, for the "unbound variable" error if it is read too early.
    pub name: Rc<str>,
    /// `None` until the binding has been evaluated.
    pub value: RefCell<Option<Value>>,
    /// How many arguments the function takes, when known before it has run.
    declared: Cell<Option<u32>>,
    /// Set for a function its callers may copy.
    inline: OnceCell<Rc<Template>>,
}

impl GlobalCell {
    /// A shared cell for `name`, filled or not yet.
    #[must_use]
    pub fn new(name: &str, value: Option<Value>) -> Rc<GlobalCell> {
        Rc::new(GlobalCell {
            name: Rc::from(name),
            value: RefCell::new(value),
            declared: Cell::new(None),
            inline: OnceCell::new(),
        })
    }

    /// Lets calls of this binding copy its body.
    pub(crate) fn allow_inlining(&self, template: Rc<Template>) {
        let _ = self.inline.set(template);
    }

    /// The body to copy, if it may be.
    pub(super) fn template(&self) -> Option<&Rc<Template>> {
        self.inline.get()
    }

    /// Records that calls with `arity` arguments are saturated.
    pub(crate) fn declare_arity(&self, arity: u32) {
        self.declared.set(Some(arity));
    }

    /// The arguments the named function still takes, if known.
    pub(crate) fn arity(&self) -> Option<u32> {
        match &*self.value.borrow() {
            Some(Value::Closure(c)) => Some(c.proto.arity - c.args.len() as u32),
            Some(Value::Native(n)) => Some(n.arity - n.args.len() as u32),
            _ => self.declared.get(),
        }
    }
}

/// The top-level names visible to the code being compiled.
///
/// Later bindings of the same name shadow earlier ones; a closure compiled
/// against the earlier cell keeps resolving to it.
pub type Globals = HashMap<String, Rc<GlobalCell>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_cell_holds_what_it_was_given() {
        assert!(GlobalCell::new("x", None).value.borrow().is_none());
        let filled = GlobalCell::new("x", Some(Value::Int(1)));
        assert!(matches!(&*filled.value.borrow(), Some(Value::Int(1))));
        assert_eq!(&*filled.name, "x");
    }
}
