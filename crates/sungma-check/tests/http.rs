//! `POST /check` against the docs namespaces and facts from the core's
//! fixtures, and against stores that fail.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sungma::name::MAX_IDENTITY_BYTES;
use sungma_check::{
    Verdict,
    closure::MAX_DEPTH,
    http::{AppState, router},
};
use sungma_node::{
    CheckReader, Names,
    testkit::{TestResult, World},
};
use sungma_table::{
    TableError,
    item::Item,
    key::Key,
    memory::MemoryTable,
    read::{Consistency, ItemReader, Query},
};
use tower::ServiceExt;

const NAMESPACES: [&str; 3] = [
    include_str!("../../sungma/tests/fixtures/namespaces/group.json"),
    include_str!("../../sungma/tests/fixtures/namespaces/folder.json"),
    include_str!("../../sungma/tests/fixtures/namespaces/file.json"),
];
const FACTS: &str = include_str!("../../sungma/tests/fixtures/docs.facts.json");

type State<E = Arc<MemoryTable>> = AppState<Names<E>, CheckReader<E>>;

/// Check over the table.
fn on<E: Clone>(table: &E) -> State<E> {
    AppState::new(sungma_node::names(table), sungma_node::check_reader(table))
}

async fn state() -> TestResult<Arc<State>> {
    let world = World::load(&NAMESPACES, FACTS).await?;
    Ok(Arc::new(on(world.node().table())))
}

async fn post(
    app: Router,
    body: Value,
    headers: &[(&str, &str)],
) -> TestResult<(StatusCode, Value)> {
    let mut request = Request::post("/check").header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::from(body.to_string()))?;
    let response = app.oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((status, serde_json::from_slice(&bytes)?))
}

async fn check(state: &Arc<State>, body: Value) -> TestResult<(StatusCode, Value)> {
    post(router(state.clone()), body, &[]).await
}

fn field<'a>(reply: &'a Value, pointer: &str) -> &'a Value {
    reply.pointer(pointer).unwrap_or(&Value::Null)
}

fn text<'a>(reply: &'a Value, pointer: &str) -> TestResult<&'a str> {
    Ok(field(reply, pointer)
        .as_str()
        .ok_or_else(|| format!("no text at {pointer} in {reply}"))?)
}

/// Namespaces and facts take revisions from one clock: one for each
/// fixture namespace, then one for the facts, written together.
fn head() -> u64 {
    NAMESPACES.len() as u64 + 1
}

#[tokio::test]
async fn member_returns_the_zookie_it_was_decided_at() -> TestResult {
    let state = state().await?;
    let head = head();
    let (status, reply) = check(
        &state,
        json!({ "set": "file:design.md#viewer", "identity": "alice" }),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        reply,
        json!({ "request_id": "sungma-1", "verdict": "member", "zookie": { "revision": head } })
    );
    Ok(())
}

#[tokio::test]
async fn not_member_and_unknown() -> TestResult {
    let state = state().await?;
    let (_, reply) = check(
        &state,
        json!({ "set": "file:design.md#viewer", "identity": "bob" }),
    )
    .await?;
    assert_eq!(field(&reply, "/verdict"), "not_member");
    assert!(field(&reply, "/zookie").is_object());

    let (status, reply) = check(
        &state,
        json!({ "set": "file:design.md#reader", "identity": "bob" }),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        reply,
        json!({ "request_id": "sungma-2", "verdict": "unknown" })
    );
    Ok(())
}

#[tokio::test]
async fn a_subjectset_can_be_the_subject() -> TestResult {
    let state = state().await?;
    let (_, reply) = check(
        &state,
        json!({ "set": "folder:root#viewer", "subjectset": "group:eng#member" }),
    )
    .await?;
    assert_eq!(field(&reply, "/verdict"), "member");
    Ok(())
}

#[tokio::test]
async fn a_zookie_at_or_behind_the_head_is_accepted() -> TestResult {
    let state = state().await?;
    let head = head();
    let (_, reply) = check(
        &state,
        json!({ "set": "file:design.md#viewer", "identity": "alice", "zookie": { "revision": head } }),
    )
    .await?;
    assert_eq!(field(&reply, "/zookie/revision"), head);
    Ok(())
}

#[tokio::test]
async fn a_zookie_ahead_of_the_head_is_refused_and_audited() -> TestResult {
    let state = state().await?;
    let ahead = head() + 1;
    let (status, reply) = check(
        &state,
        json!({ "set": "file:design.md#viewer", "identity": "alice", "zookie": { "revision": ahead } }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(text(&reply, "/error")?.contains("ahead"));
    let records = state.audit.records();
    let record = records.first().ok_or("no record")?;
    assert!(matches!(record.verdict, Verdict::Failed(_)));
    Ok(())
}

#[tokio::test]
async fn headers_fill_the_audit_context() -> TestResult {
    let state = state().await?;
    let (_, reply) = post(
        router(state.clone()),
        json!({ "set": "file:design.md#viewer", "identity": "alice" }),
        &[("x-request-id", "r-42"), ("x-caller", "docs-service")],
    )
    .await?;
    assert_eq!(field(&reply, "/request_id"), "r-42");
    let records = state.audit.records();
    let [record] = records.as_slice() else {
        return Err(format!("expected one record, got {records:?}").into());
    };
    assert_eq!(record.context.request_id, "r-42");
    assert_eq!(record.context.caller, "docs-service");
    assert_eq!(record.request.set.resource().id().as_str(), "design.md");
    Ok(())
}

#[tokio::test]
async fn malformed_names_are_rejected() -> TestResult {
    let state = state().await?;
    for body in [
        json!({ "set": "file:design.md", "identity": "alice" }),
        json!({ "set": "design.md#viewer", "identity": "alice" }),
        json!({ "set": "file:design.md#viewer", "subjectset": "group:eng" }),
    ] {
        let (status, reply) = check(&state, body).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(text(&reply, "/error")?.starts_with("malformed"));
    }
    assert!(state.audit.records().is_empty());
    Ok(())
}

#[tokio::test]
async fn an_identity_outside_its_rules_is_rejected() -> TestResult {
    let state = state().await?;
    for (identity, error) in [
        ("bob\u{1b}[31m".to_owned(), "other than printable ASCII"),
        ("jos\u{e9}".to_owned(), "other than printable ASCII"),
        ("a b".to_owned(), "other than printable ASCII"),
        (String::new(), "an identity is empty"),
        ("x".repeat(MAX_IDENTITY_BYTES + 1), "longer than 512 bytes"),
    ] {
        let body = json!({ "set": "file:design.md#viewer", "identity": identity });
        let (status, reply) = check(&state, body).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{identity:?}");
        let message = text(&reply, "/error")?;
        assert!(message.contains(error), "{identity:?}: {message}");
    }
    assert!(state.audit.records().is_empty());
    let longest = "x".repeat(MAX_IDENTITY_BYTES);
    let body = json!({ "set": "file:design.md#viewer", "identity": longest });
    assert_eq!(check(&state, body).await?.0, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn a_resource_is_not_a_subject() -> TestResult {
    let state = state().await?;
    let body = json!({ "set": "file:design.md#parent", "subjectset": "folder:specs#..." });
    let (status, reply) = check(&state, body).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        field(&reply, "/error"),
        "'folder:specs#...' names a resource, not a subjectset"
    );
    assert!(state.audit.records().is_empty());
    Ok(())
}

#[tokio::test]
async fn two_subjects_are_rejected() -> TestResult {
    let state = state().await?;
    let (status, reply) = check(
        &state,
        json!({ "set": "folder:root#viewer", "identity": "alice", "subjectset": "group:eng#member" }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(field(&reply, "/request_id"), "sungma-1");
    assert!(field(&reply, "/error").is_string());
    assert!(state.audit.records().is_empty());
    Ok(())
}

#[tokio::test]
async fn no_subject_is_rejected() -> TestResult {
    let state = state().await?;
    let (status, reply) = check(&state, json!({ "set": "folder:root#viewer" })).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(field(&reply, "/error").is_string());
    Ok(())
}

/// Sends a raw body, so the JSON extractor can reject it.
async fn post_raw(
    state: &Arc<State>,
    body: &str,
    content_type: Option<&str>,
) -> TestResult<(StatusCode, Value)> {
    let mut request = Request::post("/check");
    if let Some(content_type) = content_type {
        request = request.header("content-type", content_type);
    }
    let request = request.body(Body::from(body.to_owned()))?;
    let response = router(state.clone()).oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let reply = serde_json::from_slice(&bytes)
        .map_err(|_| format!("not JSON: {}", String::from_utf8_lossy(&bytes)))?;
    Ok((status, reply))
}

#[tokio::test]
async fn rejected_bodies_get_json_errors() -> TestResult {
    let state = state().await?;
    let json = Some("application/json");
    let cases = [
        (
            r#"{"set":"file:design.md#viewer","identity":"alice"}"#,
            None,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        ("{", json, StatusCode::BAD_REQUEST),
        (r#"{"identity":"alice"}"#, json, StatusCode::BAD_REQUEST),
        (
            r#"{"set":"file:design.md#viewer","identty":"alice"}"#,
            json,
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (body, content_type, expected) in cases {
        let (status, reply) = post_raw(&state, body, content_type).await?;
        assert_eq!(status, expected, "{body}");
        assert!(text(&reply, "/request_id")?.starts_with("sungma-"));
        assert!(field(&reply, "/error").is_string());
    }
    Ok(())
}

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

#[tokio::test]
async fn a_store_that_fails_is_a_bad_gateway() -> TestResult {
    let app = router(Arc::new(on(&Down)));
    let body = json!({ "set": "file:readme#owner", "identity": "alice" });
    let (status, reply) = post(app, body, &[]).await?;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{reply}");
    assert!(text(&reply, "/error")?.contains("down"), "{reply}");
    Ok(())
}

/// A chain of groups longer than a check may walk.
#[tokio::test]
async fn a_check_past_the_depth_limit_is_a_fault() -> TestResult {
    let link = |from: usize, to: usize| {
        json!({ "namespace": "group", "resource": format!("g{from}"), "relation": "member",
                "subject": { "namespace": "group", "resource": format!("g{to}"), "relation": "member" } })
    };
    let chain: Vec<Value> = (0..=MAX_DEPTH).map(|n| link(n, n + 1)).collect();
    let group = r#"{ "group": { "member": { "constraints": ["group#member", "identity"] } } }"#;
    let world = World::load(&[group], &Value::from(chain).to_string()).await?;
    let state = Arc::new(on(world.node().table()));
    let (status, reply) = check(
        &state,
        json!({ "set": "group:g0#member", "identity": "alice" }),
    )
    .await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{reply}");
    Ok(())
}
