//! Failures outside the caller's control: a store or a clock that fails
//! is 502, and a write past Sungma's own limits is 500.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod common;

use std::{ops::Range, sync::Arc};

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sungma::revision::Revision;
use sungma_clock::{Clock, ClockFault, DevClock, ManualClock, Reading};
use sungma_table::{
    TableError,
    item::Item,
    key::Key,
    memory::{MemorySequence, MemoryTable},
    read::{Consistency, ItemReader, Query},
    sequence::Sequence,
    write::{CommitError, ItemWriter, Work},
};
use sungma_write::http::{AppState, router};

use common::post;

/// A store that is down.
#[derive(Clone, Copy)]
struct Down;

fn down() -> TableError {
    TableError("the store is down".to_owned())
}

impl ItemReader for Down {
    async fn get(&self, _: &Key, _: Consistency) -> Result<Option<Item>, TableError> {
        Err(down())
    }

    async fn query(&self, _: &Query, _: Consistency) -> Result<Vec<(Vec<u8>, Item)>, TableError> {
        Err(down())
    }
}

impl ItemWriter for Down {
    fn max_steps(&self) -> usize {
        100
    }

    async fn commit(&self, _: Work) -> Result<(), CommitError> {
        Err(down().into())
    }
}

impl Sequence for Down {
    async fn next(&self, _: &Key, _: u64) -> Result<Range<u64>, TableError> {
        Err(down())
    }
}

/// The Write service's routes over the table, stamping writes from the
/// clock.
fn app<E, S, C>(table: E, sequence: S, clock: C) -> Router
where
    E: ItemReader + ItemWriter + Clone + Send + Sync + 'static,
    S: Sequence + Send + Sync + 'static,
    C: Clock + Send + Sync + 'static,
{
    let state = AppState::new(
        sungma_node::interner(&table, sequence),
        sungma_node::writer(&table, clock),
    );
    router(Arc::new(state))
}

fn memory() -> Router {
    app(
        Arc::new(MemoryTable::new()),
        Arc::new(MemorySequence::new()),
        DevClock::default(),
    )
}

fn readme(identity: &str) -> Value {
    json!({ "namespace": "file", "resource": "readme", "relation": "owner",
            "subject": { "identity": identity } })
}

/// Every route, with a body it would otherwise take.
fn requests() -> Vec<(&'static str, Value)> {
    let zookie = json!({ "revision": 1 });
    vec![
        ("/facts/write", json!({ "add": [readme("alice")] })),
        ("/facts/write", json!({ "retire": [readme("alice")] })),
        (
            "/namespaces/write",
            json!({ "create": { "file": { "owner": { "constraints": ["identity"] } } } }),
        ),
        (
            "/namespaces/write",
            json!({ "new_version": { "file": { "owner": { "constraints": ["identity"] } } }, "based_on": zookie }),
        ),
        (
            "/namespaces/write",
            json!({ "retire": "file", "based_on": zookie }),
        ),
    ]
}

#[tokio::test]
async fn a_store_that_fails_is_a_bad_gateway() {
    let app = app(Down, Down, DevClock::default());
    for (path, body) in requests() {
        let (status, reply) = post(&app, path, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{path}: {body}");
        assert!(
            reply["error"].as_str().unwrap().contains("down"),
            "{path}: {reply}"
        );
    }
}

/// A writer whose clock can't give a revision it trusts.
fn faulted() -> Router {
    let clock = ManualClock::new(Reading {
        revision: Revision(1),
        settled: Revision(1),
    });
    clock.fault(ClockFault::Drifted);
    app(
        Arc::new(MemoryTable::new()),
        Arc::new(MemorySequence::new()),
        clock,
    )
}

#[tokio::test]
async fn a_clock_that_fails_is_a_bad_gateway() {
    let app = faulted();
    let (status, reply) = post(
        &app,
        "/namespaces/write",
        json!({ "create": { "file": { "owner": { "constraints": ["identity"] } } } }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{reply}");
    assert!(
        reply["error"].as_str().unwrap().contains("drifted"),
        "{reply}"
    );
}

/// A body past the size limit is too large, not malformed.
#[tokio::test]
async fn a_body_past_the_limit_is_too_large() {
    let app = memory();
    let big = format!(
        r#"{{ "add": [], "pad": "{}" }}"#,
        "x".repeat(3 * 1024 * 1024)
    );
    let (status, _) = common::post_raw(&app, "/facts/write", &big, Some("application/json")).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

/// Running out of ids is Sungma's own limit, not the caller's mistake.
#[tokio::test]
async fn a_pool_with_no_ids_left_is_a_fault() {
    let sequence = Arc::new(MemorySequence::new());
    // The relation pool's counter, run out.
    let relations = Key::new((3u8, 1u8), 0u8);
    sequence.next(&relations, u64::MAX).await.unwrap();
    let app = app(Arc::new(MemoryTable::new()), sequence, DevClock::default());
    let (status, reply) = post(
        &app,
        "/namespaces/write",
        json!({ "create": { "file": { "owner": { "constraints": ["identity"] } } } }),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{reply}");
}
