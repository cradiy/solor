//! Explicit signal-to-node bindings with batched, deduplicated updates.

mod derived;
mod signal_vec;
pub use derived::ReadContext;
pub use signal_vec::SignalVec;

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;

use slotmap::{SlotMap, new_key_type};

use crate::capacity::{maybe_shrink_vec, maybe_shrink_vec_for, shrink_target};
use crate::tree::{NodeId, Tree, TreeError};

pub(crate) fn maybe_shrink_map<K: Eq + Hash, V>(map: &mut HashMap<K, V, impl BuildHasher>) {
    if let Some(target) = shrink_target(map.capacity(), map.len()) {
        map.shrink_to(target);
    }
}

new_key_type! {
    struct SignalKey;
    struct BindingKey;
}

/// Runtime-local identity for tracking and disposing signals of different types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SignalId {
    owner: NodeId,
    key: SignalKey,
}

/// A typed, non-owning signal handle. Dropping it does not remove the signal.
pub struct Signal<S> {
    id: SignalId,
    marker: PhantomData<fn(S) -> S>,
}

impl<S> Signal<S> {
    /// Returns the identity without granting untyped access to the stored value.
    pub fn id(self) -> SignalId {
        self.id
    }
}

impl<S> PartialEq for Signal<S> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<S> Eq for Signal<S> {}

impl<S> std::hash::Hash for Signal<S> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<S> Copy for Signal<S> {}

impl<S> Clone for Signal<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> fmt::Debug for Signal<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signal")
            .field("owner", &self.id.owner)
            .field("key", &self.id.key)
            .finish()
    }
}

/// A non-owning handle used to explicitly cancel a binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BindingId {
    owner: NodeId,
    key: BindingKey,
}

/// A rejected operation. Invalid handles do not change runtime state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateError {
    /// The signal handle is stale or belongs to another runtime.
    InvalidSignal,
    /// The binding is no longer live in this runtime.
    InvalidBinding,
    /// The underlying tree rejected the node operation.
    Tree(TreeError),
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignal => f.write_str("invalid signal handle"),
            Self::InvalidBinding => f.write_str("invalid binding handle"),
            Self::Tree(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tree(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TreeError> for StateError {
    fn from(error: TreeError) -> Self {
        Self::Tree(error)
    }
}

struct SignalEntry {
    // True only while every live subscriber is already pending.
    all_queued: bool,
    retire_after_unbind: bool,
    type_name: &'static str,
    write_count: u64,
    last_write_epoch: u64,
    value: Box<dyn Any>,
    bindings: Vec<BindingKey>,
}

type Apply<N> = Box<dyn FnMut(&dyn Any, &mut N)>;

struct Binding<N> {
    node: NodeId,
    signal: SignalKey,
    signal_index: usize,
    node_index: usize,
    pending_index: Option<usize>,
    apply: Apply<N>,
}

struct Bindings<N> {
    entries: SlotMap<BindingKey, Binding<N>>,
    by_node: HashMap<NodeId, Vec<BindingKey>>,
    pending: Vec<BindingKey>,
}

impl<N> Bindings<N> {
    fn new() -> Self {
        Self {
            entries: SlotMap::with_key(),
            by_node: HashMap::new(),
            pending: Vec::new(),
        }
    }

    fn queue(&mut self, key: BindingKey) {
        let binding = &mut self.entries[key];
        if binding.pending_index.is_none() {
            binding.pending_index = Some(self.pending.len());
            self.pending.push(key);
        }
    }

    fn remove_pending(&mut self, index: usize) {
        self.pending.swap_remove(index);
        if let Some(&moved) = self.pending.get(index) {
            self.entries[moved].pending_index = Some(index);
        }
    }

    fn remove(
        &mut self,
        key: BindingKey,
        signals: &mut SlotMap<SignalKey, SignalEntry>,
        derived: &derived::DerivedStore,
    ) {
        let binding = self.entries.remove(key).expect("binding is live");
        if let Some(index) = binding.pending_index {
            self.remove_pending(index);
        }

        let signal_bindings = &mut signals[binding.signal].bindings;
        signal_bindings.swap_remove(binding.signal_index);
        if let Some(&moved) = signal_bindings.get(binding.signal_index) {
            self.entries[moved].signal_index = binding.signal_index;
        }
        maybe_shrink_vec(signal_bindings);

        let node_bindings = self
            .by_node
            .get_mut(&binding.node)
            .expect("node is indexed");
        node_bindings.swap_remove(binding.node_index);
        if let Some(&moved) = node_bindings.get(binding.node_index) {
            self.entries[moved].node_index = binding.node_index;
        }
        if node_bindings.is_empty() {
            self.by_node.remove(&binding.node);
        }

        let source = &signals[binding.signal];
        if source.retire_after_unbind
            && source.bindings.is_empty()
            && !derived.has_subscribers(binding.signal)
        {
            signals.remove(binding.signal);
        }
        // Release user captures only after every index is consistent.
        drop(binding);
    }
}

type DisposeItems<N> = fn(Box<dyn Any>, &mut Runtime<N>);

/// Owns a tree, signals, and explicit one-source bindings.
///
/// Callbacks can edit their target payload but cannot access the runtime through
/// their arguments. Execution order is unspecified. Signals need explicit removal;
/// node removal automatically cancels its bindings. No thread synchronization or
/// automatic dependency tracking is provided.
pub struct Runtime<N> {
    tree: Tree<N>,
    signals: SlotMap<SignalKey, SignalEntry>,
    bindings: Bindings<N>,
    derived: derived::DerivedStore,
    vector_disposers: HashMap<SignalKey, DisposeItems<N>>,
    signal_epoch: u64,
    inspection_revision: u64,
}

impl<N> Runtime<N> {
    /// Creates a runtime with one root node.
    pub fn new(root: N) -> Self {
        Self {
            tree: Tree::new(root),
            signals: SlotMap::with_key(),
            bindings: Bindings::new(),
            derived: derived::DerivedStore::default(),
            vector_disposers: HashMap::new(),
            signal_epoch: 1,
            inspection_revision: 0,
        }
    }

    /// An immutable view; structural changes must go through the runtime.
    pub fn tree(&self) -> &Tree<N> {
        &self.tree
    }

    /// Appends a state node beneath a live parent.
    pub fn append(&mut self, parent: NodeId, value: N) -> Result<NodeId, TreeError> {
        self.tree.append(parent, value)
    }

    /// Cancels affected bindings before their node payloads are dropped.
    pub fn remove_subtree(&mut self, node: NodeId) -> Result<usize, TreeError> {
        let Self {
            tree,
            signals,
            bindings,
            derived,
            ..
        } = self;
        let removed = tree.remove_subtree_with(node, |node| {
            derived.remove_by_owner(node, signals);
            while let Some(&key) = bindings.by_node.get(&node).and_then(|keys| keys.last()) {
                bindings.remove(key, signals, derived);
            }
        })?;
        self.invalidate_inspection();
        self.shrink_if_sparse();
        Ok(removed)
    }

    pub(crate) fn shrink_if_sparse(&mut self) {
        maybe_shrink_map(&mut self.bindings.by_node);
        let active_pending = self.bindings.entries.len().max(self.bindings.pending.len());
        maybe_shrink_vec_for(&mut self.bindings.pending, active_pending);
        maybe_shrink_map(&mut self.vector_disposers);
        self.derived.shrink_if_sparse();
    }

    /// Stores an initial value and returns its typed handle.
    pub fn create_signal<S: 'static>(&mut self, value: S) -> Signal<S> {
        self.invalidate_inspection();
        let key = self.signals.insert(SignalEntry {
            all_queued: true,
            retire_after_unbind: false,
            type_name: std::any::type_name::<S>(),
            write_count: 0,
            last_write_epoch: 0,
            value: Box::new(value),
            bindings: Vec::new(),
        });
        Signal {
            id: SignalId {
                owner: self.tree.root(),
                key,
            },
            marker: PhantomData,
        }
    }

    /// Creates a derived signal initialized immediately from `compute`, tracking read sources.
    pub fn create_derived<T: PartialEq + 'static>(
        &mut self,
        owner: Option<NodeId>,
        compute: impl Fn(&ReadContext<'_>) -> anyhow::Result<T> + 'static,
    ) -> anyhow::Result<Signal<T>> {
        if let Some(node) = owner
            && self.tree.get(node).is_none()
        {
            return Err(StateError::Tree(TreeError::InvalidNode(node)).into());
        }
        let read_cx = ReadContext::new(self);
        let initial = compute(&read_cx)?;
        let deps: Vec<SignalKey> = read_cx.into_deps().into_iter().map(|id| id.key).collect();
        let output = self.create_signal(initial);
        self.derived.register(owner, output.id.key, deps, compute);
        Ok(output)
    }

    /// Borrows the current value of a live signal.
    pub fn read<S: 'static>(&self, signal: Signal<S>) -> Result<&S, StateError> {
        self.signal_value(signal.id)?
            .downcast_ref()
            .ok_or(StateError::InvalidSignal)
    }

    pub(crate) fn signal_value(&self, id: SignalId) -> Result<&dyn Any, StateError> {
        Ok(self.signal(id)?.value.as_ref())
    }

    /// Replaces a changed value and schedules only its subscribers.
    ///
    /// Returns `false` when `PartialEq` considers the value unchanged. Queue
    /// updates finish before the old value is dropped, including if it panics.
    pub fn set<S: PartialEq + 'static>(
        &mut self,
        signal: Signal<S>,
        value: S,
    ) -> Result<bool, StateError> {
        self.signal(signal.id)?;
        let entry = &mut self.signals[signal.id.key];
        let stored = entry
            .value
            .downcast_mut::<S>()
            .expect("signal type matches its handle");
        if *stored == value {
            return Ok(false);
        }
        let old = std::mem::replace(stored, value);
        self.queue_subscribers(signal.id.key);
        drop(old);
        Ok(true)
    }

    /// Publishes a frame value to its subscribers before recording, leaving other signals queued.
    pub(crate) fn publish_for_frame<S: PartialEq + 'static>(
        &mut self,
        signal: Signal<S>,
        value: S,
    ) -> Result<(), StateError> {
        self.set(signal, value)?;
        for index in 0..self.signals[signal.id.key].bindings.len() {
            let key = self.signals[signal.id.key].bindings[index];
            if let Some(pending) = self.bindings.entries[key].pending_index {
                self.bindings.remove_pending(pending);
                self.apply_binding(key);
            }
        }
        Ok(())
    }

    /// Mutates the stored value directly and queues subscribers for the next flush.
    /// Every call publishes, including edits that unwind after partially modifying the value.
    pub fn update_in_place<S: 'static, R>(
        &mut self,
        signal: Signal<S>,
        edit: impl FnOnce(&mut S) -> R,
    ) -> Result<R, StateError> {
        self.notify(signal)?;
        let stored = self.signals[signal.id.key]
            .value
            .downcast_mut::<S>()
            .expect("signal type matches its handle");
        Ok(edit(stored))
    }

    /// Queues subscribers after an edit through shared or interior-mutable state.
    pub fn notify<S: 'static>(&mut self, signal: Signal<S>) -> Result<(), StateError> {
        self.signal(signal.id)?;
        self.queue_subscribers(signal.id.key);
        Ok(())
    }

    fn queue_subscribers(&mut self, key: SignalKey) {
        self.invalidate_inspection();
        self.derived.mark_signal_dirty(key);
        let epoch = self.signal_epoch;
        let entry = &mut self.signals[key];
        entry.write_count = entry.write_count.saturating_add(1);
        entry.last_write_epoch = epoch;
        if !entry.all_queued {
            for &key in &entry.bindings {
                self.bindings.queue(key);
            }
            entry.all_queued = true;
        }
    }

    /// Registers a callback and queues its initial application for the next flush.
    pub fn bind<S: 'static>(
        &mut self,
        signal: Signal<S>,
        node: NodeId,
        apply: impl FnMut(&S, &mut N) + 'static,
    ) -> Result<BindingId, StateError> {
        self.bind_value(signal, node, true, apply)
    }

    pub(crate) fn bind_value<S: 'static>(
        &mut self,
        signal: Signal<S>,
        node: NodeId,
        initial: bool,
        mut apply: impl FnMut(&S, &mut N) + 'static,
    ) -> Result<BindingId, StateError> {
        self.register_binding(
            signal.id,
            node,
            initial,
            Box::new(move |value, node| {
                apply(
                    value
                        .downcast_ref::<S>()
                        .expect("binding source type matches"),
                    node,
                );
            }),
        )
    }

    pub(crate) fn observe(
        &mut self,
        signal: SignalId,
        target: NodeId,
        invalidate: impl Fn() + 'static,
    ) -> Result<BindingId, StateError> {
        self.register_binding(signal, target, false, Box::new(move |_, _| invalidate()))
    }

    pub(crate) fn register_binding(
        &mut self,
        signal: SignalId,
        node: NodeId,
        initial: bool,
        apply: Apply<N>,
    ) -> Result<BindingId, StateError> {
        self.signal(signal)?;
        if self.tree.get(node).is_none() {
            return Err(TreeError::InvalidNode(node).into());
        }

        self.invalidate_inspection();
        let signal_bindings = &mut self.signals[signal.key].bindings;
        let node_bindings = self.bindings.by_node.entry(node).or_default();
        let key = self.bindings.entries.insert(Binding {
            node,
            signal: signal.key,
            signal_index: signal_bindings.len(),
            node_index: node_bindings.len(),
            pending_index: None,
            apply,
        });
        signal_bindings.push(key);
        node_bindings.push(key);
        if self.bindings.pending.capacity() < self.bindings.entries.len() {
            self.bindings
                .pending
                .reserve(self.bindings.entries.len() - self.bindings.pending.len());
        }
        if initial {
            self.bindings.queue(key);
        } else {
            self.signals[signal.key].all_queued = false;
        }
        Ok(BindingId {
            owner: self.tree.root(),
            key,
        })
    }

    /// Removes a binding and cancels its pending delivery.
    pub fn unbind(&mut self, binding: BindingId) -> Result<(), StateError> {
        if binding.owner != self.tree.root() || !self.bindings.entries.contains_key(binding.key) {
            return Err(StateError::InvalidBinding);
        }
        self.invalidate_inspection();
        self.bindings
            .remove(binding.key, &mut self.signals, &self.derived);
        Ok(())
    }

    /// Removes a signal and all its bindings, including queued applications.
    pub fn remove_signal<S: 'static>(&mut self, signal: Signal<S>) -> Result<(), StateError> {
        self.remove_signal_by_id(signal.id)
    }

    /// Removes a signal by identity, including its bindings and pending work.
    pub fn remove_signal_by_id(&mut self, id: SignalId) -> Result<(), StateError> {
        self.signal(id)?;
        self.invalidate_inspection();
        self.derived.remove_by_signal(id.key, &mut self.signals);
        self.signals[id.key].retire_after_unbind = false;
        while let Some(&key) = self.signals[id.key].bindings.last() {
            self.bindings.remove(key, &mut self.signals, &self.derived);
        }
        let entry = self.signals.remove(id.key).expect("validated signal");
        if let Some(dispose) = self.vector_disposers.remove(&id.key) {
            dispose(entry.value, self);
        }
        self.shrink_if_sparse();
        Ok(())
    }

    /// Applies pending bindings with the latest values, without scanning the tree.
    ///
    /// A panicking callback is consumed; remaining tasks stay pending. Changes to
    /// its target are not rolled back and the panic propagates to the caller.
    pub fn flush(&mut self) -> usize {
        let mut applied = self.flush_derived();
        while let Some(key) = self.bindings.pending.pop() {
            self.apply_binding(key);
            applied += 1;
        }
        applied
    }

    fn flush_derived(&mut self) -> usize {
        let mut updated = 0;
        let max_steps = self.derived.entries.len().saturating_mul(8).max(16);
        let mut steps = 0;
        while let Some(dkey) = self.derived.pop_shallowest_dirty() {
            steps += 1;
            if steps > max_steps {
                log::error!("aborted derived signal flush after {steps} steps (possible cycle)");
                break;
            }
            let Some(mut eval) = self.derived.entries[dkey].eval.take() else {
                continue;
            };
            let output_key = self.derived.entries[dkey].output;
            let read_cx = ReadContext::new(self);
            let result = eval(&read_cx);
            let next_deps: Vec<SignalKey> =
                read_cx.into_deps().into_iter().map(|id| id.key).collect();
            if self.derived.entries.contains_key(dkey) {
                self.derived.entries[dkey].eval = Some(eval);
                self.invalidate_inspection();
                self.derived.update_deps(dkey, next_deps, &mut self.signals);
                let apply = self.derived.entries[dkey].apply;
                match result {
                    Ok(next) => {
                        if apply(self.signals[output_key].value.as_mut(), next) {
                            self.queue_subscribers(output_key);
                        }
                        updated += 1;
                    }
                    Err(error) => {
                        log::error!("derived signal computation failed: {error:#}");
                    }
                }
            }
        }
        updated
    }

    fn apply_binding(&mut self, key: BindingKey) {
        let binding = &mut self.bindings.entries[key];
        binding.pending_index = None;
        let signal = &mut self.signals[binding.signal];
        signal.all_queued = false;
        let node = self
            .tree
            .get_mut(binding.node)
            .expect("binding target is live");
        (binding.apply)(&*signal.value, node);
    }

    /// Returns the number of pending updates tracked by the runtime.
    pub fn pending_count(&self) -> usize {
        self.bindings.pending.len() + self.derived.dirty_count()
    }

    /// Returns the number of live signal bindings.
    pub fn binding_count(&self) -> usize {
        self.bindings.entries.len()
    }

    /// Returns the number of live signals across all value types.
    pub fn signal_count(&self) -> usize {
        self.signals.len()
    }

    fn invalidate_inspection(&mut self) {
        self.inspection_revision = self.inspection_revision.wrapping_add(1);
    }

    pub(crate) fn inspection_revision(&self) -> u64 {
        self.inspection_revision
    }

    pub(crate) fn advance_signal_epoch(&mut self) {
        self.signal_epoch = self.signal_epoch.saturating_add(1);
    }

    pub(crate) fn inspect_signals(
        &self,
        ignored_signals: &std::collections::HashSet<SignalId>,
        ignored_targets: &std::collections::HashSet<NodeId>,
    ) -> Vec<crate::inspect::InspectorSignalInfo> {
        use slotmap::Key;
        use std::collections::HashSet;

        let root = self.tree.root();
        let mut ignored: HashSet<SignalKey> = HashSet::new();
        for (key, _) in &self.signals {
            let id = SignalId { owner: root, key };
            if ignored_signals.contains(&id)
                || self
                    .derived
                    .owner_of(key)
                    .is_some_and(|owner| ignored_targets.contains(&owner))
            {
                ignored.insert(key);
            }
        }

        // Exclude signals that exclusively feed inspector-ignored bindings/derivations.
        if !ignored.is_empty() || !ignored_targets.is_empty() {
            loop {
                let mut added = false;
                for (key, entry) in &self.signals {
                    if ignored.contains(&key) {
                        continue;
                    }
                    let derived_sub_count = self.derived.subscriber_count(key);
                    if entry.bindings.is_empty() && derived_sub_count == 0 {
                        continue;
                    }
                    let all_bindings_ignored = entry.bindings.iter().all(|&bkey| {
                        self.bindings
                            .entries
                            .get(bkey)
                            .is_some_and(|b| ignored_targets.contains(&b.node))
                    });
                    let all_derived_ignored = self
                        .derived
                        .subscriber_outputs(key)
                        .all(|out| ignored.contains(&out));
                    if all_bindings_ignored && all_derived_ignored {
                        ignored.insert(key);
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
        }

        let mut out: Vec<crate::inspect::InspectorSignalInfo> = self
            .signals
            .iter()
            .filter(|(key, _)| !ignored.contains(key))
            .map(|(key, entry)| crate::inspect::InspectorSignalInfo {
                id: SignalId { owner: root, key },
                display_id: (key.data().as_ffi() & 0xffff_ffff) as u32,
                type_name: entry.type_name,
                is_derived: self.derived.is_derived(key),
                binding_count: entry.bindings.len(),
                derived_subscriber_count: self.derived.subscriber_count(key),
                write_count: entry.write_count,
                changed_last_frame: entry.last_write_epoch == self.signal_epoch,
            })
            .collect();
        out.sort_by_key(|info| info.display_id);
        out
    }

    fn signal(&self, id: SignalId) -> Result<&SignalEntry, StateError> {
        if id.owner != self.tree.root() {
            return Err(StateError::InvalidSignal);
        }
        self.signals.get(id.key).ok_or(StateError::InvalidSignal)
    }
}

impl<N> derived::SignalLookup for Runtime<N> {
    fn read_any(&self, id: SignalId) -> Result<&dyn Any, StateError> {
        self.signal_value(id)
    }
}
