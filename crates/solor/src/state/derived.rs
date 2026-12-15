use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;

use anyhow::Result;
use slotmap::{SlotMap, new_key_type};

use super::{
    Signal, SignalEntry, SignalId, SignalKey, StateError, maybe_shrink_map, maybe_shrink_vec,
};
use crate::style::Property;
use crate::tree::NodeId;

new_key_type! {
    pub(super) struct DerivedKey;
}

pub(super) trait SignalLookup {
    fn read_any(&self, id: SignalId) -> std::result::Result<&dyn Any, StateError>;
}

/// Read-only state view passed to `derived` computations, recording signal reads.
pub struct ReadContext<'a> {
    lookup: &'a dyn SignalLookup,
    deps: RefCell<Vec<SignalId>>,
}

impl<'a> ReadContext<'a> {
    pub(super) fn new(lookup: &'a dyn SignalLookup) -> Self {
        Self {
            lookup,
            deps: RefCell::new(Vec::new()),
        }
    }

    /// Reads a live signal and records it as a dependency of this derivation.
    pub fn read<S: 'static>(&self, signal: Signal<S>) -> std::result::Result<&S, StateError> {
        let value = self
            .lookup
            .read_any(signal.id())?
            .downcast_ref()
            .ok_or(StateError::InvalidSignal)?;
        self.record_dep(signal.id());
        Ok(value)
    }

    /// Reads a reactive property and records its backing signal (if any) as a dependency.
    pub fn read_prop<T: Clone + 'static>(
        &self,
        prop: &Property<T>,
    ) -> std::result::Result<T, StateError> {
        prop.read_with(|id| {
            let value = self.lookup.read_any(id)?;
            self.record_dep(id);
            Ok(value)
        })
    }

    fn record_dep(&self, id: SignalId) {
        let mut deps = self.deps.borrow_mut();
        if !deps.contains(&id) {
            deps.push(id);
        }
    }

    pub(super) fn into_deps(self) -> Vec<SignalId> {
        self.deps.into_inner()
    }
}

type EvalFn = Box<dyn FnMut(&ReadContext<'_>) -> Result<Box<dyn Any>>>;
type ApplyFn = fn(&mut dyn Any, Box<dyn Any>) -> bool;

pub(super) struct DerivedEntry {
    pub(super) owner: Option<NodeId>,
    pub(super) output: SignalKey,
    pub(super) depth: u32,
    pub(super) deps: Vec<SignalKey>,
    pub(super) dirty_index: Option<usize>,
    pub(super) eval: Option<EvalFn>,
    pub(super) apply: ApplyFn,
}

#[derive(Default)]
pub(super) struct DerivedStore {
    pub(super) entries: SlotMap<DerivedKey, DerivedEntry>,
    pub(super) by_output: HashMap<SignalKey, DerivedKey>,
    by_source: HashMap<SignalKey, Vec<DerivedKey>>,
    by_owner: HashMap<NodeId, Vec<DerivedKey>>,
    dirty: Vec<DerivedKey>,
}

impl DerivedStore {
    pub(super) fn register<T: PartialEq + 'static>(
        &mut self,
        owner: Option<NodeId>,
        output: SignalKey,
        deps: Vec<SignalKey>,
        compute: impl Fn(&ReadContext<'_>) -> Result<T> + 'static,
    ) {
        let depth = self.compute_depth(&deps);
        let eval: EvalFn = Box::new(move |cx| Ok(Box::new(compute(cx)?)));
        let apply: ApplyFn = apply_typed::<T>;
        let key = self.entries.insert(DerivedEntry {
            owner,
            output,
            depth,
            deps: Vec::new(),
            dirty_index: None,
            eval: Some(eval),
            apply,
        });
        self.by_output.insert(output, key);
        if let Some(owner_node) = owner {
            self.by_owner.entry(owner_node).or_default().push(key);
        }
        self.attach_deps(key, &deps);
        self.entries[key].deps = deps;
    }

    pub(super) fn mark_signal_dirty(&mut self, source: SignalKey) {
        let Some(subscribers) = self.by_source.get(&source) else {
            return;
        };
        for &dkey in subscribers {
            let entry = &mut self.entries[dkey];
            if entry.dirty_index.is_none() {
                entry.dirty_index = Some(self.dirty.len());
                self.dirty.push(dkey);
            }
        }
    }

    pub(super) fn pop_shallowest_dirty(&mut self) -> Option<DerivedKey> {
        if self.dirty.is_empty() {
            return None;
        }
        let (min_pos, _) = self
            .dirty
            .iter()
            .enumerate()
            .min_by_key(|(_, key)| self.entries[**key].depth)
            .expect("non-empty dirty derived queue");
        let key = self.dirty.swap_remove(min_pos);
        if let Some(&moved) = self.dirty.get(min_pos) {
            self.entries[moved].dirty_index = Some(min_pos);
        }
        self.entries[key].dirty_index = None;
        Some(key)
    }

    pub(super) fn update_deps(
        &mut self,
        dkey: DerivedKey,
        next_deps: Vec<SignalKey>,
        signals: &mut SlotMap<SignalKey, SignalEntry>,
    ) {
        let prev_deps = std::mem::take(&mut self.entries[dkey].deps);
        for &dep in &prev_deps {
            if !next_deps.contains(&dep) {
                self.detach_dep(dkey, dep, signals);
            }
        }
        for &dep in &next_deps {
            if !prev_deps.contains(&dep) {
                self.by_source.entry(dep).or_default().push(dkey);
            }
        }
        let depth = self.compute_depth(&next_deps);
        let entry = &mut self.entries[dkey];
        entry.deps = next_deps;
        entry.depth = depth;
    }

    pub(super) fn has_subscribers(&self, source: SignalKey) -> bool {
        self.by_source
            .get(&source)
            .is_some_and(|subscribers| !subscribers.is_empty())
    }

    pub(super) fn dirty_count(&self) -> usize {
        self.dirty.len()
    }

    pub(super) fn remove_by_owner(
        &mut self,
        owner: NodeId,
        signals: &mut SlotMap<SignalKey, SignalEntry>,
    ) {
        let Some(owned) = self.by_owner.remove(&owner) else {
            return;
        };
        for dkey in owned {
            self.remove_entry(dkey, signals);
        }
    }

    pub(super) fn remove_by_signal(
        &mut self,
        signal: SignalKey,
        signals: &mut SlotMap<SignalKey, SignalEntry>,
    ) {
        if let Some(dkey) = self.by_output.remove(&signal) {
            self.remove_entry(dkey, signals);
        }
        if let Some(subscribers) = self.by_source.remove(&signal) {
            for dkey in subscribers {
                if let Some(entry) = self.entries.get_mut(dkey) {
                    entry.deps.retain(|&dep| dep != signal);
                }
                let depth = self
                    .entries
                    .get(dkey)
                    .map(|entry| self.compute_depth(&entry.deps));
                if let (Some(depth), Some(entry)) = (depth, self.entries.get_mut(dkey)) {
                    entry.depth = depth;
                }
            }
        }
    }

    fn compute_depth(&self, deps: &[SignalKey]) -> u32 {
        deps.iter()
            .filter_map(|dep| self.by_output.get(dep))
            .filter_map(|dkey| self.entries.get(*dkey))
            .map(|entry| entry.depth)
            .max()
            .map_or(1, |max_depth| max_depth.saturating_add(1))
    }

    fn attach_deps(&mut self, dkey: DerivedKey, deps: &[SignalKey]) {
        for &dep in deps {
            self.by_source.entry(dep).or_default().push(dkey);
        }
    }

    fn detach_dep(
        &mut self,
        dkey: DerivedKey,
        dep: SignalKey,
        signals: &mut SlotMap<SignalKey, SignalEntry>,
    ) {
        let empty = if let Some(list) = self.by_source.get_mut(&dep) {
            list.retain(|&candidate| candidate != dkey);
            if list.is_empty() {
                true
            } else {
                maybe_shrink_vec(list);
                false
            }
        } else {
            false
        };
        if empty {
            self.by_source.remove(&dep);
            if let Some(source) = signals.get(dep)
                && source.retire_after_unbind
                && source.bindings.is_empty()
            {
                signals.remove(dep);
            }
        }
    }

    fn remove_entry(&mut self, dkey: DerivedKey, signals: &mut SlotMap<SignalKey, SignalEntry>) {
        let Some(entry) = self.entries.remove(dkey) else {
            return;
        };
        if let Some(index) = entry.dirty_index {
            self.dirty.swap_remove(index);
            if let Some(&moved) = self.dirty.get(index) {
                self.entries[moved].dirty_index = Some(index);
            }
        }
        self.by_output.remove(&entry.output);
        if let Some(owner) = entry.owner
            && let Some(list) = self.by_owner.get_mut(&owner)
        {
            list.retain(|&candidate| candidate != dkey);
            if list.is_empty() {
                self.by_owner.remove(&owner);
            }
        }
        for dep in entry.deps {
            self.detach_dep(dkey, dep, signals);
        }
    }

    pub(super) fn is_derived(&self, output: SignalKey) -> bool {
        self.by_output.contains_key(&output)
    }

    pub(super) fn owner_of(&self, output: SignalKey) -> Option<NodeId> {
        self.by_output
            .get(&output)
            .and_then(|&dkey| self.entries.get(dkey))
            .and_then(|entry| entry.owner)
    }

    pub(super) fn subscriber_count(&self, source: SignalKey) -> usize {
        self.by_source.get(&source).map_or(0, Vec::len)
    }

    pub(super) fn subscriber_outputs(
        &self,
        source: SignalKey,
    ) -> impl Iterator<Item = SignalKey> + '_ {
        self.by_source
            .get(&source)
            .into_iter()
            .flatten()
            .filter_map(|&dkey| self.entries.get(dkey).map(|entry| entry.output))
    }

    pub(super) fn shrink_if_sparse(&mut self) {
        maybe_shrink_map(&mut self.by_output);
        maybe_shrink_map(&mut self.by_source);
        maybe_shrink_map(&mut self.by_owner);
        maybe_shrink_vec(&mut self.dirty);
    }
}

fn apply_typed<T: PartialEq + 'static>(slot: &mut dyn Any, next: Box<dyn Any>) -> bool {
    let slot = slot
        .downcast_mut::<T>()
        .expect("derived output type matches slot");
    let next = next
        .downcast::<T>()
        .expect("derived computation result type matches slot");
    if *slot == *next {
        return false;
    }
    *slot = *next;
    true
}
