//! Regression tests for incremental layout and dependency validation.

use solor::{Pixels, inspect, node_store, style::Align, tree};

const MEASUREMENT_CACHE_SLOTS: usize = 3;

#[path = "../../src/capacity.rs"]
mod capacity;
#[path = "../../src/column.rs"]
mod column;
mod dependency_tests;
mod fixtures;
#[allow(dead_code, reason = "the fixture exercises a subset of the layout API")]
mod layout;
mod negotiation;
mod negotiation_tests;
mod tests;
