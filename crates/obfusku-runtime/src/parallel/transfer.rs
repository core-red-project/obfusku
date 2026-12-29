//! Copying values, with the code they run, between threads.

use super::failure;
use crate::eval::code::{GroupProto, Inlined, Op, Source, Table};
use crate::eval::{Proto, Raised};
use crate::ir::GlobalCell;
use crate::persistent::{HMap, PMap, PVec, Text};
use crate::value::{ClosureData, Group, NativeFn, Value};
use crate::variants::FieldCache;
use obfusku_diagnostics::Span;
use rust_decimal::Decimal;
use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// A value as plain data.
pub(super) enum Packed {
    /// [`Value::Int`].
    Int(i64),
    /// [`Value::Real`].
    Real(f64),
    /// [`Value::Int32`].
    Int32(i32),
    /// [`Value::Int128`].
    Int128(i128),
    /// [`Value::Real32`].
    Real32(f32),
    /// [`Value::Dec128`].
    Dec128(Decimal),
    /// [`Value::Str`], flattened.
    Str(String),
    /// [`Value::Bool`].
    Bool(bool),
    /// [`Value::Unit`].
    Unit,
    /// [`Value::Bytes`].
    Bytes(Vec<u8>),
    /// A constructor and its fields.
    Adt(String, Vec<Packed>),
    /// [`Value::Array`].
    Array(Vec<Packed>),
    /// [`Value::Map`], as entries.
    Map(Vec<(Packed, Packed)>),
    /// [`Value::Hash`], as entries.
    Hash(Vec<(Packed, Packed)>),
    /// [`Value::Set`], as entries.
    Set(Vec<(Packed, Packed)>),
    /// A function written in Obfusku.
    Closure {
        /// Index of its code.
        proto: usize,
        /// Arguments already supplied.
        args: Vec<Packed>,
        /// Captured values.
        captured: Vec<Packed>,
        /// Its recursive group: functions and shared captures.
        group: Option<(Vec<usize>, Vec<Packed>)>,
    },
    /// Something shared rather than copied: a task, a channel, a connection.
    Handle(Arc<Box<dyn Any + Send + Sync>>),
    /// A host function, found again by name.
    Native(String, Vec<Packed>),
}

impl Packed {
    /// The `☇∄` a thread raises when something cannot be copied.
    pub(super) fn invalid_operation(message: &str) -> Packed {
        Packed::Adt("☇∄".to_string(), vec![Packed::Str(message.to_string())])
    }
}

/// A recursive group built inside a function.
struct PackedGroup {
    /// The functions of the group.
    members: Vec<usize>,
    /// What the group captures.
    captures: Box<[Source]>,
}

/// A [`Proto`] with every reference replaced by an index.
struct PackedProto {
    /// The name it is bound to.
    name: String,
    /// Parameters.
    arity: u32,
    /// Registers a frame needs.
    registers: u32,
    /// The instructions.
    code: Vec<Op>,
    /// Where each instruction came from.
    spans: Vec<Span>,
    /// [`Inlined`] ranges, as plain data.
    inlined: Vec<(u32, u32, String, Span)>,
    /// Constants.
    consts: Vec<Packed>,
    /// Constructor names.
    tags: Vec<String>,
    /// Top-level bindings, by index in the graph.
    globals: Vec<usize>,
    /// Names reported when unbound.
    names: Vec<String>,
    /// Host functions by name, with the arguments supplied.
    natives: Vec<(String, Vec<Packed>)>,
    /// Inner functions and their captures.
    children: Vec<(usize, Box<[Source]>)>,
    /// Recursive groups.
    groups: Vec<PackedGroup>,
    /// Record fields read.
    fields: Vec<String>,
    /// Record fields replaced.
    updates: Vec<Vec<String>>,
    /// Dispatch table, by index.
    table: Option<usize>,
}

/// A top-level binding.
struct PackedGlobal {
    /// The name it is bound to.
    name: String,
    /// Its value, if it had one.
    value: Option<Packed>,
    /// Parameters.
    arity: Option<u32>,
}

/// The code and top-level names that packed values refer to.
#[derive(Default)]
pub(super) struct Graph {
    /// Functions, by index.
    protos: Vec<Option<PackedProto>>,
    /// Top-level bindings.
    globals: Vec<PackedGlobal>,
    /// Dispatch tables: type key and implementation.
    tables: Vec<Vec<(String, Packed)>>,
}

/// Builds a [`Graph`], copying each piece of code and each name once.
#[derive(Default)]
pub(super) struct Packer {
    /// What has been copied.
    graph: Graph,
    /// Index of each function already copied.
    protos: HashMap<*const Proto, usize>,
    /// Index of each binding already copied.
    globals: HashMap<*const GlobalCell, usize>,
    /// Index of each table already copied.
    tables: HashMap<*const Table, usize>,
}

/// Fails with why a value cannot be copied.
type Packing<T> = Result<T, &'static str>;

impl Packer {
    /// The code and names everything packed so far refers to.
    pub(super) fn finish(self) -> Graph {
        self.graph
    }

    /// Copies each value.
    fn values<'a>(&mut self, items: impl IntoIterator<Item = &'a Value>) -> Packing<Vec<Packed>> {
        items.into_iter().map(|v| self.value(v)).collect()
    }

    /// Copies each key and value.
    fn entries(&mut self, map: &PMap) -> Packing<Vec<(Packed, Packed)>> {
        map.entries()
            .iter()
            .map(|(k, v)| Ok((self.value(k)?, self.value(v)?)))
            .collect()
    }

    /// Copies one value and what it reaches.
    pub(super) fn value(&mut self, value: &Value) -> Packing<Packed> {
        Ok(match value {
            Value::Int(n) => Packed::Int(*n),
            Value::Real(n) => Packed::Real(*n),
            Value::Int32(n) => Packed::Int32(*n),
            Value::Int128(n) => Packed::Int128(**n),
            Value::Real32(n) => Packed::Real32(*n),
            Value::Dec128(n) => Packed::Dec128(**n),
            Value::Str(s) => Packed::Str(s.to_string()),
            Value::Bool(b) => Packed::Bool(*b),
            Value::Unit => Packed::Unit,
            Value::Bytes(b) => Packed::Bytes(b.to_vec()),
            Value::Adt(a) => Packed::Adt(a.tag.to_string(), self.values(&*a.args)?),
            Value::Array(v) => Packed::Array(self.values(v.iter())?),
            Value::Map(m) => Packed::Map(self.entries(m)?),
            Value::Set(m) => Packed::Set(self.entries(m)?),
            Value::Hash(m) => Packed::Hash(
                m.iter()
                    .map(|(k, v)| Ok((self.value(k)?, self.value(v)?)))
                    .collect::<Packing<_>>()?,
            ),
            Value::Closure(c) => Packed::Closure {
                proto: self.proto(&c.proto)?,
                args: self.values(&c.args)?,
                captured: self.values(c.captured.iter())?,
                group: match &c.group {
                    Some(g) => Some((
                        g.members
                            .iter()
                            .map(|m| self.proto(m))
                            .collect::<Packing<_>>()?,
                        self.values(g.captured.iter())?,
                    )),
                    None => None,
                },
            },
            Value::Native(n) => Packed::Native(n.name.to_string(), self.values(&n.args)?),
            Value::Handle(h) => Packed::Handle(Arc::clone(h)),
            Value::Cell(_) => return Err("a mutable cell cannot cross threads"),
        })
    }

    /// The index of a top-level binding, copying it the first time.
    fn global(&mut self, cell: &Rc<GlobalCell>) -> Packing<usize> {
        if let Some(id) = self.globals.get(&Rc::as_ptr(cell)) {
            return Ok(*id);
        }
        let id = self.graph.globals.len();
        self.globals.insert(Rc::as_ptr(cell), id);
        self.graph.globals.push(PackedGlobal {
            name: cell.name.to_string(),
            value: None,
            arity: cell.arity(),
        });
        // The value may lead back here; the entry above ends the recursion.
        let value = cell.value.borrow().clone();
        let value = value.map(|v| self.value(&v)).transpose()?;
        self.graph.globals[id].value = value;
        Ok(id)
    }

    /// The index of a dispatch table, copying it the first time.
    fn table(&mut self, table: &Rc<Table>) -> Packing<usize> {
        if let Some(id) = self.tables.get(&Rc::as_ptr(table)) {
            return Ok(*id);
        }
        let id = self.graph.tables.len();
        self.tables.insert(Rc::as_ptr(table), id);
        self.graph.tables.push(Vec::new());
        let entries = table
            .borrow()
            .iter()
            .map(|(key, v)| Ok((key.to_string(), self.value(v)?)))
            .collect::<Packing<_>>()?;
        self.graph.tables[id] = entries;
        Ok(id)
    }

    /// The index of a function, copying it the first time.
    fn proto(&mut self, proto: &Rc<Proto>) -> Packing<usize> {
        if let Some(id) = self.protos.get(&Rc::as_ptr(proto)) {
            return Ok(*id);
        }
        let id = self.graph.protos.len();
        self.protos.insert(Rc::as_ptr(proto), id);
        self.graph.protos.push(None);
        let packed = PackedProto {
            name: proto.name.to_string(),
            arity: proto.arity,
            registers: proto.registers,
            code: proto.code.clone(),
            spans: proto.spans.clone(),
            inlined: proto
                .inlined
                .iter()
                .map(|i| (i.from, i.to, i.name.to_string(), i.call))
                .collect(),
            consts: self.values(&proto.consts)?,
            tags: proto.tags.iter().map(ToString::to_string).collect(),
            globals: proto
                .globals
                .iter()
                .map(|g| self.global(g))
                .collect::<Packing<_>>()?,
            names: proto.names.iter().map(ToString::to_string).collect(),
            natives: proto
                .natives
                .iter()
                .map(|n| Ok((n.name.to_string(), self.values(&n.args)?)))
                .collect::<Packing<_>>()?,
            children: proto
                .children
                .iter()
                .map(|(child, from)| Ok((self.proto(child)?, from.clone())))
                .collect::<Packing<_>>()?,
            groups: proto
                .groups
                .iter()
                .map(|g| {
                    Ok(PackedGroup {
                        members: g
                            .members
                            .iter()
                            .map(|m| self.proto(m))
                            .collect::<Packing<_>>()?,
                        captures: g.captures.clone(),
                    })
                })
                .collect::<Packing<_>>()?,
            fields: proto.fields.iter().map(|(n, _)| n.clone()).collect(),
            updates: proto
                .updates
                .iter()
                .map(|u| u.iter().map(|(n, _)| n.clone()).collect())
                .collect(),
            table: proto.table.as_ref().map(|t| self.table(t)).transpose()?,
        };
        self.graph.protos[id] = Some(packed);
        Ok(id)
    }
}

/// Rebuilds the values of one [`Graph`] on the current thread.
pub(super) struct Unpacker<'a> {
    /// What to rebuild from.
    graph: &'a Graph,
    /// This thread's host functions.
    natives: &'a HashMap<String, Value>,
    /// Functions rebuilt so far.
    protos: Vec<Option<Rc<Proto>>>,
    /// Its top-level bindings.
    globals: Vec<Rc<GlobalCell>>,
    /// Its dispatch tables.
    tables: Vec<Rc<Table>>,
    /// Whether the names and tables have their values yet.
    is_filled: bool,
}

/// Fails with the exception to raise on this thread.
type Unpacking<T> = Result<T, Raised>;

impl<'a> Unpacker<'a> {
    /// Prepares to rebuild from `graph`, with this thread's host functions.
    pub(super) fn new(graph: &'a Graph, natives: &'a HashMap<String, Value>) -> Unpacker<'a> {
        Unpacker {
            graph,
            natives,
            protos: (0..graph.protos.len()).map(|_| None).collect(),
            // Empty first: code refers to names whose values refer to code.
            globals: graph
                .globals
                .iter()
                .map(|g| {
                    let cell = GlobalCell::new(&g.name, None);
                    if let Some(arity) = g.arity {
                        cell.declare_arity(arity);
                    }
                    cell
                })
                .collect(),
            tables: graph.tables.iter().map(|_| Rc::default()).collect(),
            is_filled: false,
        }
    }

    /// Gives names and tables their values, once.
    fn fill(&mut self) -> Unpacking<()> {
        if std::mem::replace(&mut self.is_filled, true) {
            return Ok(());
        }
        let graph = self.graph;
        for (id, global) in graph.globals.iter().enumerate() {
            if let Some(packed) = &global.value {
                let value = self.value(packed)?;
                *self.globals[id].value.borrow_mut() = Some(value);
            }
        }
        for (id, entries) in graph.tables.iter().enumerate() {
            for (key, packed) in entries {
                let value = self.value(packed)?;
                self.tables[id]
                    .borrow_mut()
                    .insert(key.as_str().into(), value);
            }
        }
        Ok(())
    }

    /// Rebuilds each value.
    fn values(&mut self, items: &[Packed]) -> Unpacking<Vec<Value>> {
        items.iter().map(|p| self.value(p)).collect()
    }

    /// Rebuilds an ordered map.
    fn entries(&mut self, entries: &[(Packed, Packed)]) -> Unpacking<PMap> {
        entries.iter().try_fold(PMap::new(), |map, (k, v)| {
            Ok(map.insert(self.value(k)?, self.value(v)?))
        })
    }

    /// The host function called `name`, with `args` already supplied.
    fn native(&mut self, name: &str, args: &[Packed]) -> Unpacking<Rc<NativeFn>> {
        let Some(Value::Native(found)) = self.natives.get(name) else {
            return Err(failure(
                "a host function is not available on another thread",
            ));
        };
        let (arity, func) = (found.arity, found.func.clone());
        let name = found.name.clone();
        Ok(Rc::new(NativeFn {
            name,
            arity,
            args: self.values(args)?,
            func,
        }))
    }

    /// Rebuilds one value.
    pub(super) fn value(&mut self, packed: &Packed) -> Unpacking<Value> {
        self.fill()?;
        Ok(match packed {
            Packed::Int(n) => Value::Int(*n),
            Packed::Real(n) => Value::Real(*n),
            Packed::Int32(n) => Value::Int32(*n),
            Packed::Int128(n) => Value::Int128(Rc::new(*n)),
            Packed::Real32(n) => Value::Real32(*n),
            Packed::Dec128(n) => Value::Dec128(Rc::new(*n)),
            Packed::Str(s) => Value::Str(Text::from(s.as_str())),
            Packed::Bool(b) => Value::Bool(*b),
            Packed::Unit => Value::Unit,
            Packed::Bytes(b) => Value::Bytes(Rc::new(b.clone())),
            Packed::Adt(tag, args) => Value::adt(tag.as_str(), self.values(args)?),
            Packed::Array(items) => Value::Array(PVec::from_vec(self.values(items)?)),
            Packed::Map(entries) => Value::Map(self.entries(entries)?),
            Packed::Set(entries) => Value::Set(self.entries(entries)?),
            Packed::Hash(entries) => {
                Value::Hash(entries.iter().try_fold(HMap::new(), |map, (k, v)| {
                    Ok(map.insert(self.value(k)?, self.value(v)?))
                })?)
            }
            Packed::Closure {
                proto,
                args,
                captured,
                group,
            } => {
                let group = match group {
                    Some((members, captured)) => Some(Rc::new(Group {
                        members: self.members(members)?,
                        captured: self.values(captured)?.into(),
                    })),
                    None => None,
                };
                Value::Closure(Rc::new(ClosureData {
                    proto: self.proto(*proto)?,
                    args: self.values(args)?,
                    captured: self.values(captured)?.into(),
                    group,
                }))
            }
            Packed::Native(name, args) => Value::Native(self.native(name, args)?),
            Packed::Handle(h) => Value::Handle(Arc::clone(h)),
        })
    }

    /// Rebuilds the functions of a group.
    fn members(&mut self, ids: &[usize]) -> Unpacking<Rc<[Rc<Proto>]>> {
        ids.iter().map(|id| self.proto(*id)).collect()
    }

    /// Rebuilds a function, once.
    fn proto(&mut self, id: usize) -> Unpacking<Rc<Proto>> {
        if let Some(done) = &self.protos[id] {
            return Ok(done.clone());
        }
        let graph = self.graph;
        let Some(p) = &graph.protos[id] else {
            return Err(failure("a function could not be copied"));
        };
        // Only the functions written inside it are needed first, and those
        // nest, so this ends.
        let proto = Rc::new(Proto {
            vars: Vec::new(),
            inlined: p
                .inlined
                .iter()
                .map(|(from, to, name, call)| Inlined {
                    from: *from,
                    to: *to,
                    name: Rc::from(name.as_str()),
                    call: *call,
                })
                .collect(),
            name: Rc::from(p.name.as_str()),
            arity: p.arity,
            registers: p.registers,
            code: p.code.clone(),
            spans: p.spans.clone(),
            consts: self.values(&p.consts)?,
            tags: p.tags.iter().map(|t| Rc::from(t.as_str())).collect(),
            globals: p.globals.iter().map(|g| self.globals[*g].clone()).collect(),
            names: p.names.iter().map(|n| Rc::from(n.as_str())).collect(),
            natives: p
                .natives
                .iter()
                .map(|(name, args)| self.native(name, args))
                .collect::<Unpacking<_>>()?,
            children: p
                .children
                .iter()
                .map(|(child, from)| Ok((self.proto(*child)?, from.clone())))
                .collect::<Unpacking<_>>()?,
            groups: p
                .groups
                .iter()
                .map(|g| {
                    Ok(GroupProto {
                        members: self.members(&g.members)?,
                        captures: g.captures.clone(),
                    })
                })
                .collect::<Unpacking<_>>()?,
            fields: p
                .fields
                .iter()
                .map(|n| (n.clone(), FieldCache::default()))
                .collect(),
            updates: p
                .updates
                .iter()
                .map(|u| {
                    u.iter()
                        .map(|n| (n.clone(), FieldCache::default()))
                        .collect()
                })
                .collect(),
            table: p.table.map(|t| self.tables[t].clone()),
        });
        self.protos[id] = Some(proto.clone());
        Ok(proto)
    }
}
