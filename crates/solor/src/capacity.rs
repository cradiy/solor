use std::collections::HashSet;
use std::hash::{BuildHasher, Hash};

pub(crate) fn shrink_target(capacity: usize, active: usize) -> Option<usize> {
    const MIN_CAPACITY: usize = 64;
    (capacity > MIN_CAPACITY && active.saturating_mul(4) < capacity)
        .then(|| active.saturating_mul(2).max(MIN_CAPACITY))
}

pub(crate) fn maybe_shrink_set<T: Eq + Hash>(set: &mut HashSet<T, impl BuildHasher>) {
    if let Some(target) = shrink_target(set.capacity(), set.len()) {
        set.shrink_to(target);
    }
}

pub(crate) fn maybe_shrink_vec<T>(vec: &mut Vec<T>) {
    maybe_shrink_vec_for(vec, vec.len());
}

pub(crate) fn maybe_shrink_vec_for<T>(vec: &mut Vec<T>, active_len: usize) {
    if let Some(target) = shrink_target(vec.capacity(), active_len) {
        vec.shrink_to(target);
    }
}
