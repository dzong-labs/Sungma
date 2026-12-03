//! Ids print bare, for messages whose names aren't at hand.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use sungma::id::{NamespaceId, RelationId};

#[test]
fn an_id_prints_its_number() {
    assert_eq!(NamespaceId(7).to_string(), "7");
    assert_eq!(RelationId(42).to_string(), "42");
}
