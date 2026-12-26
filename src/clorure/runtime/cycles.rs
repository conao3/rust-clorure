//! Frees globals that only their own closures keep alive.
//!
//! Every closure owns the globals it was created in, and a definition stores the closure in those
//! same globals. Reference counting alone never frees that cycle. The functions here compare the
//! strong count of each shared allocation with the references found by walking the globals. A
//! surplus means that something outside holds the allocation. References that the walk cannot see,
//! such as values captured by a host callback, also appear as a surplus, so the result errs
//! towards keeping the globals.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::clorure::backend::bytecode::SharedGlobals;
use crate::clorure::forms::Symbol;
use crate::clorure::runtime::value::{FnBody, FnValue, NativeFn, Value};

/// Protocol implementations keyed by method and type tag.
pub(crate) type ProtocolImpls = Arc<Mutex<HashMap<(Symbol, String), Value>>>;

#[derive(Default)]
struct Node {
    strong: usize,
    /// References found by the walk.
    found: usize,
    children: Vec<usize>,
}

/// Shared allocations keyed by address, with the references between them.
#[derive(Default)]
struct Graph<'a> {
    nodes: HashMap<usize, Node>,
    pending: Vec<(Option<usize>, &'a Value)>,
}

impl<'a> Graph<'a> {
    /// Records a reference and reports whether this is the first one to the allocation.
    fn refer<T: ?Sized>(&mut self, owner: Option<usize>, target: &Arc<T>) -> (usize, bool) {
        let id = address(target);
        if let Some(owner) = owner {
            self.nodes.entry(owner).or_default().children.push(id);
        }
        let node = self.nodes.entry(id).or_default();
        node.strong = Arc::strong_count(target);
        node.found += 1;
        (id, node.found == 1)
    }

    fn enqueue(&mut self, owner: usize, values: impl Iterator<Item = &'a Value>) {
        self.pending
            .extend(values.map(|value| (Some(owner), value)));
    }

    fn walk(&mut self) {
        while let Some((owner, value)) = self.pending.pop() {
            if let Some(meta) = value.meta() {
                self.pending
                    .extend(meta.values().map(|value| (owner, value)));
            }
            match value {
                Value::List(list) => self.refer_items(owner, &list.items),
                Value::Vector(vector) => self.refer_items(owner, &vector.items),
                Value::Set(set) => self.refer_items(owner, &set.entries),
                Value::Map(map) => {
                    if let (id, true) = self.refer(owner, &map.entries) {
                        let items = map.entries.iter().flat_map(|(key, value)| [key, value]);
                        self.enqueue(id, items);
                    }
                }
                Value::Fn(FnValue { body, .. }) | Value::Macro(FnValue { body, .. }) => {
                    match body {
                        FnBody::Native(function) => {
                            self.refer(owner, function);
                        }
                        FnBody::Closure(closure) => {
                            if let (id, true) = self.refer(owner, closure) {
                                self.refer(Some(id), closure.globals());
                                self.enqueue(id, closure.captured());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn refer_items(&mut self, owner: Option<usize>, items: &'a Arc<Vec<Value>>) {
        if let (id, true) = self.refer(owner, items) {
            self.enqueue(id, items.iter());
        }
    }

    /// Returns the allocations that outside references keep reachable.
    fn externally_reachable(&self) -> HashSet<usize> {
        let mut pending: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.strong > node.found)
            .map(|(id, _)| *id)
            .collect();
        let mut reached = HashSet::new();
        while let Some(id) = pending.pop() {
            if reached.insert(id) {
                pending.extend(&self.nodes[&id].children);
            }
        }
        reached
    }
}

fn address<T: ?Sized>(target: &Arc<T>) -> usize {
    Arc::as_ptr(target).cast::<()>() as usize
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Empties the globals and protocol implementations when only the caller and the values stored in
/// them refer to them.
///
/// The caller owns one reference to each argument and to each dispatcher. Every dispatcher owns
/// one reference to `impls`.
pub(crate) fn release_globals(
    globals: &SharedGlobals,
    impls: &ProtocolImpls,
    dispatchers: &[NativeFn],
) {
    let (globals_held, impls_held) = {
        let global_values = lock(globals);
        let impl_values = lock(impls);
        let mut graph = Graph::default();
        let (globals_id, _) = graph.refer(None, globals);
        let (impls_id, _) = graph.refer(None, impls);
        for dispatcher in dispatchers {
            let (id, _) = graph.refer(None, dispatcher);
            graph.refer(Some(id), impls);
        }
        graph.enqueue(globals_id, global_values.values());
        graph.enqueue(impls_id, impl_values.values());
        graph.walk();
        let held = graph.externally_reachable();
        (held.contains(&globals_id), held.contains(&impls_id))
    };
    if globals_held {
        return;
    }
    // The values are dropped after the locks are released.
    let _globals = std::mem::take(&mut *lock(globals));
    if !impls_held {
        let _impls = std::mem::take(&mut *lock(impls));
    }
}
