//! Every kind of row has a partition tag of its own.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use std::collections::HashSet;

use sungma_schema::tags::ALL;

#[test]
fn no_two_kinds_of_row_share_a_tag() {
    let distinct: HashSet<_> = ALL.iter().collect();
    assert_eq!(distinct.len(), ALL.len());
}
