//! The hook a profiler or debugger sees each instruction through (`ADR-040`).

use super::code::Proto;
use super::vm::{Frame, Vm};
use crate::value::Value;
use obfusku_diagnostics::Span;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Told about every instruction before it runs.
pub trait Watcher {
    /// `spot` is where the machine is about to be.
    fn before(&mut self, spot: &Spot<'_>);

    /// Whether registers must keep their values after the last read, so that
    /// every local can still be shown.
    fn keeps_values(&self) -> bool {
        false
    }
}

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static KEEPING: Cell<bool> = const { Cell::new(false) };
    static WATCHER: RefCell<Option<Box<dyn Watcher>>> = const { RefCell::new(None) };
}

/// Observes this thread's evaluations from now on; `None` stops.
pub fn set_watcher(watcher: Option<Box<dyn Watcher>>) {
    WATCHING.set(watcher.is_some());
    KEEPING.set(watcher.as_ref().is_some_and(|w| w.keeps_values()));
    WATCHER.with(|w| *w.borrow_mut() = watcher);
}

/// Whether a debugger or profiler is attached.
pub(super) fn is_watching() -> bool {
    WATCHING.get()
}

/// Whether source names must be kept for one.
pub(crate) fn is_keeping() -> bool {
    KEEPING.get()
}

/// Tells the watcher about the instruction about to run.
pub(super) fn notify(vm: &Vm, frame: &Frame) {
    WATCHER.with(|w| {
        if let Some(watcher) = w.borrow_mut().as_mut() {
            watcher.before(&Spot { vm, frame });
        }
    });
}

/// Where a variable lives while its name is in scope.
#[derive(Debug, Clone, Copy)]
pub(crate) enum At {
    /// In a register of the frame.
    Register(u32),
    /// Among the closure's captured values.
    Captured(u32),
}

/// A source name, and the instructions `from..to` it is visible to.
#[derive(Debug, Clone)]
pub(crate) struct Var {
    /// The source name.
    pub(crate) name: Rc<str>,
    /// Where its value is.
    pub(crate) at: At,
    /// First instruction that sees it.
    pub(crate) from: u32,
    /// The instruction after the last that does.
    pub(crate) to: u32,
}

/// The running frame, as a watcher may look at it.
pub struct Spot<'a> {
    /// The machine, for the callers.
    vm: &'a Vm,
    /// The frame about to run.
    frame: &'a Frame,
}

impl Spot<'_> {
    /// The running function's code, whose address identifies the function.
    #[must_use]
    pub fn proto(&self) -> &Rc<Proto> {
        &self.frame.proto
    }

    /// The name the function was bound to; `λ` if none.
    #[must_use]
    pub fn function(&self) -> &str {
        &self.frame.proto.name
    }

    /// Where the instruction came from; empty when unknown.
    #[must_use]
    pub fn span(&self) -> Span {
        let spans = &self.frame.proto.spans;
        spans.get(self.frame.pc).copied().unwrap_or_default()
    }

    /// Where the function's own code starts, skipping what was copied into
    /// it.
    #[must_use]
    pub fn function_span(&self) -> Span {
        let proto = &self.frame.proto;
        let own = |pc: &u32| !proto.inlined.iter().any(|i| i.from <= *pc && *pc < i.to);
        let first = (0..proto.spans.len() as u32).find(own).unwrap_or(0);
        proto.spans.get(first as usize).copied().unwrap_or_default()
    }

    /// Whether the function is being entered.
    #[must_use]
    pub fn is_entry(&self) -> bool {
        self.frame.pc == 0
    }

    /// Frames in use, this one included.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.vm.depth()
    }

    /// The call sites that led here, innermost first, with the function each
    /// one entered.
    #[must_use]
    pub fn calls(&self) -> Vec<(Rc<str>, Span)> {
        std::iter::once(self.frame)
            .chain(self.vm.callers.iter().rev())
            .filter_map(|f| f.call_site.map(|at| (Rc::clone(&f.proto.name), at)))
            .collect()
    }

    /// The local names visible here with their values, outermost first; a
    /// mutable variable shows what it holds.
    #[must_use]
    pub fn locals(&self) -> Vec<(Rc<str>, Value)> {
        let pc = self.frame.pc as u32;
        let mut found: Vec<(Rc<str>, Value)> = Vec::new();
        for var in &self.frame.proto.vars {
            if pc < var.from || pc >= var.to || var.name.starts_with('$') {
                continue;
            }
            let value = match var.at {
                At::Register(r) => self.vm.stack.get(self.frame.base + r as usize),
                At::Captured(i) => self.frame.captured.get(i as usize),
            };
            let Some(value) = value else { continue };
            let value = match value {
                Value::Cell(cell) => cell.borrow().clone(),
                other => other.clone(),
            };
            found.retain(|(name, _)| *name != var.name);
            found.push((Rc::clone(&var.name), value));
        }
        found
    }

    /// The local `name`, or else the top-level value this function refers to
    /// by it.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<Value> {
        let local = self.locals().into_iter().find(|(n, _)| &**n == name);
        local.map(|(_, v)| v).or_else(|| {
            let globals = &self.frame.proto.globals;
            let cell = globals.iter().find(|g| &*g.name == name)?;
            cell.value.borrow().clone()
        })
    }
}
