//! The memory table and sequence pass every table test.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use sungma_table::{
    memory::{MemorySequence, MemoryTable},
    table_tests,
};

table_tests!(MemoryTable::new(), MemorySequence::new());
