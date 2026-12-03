//! The row writer over the memory table.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use sungma_write::testkit::rows::MakeMemory;

sungma_write::row_writer_tests!(MakeMemory);
