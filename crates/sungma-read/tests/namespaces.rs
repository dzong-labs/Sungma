//! `POST /namespaces/write` and `POST /namespaces/read`, on each store.

mod common;

use axum::http::StatusCode;
use serde_json::{Value, json};

use common::{TestResult, field, message, post, post_raw, stores};

async fn write(app: &axum::Router, body: Value) -> TestResult<(StatusCode, Value)> {
    post(app, "/namespaces/write", body).await
}

async fn read(app: &axum::Router, body: Value) -> TestResult<(StatusCode, Value)> {
    post(app, "/namespaces/read", body).await
}

#[tokio::test]
async fn a_namespace_is_created_read_versioned_and_retired() -> TestResult {
    for (store, app) in stores().await? {
        let (status, created) = write(
            &app,
            json!({ "create": { "file": { "viewer": "owner", "owner": { "constraints": ["identity"] } } } }),
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "{store}: {created}");
        let v1 = field(&created, "zookie")?.clone();

        let (status, reply) = read(&app, json!({ "namespace": "file" })).await?;
        assert_eq!(status, StatusCode::OK, "{store}: {reply}");
        assert_eq!(
            *field(&reply, "document")?,
            json!({ "file": { "owner": { "constraints": ["identity"] }, "viewer": "owner" } }),
            "{store}"
        );
        assert_eq!(*field(&reply, "version")?, v1, "{store}");
        assert_eq!(*field(&reply, "zookie")?, v1, "{store}");

        let (status, versioned) = write(
            &app,
            json!({ "new_version": { "file": { "owner": { "constraints": ["identity"] } } }, "based_on": v1 }),
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "{store}: {versioned}");
        let v2 = field(&versioned, "zookie")?.clone();
        assert!(
            field(&v2, "revision")?.as_u64() > field(&v1, "revision")?.as_u64(),
            "{store}"
        );

        let (_, reply) = read(&app, json!({ "namespace": "file" })).await?;
        assert_eq!(
            *field(&reply, "document")?,
            json!({ "file": { "owner": { "constraints": ["identity"] } } })
        );
        assert_eq!(*field(&reply, "version")?, v2, "{store}");

        // A read at an earlier zookie still reads at the latest revision.
        let (_, reply) = read(&app, json!({ "namespace": "file", "zookie": v1 })).await?;
        assert_eq!(*field(&reply, "version")?, v2, "{store}");

        let (status, retired) = write(&app, json!({ "retire": "file", "based_on": v2 })).await?;
        assert_eq!(status, StatusCode::OK, "{store}: {retired}");

        let (status, reply) = read(&app, json!({ "namespace": "file" })).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{store}: {reply}");
        assert!(message(&reply)?.contains("file"), "{store}");

        // Created again after its retirement.
        let (status, reply) = write(&app, json!({ "create": { "file": {} } })).await?;
        assert_eq!(status, StatusCode::OK, "{store}: {reply}");
    }
    Ok(())
}

#[tokio::test]
async fn a_body_of_no_known_shape_is_malformed() -> TestResult {
    for (store, app) in stores().await? {
        for body in [
            json!({}),
            json!({ "namespace": "File!" }),
            json!({ "namespace": "file", "zookie": 3 }),
            json!({ "namespace": "file", "extra": 1 }),
        ] {
            let (status, reply) = read(&app, body.clone()).await?;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{store}: {body}");
            assert!(field(&reply, "request_id")?.is_string(), "{store}");
            assert!(field(&reply, "error")?.is_string(), "{store}");
        }
        let (status, _) =
            post_raw(&app, "/namespaces/read", r#"{"namespace":"file"}"#, None).await?;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{store}");
    }
    Ok(())
}

#[tokio::test]
async fn a_read_of_a_namespace_never_written_finds_no_version() -> TestResult {
    for (store, app) in stores().await? {
        let (status, reply) = read(&app, json!({ "namespace": "file" })).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{store}: {reply}");
    }
    Ok(())
}

#[tokio::test]
async fn a_zookie_ahead_of_the_latest_revision_is_refused() -> TestResult {
    for (store, app) in stores().await? {
        let (_, created) = write(&app, json!({ "create": { "file": {} } })).await?;
        let ahead = field(field(&created, "zookie")?, "revision")?
            .as_u64()
            .ok_or("the revision isn't a number")?
            + 1;
        let (status, reply) = read(
            &app,
            json!({ "namespace": "file", "zookie": { "revision": ahead } }),
        )
        .await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{store}: {reply}");
        assert!(message(&reply)?.contains("ahead"), "{store}");
    }
    Ok(())
}
