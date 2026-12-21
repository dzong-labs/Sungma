//! Posting to the routes, on each store. The Write service's routes share
//! each store, so a test can write what it reads.

// Each test file compiles this module separately and uses only part of it.
#![allow(dead_code)]

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use bounded_clock::DevClock;
use http_body_util::BodyExt;
use serde_json::Value;
use sungma_dynamodb::{Table, items::DynamoTable, local};
use sungma_read::http::{AppState, router};
use sungma_table::{
    memory::{MemorySequence, MemoryTable},
    read::ItemReader,
    sequence::Sequence,
    write::ItemWriter,
};
use tower::ServiceExt;

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// The Read service's routes over the table, and the Write service's
/// over the same table.
pub fn app<E, S>(table: E, sequence: S) -> Router
where
    E: ItemReader + ItemWriter + Clone + Send + Sync + 'static,
    S: Sequence + Send + Sync + 'static,
{
    let write = sungma_write::http::AppState::new(
        sungma_node::interner(&table, sequence),
        sungma_node::writer(&table, DevClock::default()),
    );
    let read = AppState::new(sungma_node::names(&table), table);
    router(Arc::new(read)).merge(sungma_write::http::router(Arc::new(write)))
}

/// The routes on an empty in-memory store and, with `SUNGMA_DYNAMODB_URL`
/// set, on an empty table in DynamoDB Local at that URL. An empty value
/// counts as unset, so CI can leave it out where DynamoDB Local can't run.
pub async fn stores() -> TestResult<Vec<(&'static str, Router)>> {
    let memory = app(
        Arc::new(MemoryTable::new()),
        Arc::new(MemorySequence::new()),
    );
    let mut stores = vec![("memory", memory)];
    if let Some(url) = dynamodb_url() {
        stores.push(("dynamodb", dynamodb(&url).await?));
    }
    Ok(stores)
}

/// `SUNGMA_DYNAMODB_URL`, or none when it's unset or empty. The tests that
/// need DynamoDB Local pass without running when there's none.
pub fn dynamodb_url() -> Option<String> {
    std::env::var("SUNGMA_DYNAMODB_URL")
        .ok()
        .filter(|url| !url.is_empty())
}

async fn dynamodb(url: &str) -> TestResult<Router> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        "{}-{}-{}",
        env!("CARGO_PKG_NAME"),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let table = Table::new(local(url), name);
    table.create().await.map_err(|error| {
        format!("DynamoDB Local at {url} refused a table; run scripts/dynamodb.sh: {error}")
    })?;
    let table = DynamoTable::new(table);
    Ok(app(table.clone(), table))
}

/// Posts `body` as JSON to `path`, and gives the status and the JSON reply.
pub async fn post(app: &Router, path: &str, body: Value) -> TestResult<(StatusCode, Value)> {
    post_raw(app, path, &body.to_string(), Some("application/json")).await
}

pub async fn post_raw(
    app: &Router,
    path: &str,
    body: &str,
    content_type: Option<&str>,
) -> TestResult<(StatusCode, Value)> {
    let mut request = Request::post(path);
    if let Some(content_type) = content_type {
        request = request.header("content-type", content_type);
    }
    let request = request.body(Body::from(body.to_owned()))?;
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let reply = serde_json::from_slice(&bytes)
        .map_err(|_| format!("not JSON: {}", String::from_utf8_lossy(&bytes)))?;
    Ok((status, reply))
}

pub fn field<'a>(value: &'a Value, key: &str) -> TestResult<&'a Value> {
    value
        .get(key)
        .ok_or_else(|| format!("no {key} in {value}").into())
}

pub fn message(reply: &Value) -> TestResult<&str> {
    field(reply, "error")?
        .as_str()
        .ok_or_else(|| format!("no error message in {reply}").into())
}

pub fn with(mut object: Value, key: &str, value: Value) -> TestResult<Value> {
    object
        .as_object_mut()
        .ok_or("not an object")?
        .insert(key.to_owned(), value);
    Ok(object)
}
