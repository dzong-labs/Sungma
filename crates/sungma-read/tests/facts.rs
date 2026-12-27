//! `POST /facts/write` and `POST /facts/read`, on each store.

mod common;

use axum::{Router, http::StatusCode};
use serde_json::{Value, json};

use common::{TestResult, field, post, post_raw, stores, with};

/// `file` with an owner, a parent folder and viewers; `folder` with
/// viewers; `group` with members. Gives the zookie of the last version.
async fn declare(app: &Router) -> TestResult<Value> {
    let mut zookie = Value::Null;
    for document in [
        json!({ "group": { "member": { "constraints": ["identity"] } } }),
        json!({ "folder": { "viewer": { "constraints": ["identity"] } } }),
        json!({ "file": {
            "owner": { "constraints": ["identity"] },
            "parent": { "constraints": ["folder"] },
            "viewer": { "rewrite": "this | owner", "constraints": ["group#member", "identity"] }
        } }),
    ] {
        let (status, reply) = post(app, "/namespaces/write", json!({ "create": document })).await?;
        assert_eq!(status, StatusCode::OK, "{reply}");
        zookie = field(&reply, "zookie")?.clone();
    }
    Ok(zookie)
}

fn owner(identity: &str) -> Value {
    json!({ "namespace": "file", "resource": "readme", "relation": "owner",
            "subject": { "identity": identity } })
}

async fn write(app: &Router, body: Value) -> TestResult<(StatusCode, Value)> {
    post(app, "/facts/write", body).await
}

async fn read(app: &Router, body: Value) -> TestResult<(StatusCode, Value)> {
    post(app, "/facts/read", body).await
}

fn owners() -> Value {
    json!({ "namespace": "file", "resource": "readme", "relation": "owner" })
}

#[tokio::test]
async fn facts_are_written_and_read_back() -> TestResult {
    for (store, app) in stores().await? {
        let declared = declare(&app).await?;
        let viewer = json!({ "namespace": "file", "resource": "readme", "relation": "viewer",
            "subject": { "namespace": "group", "resource": "eng", "relation": "member" } });
        let parent = json!({ "namespace": "file", "resource": "readme", "relation": "parent",
            "subject": { "namespace": "folder", "resource": "root" } });
        let (status, written) = write(
            &app,
            json!({ "add": [owner("bob"), owner("alice"), viewer, parent] }),
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "{store}: {written}");
        let zookie = field(&written, "zookie")?.clone();
        assert!(field(&zookie, "revision")?.as_u64() > field(&declared, "revision")?.as_u64());

        let (status, reply) = read(&app, owners()).await?;
        assert_eq!(status, StatusCode::OK, "{store}: {reply}");
        assert_eq!(
            *field(&reply, "facts")?,
            json!([owner("alice"), owner("bob")]),
            "{store}"
        );
        assert_eq!(*field(&reply, "zookie")?, zookie, "{store}");

        for (relation, fact) in [("viewer", viewer), ("parent", parent)] {
            let set = json!({ "namespace": "file", "resource": "readme", "relation": relation });
            let (_, reply) = read(&app, set).await?;
            assert_eq!(
                *field(&reply, "facts")?,
                json!([fact]),
                "{store}: {relation}"
            );
        }

        let (_, reply) = read(&app, owner("bob")).await?;
        assert_eq!(*field(&reply, "facts")?, json!([owner("bob")]), "{store}");
        let (_, reply) = read(&app, owner("carol")).await?;
        assert_eq!(*field(&reply, "facts")?, json!([]), "{store}");
    }
    Ok(())
}

#[tokio::test]
async fn a_read_naming_what_no_namespace_declares_finds_nothing() -> TestResult {
    for (store, app) in stores().await? {
        declare(&app).await?;
        write(&app, json!({ "add": [owner("alice")] })).await?;
        for body in [
            json!({ "namespace": "user", "resource": "a", "relation": "owner" }),
            json!({ "namespace": "file", "resource": "readme", "relation": "editor" }),
            json!({ "namespace": "file", "resource": "readme", "relation": "owner",
                    "subject": { "namespace": "user", "resource": "a" } }),
            json!({ "namespace": "file", "resource": "readme", "relation": "owner",
                    "subject": { "namespace": "file", "resource": "a", "relation": "editor" } }),
        ] {
            let (status, reply) = read(&app, body.clone()).await?;
            assert_eq!(status, StatusCode::OK, "{store}: {body}");
            assert_eq!(*field(&reply, "facts")?, json!([]), "{store}: {body}");
        }
    }
    Ok(())
}

/// See `docs/specs/one-timeline.md`: a fact under a dropped relation is
/// orphaned, and stays dead when the relation comes back.
#[tokio::test]
async fn a_read_counts_only_facts_their_namespace_declares() -> TestResult {
    for (store, app) in stores().await? {
        let (_, created) = post(
            &app,
            "/namespaces/write",
            json!({ "create": { "file": { "owner": { "constraints": ["identity"] }, "banned": { "constraints": ["identity"] } } } }),
        )
        .await?;
        let banned = |identity: &str| {
            json!({ "namespace": "file", "resource": "readme", "relation": "banned",
                    "subject": { "identity": identity } })
        };
        let set = json!({ "namespace": "file", "resource": "readme", "relation": "banned" });
        write(&app, json!({ "add": [banned("bob")] })).await?;
        let (_, dropped) = post(
            &app,
            "/namespaces/write",
            json!({ "new_version": { "file": { "owner": { "constraints": ["identity"] } } }, "based_on": field(&created, "zookie")?.clone() }),
        )
        .await?;
        let (_, reply) = read(&app, set.clone()).await?;
        assert_eq!(*field(&reply, "facts")?, json!([]), "{store}: dropped");

        post(
            &app,
            "/namespaces/write",
            json!({ "new_version": { "file": { "owner": { "constraints": ["identity"] }, "banned": { "constraints": ["identity"] } } },
                    "based_on": field(&dropped, "zookie")?.clone() }),
        )
        .await?;
        let point = with(set.clone(), "subject", json!({ "identity": "bob" }))?;
        let (_, reply) = read(&app, point.clone()).await?;
        assert_eq!(*field(&reply, "facts")?, json!([]), "{store}: back");

        write(&app, json!({ "add": [banned("bob")] })).await?;
        let (_, reply) = read(&app, point).await?;
        assert_eq!(
            *field(&reply, "facts")?,
            json!([banned("bob")]),
            "{store}: written again"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_read_after_a_namespace_is_retired_finds_nothing() -> TestResult {
    for (store, app) in stores().await? {
        let declared = declare(&app).await?;
        write(&app, json!({ "add": [owner("alice")] })).await?;
        let (_, reply) = post(&app, "/namespaces/read", json!({ "namespace": "file" })).await?;
        let (status, _) = post(
            &app,
            "/namespaces/write",
            json!({ "retire": "file", "based_on": field(&reply, "version")?.clone() }),
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "{store}");
        let (_, reply) = read(&app, owners()).await?;
        assert_eq!(*field(&reply, "facts")?, json!([]), "{store}");
        assert!(
            field(field(&reply, "zookie")?, "revision")?.as_u64()
                > field(&declared, "revision")?.as_u64()
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_zookie_ahead_of_the_latest_revision_is_refused() -> TestResult {
    for (store, app) in stores().await? {
        let declared = declare(&app).await?;
        let ahead = field(&declared, "revision")?
            .as_u64()
            .ok_or("the revision isn't a number")?
            + 1;
        let body = with(owners(), "zookie", json!({ "revision": ahead }))?;
        let (status, reply) = read(&app, body).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{store}: {reply}");
        let (status, _) = read(&app, with(owners(), "zookie", declared)?).await?;
        assert_eq!(status, StatusCode::OK, "{store}");
    }
    Ok(())
}

#[tokio::test]
async fn a_body_that_is_not_well_formed_is_refused() -> TestResult {
    for (store, app) in stores().await? {
        declare(&app).await?;
        for body in [
            json!({}),
            json!({ "namespace": "file", "resource": "readme" }),
            json!({ "namespace": "file", "resource": "readme", "relation": "this" }),
            json!({ "namespace": "file", "resource": "", "relation": "owner" }),
            json!({ "namespace": "file", "resource": "readme", "relation": "owner",
                    "subject": { "identity": "alice", "resource": "a" } }),
            json!({ "namespace": "file", "resource": "readme", "relation": "owner",
                    "subject": null }),
            json!({ "namespace": "file", "resource": "readme", "relation": "owner", "extra": 1 }),
        ] {
            let (status, reply) = read(&app, body.clone()).await?;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{store}: {body}");
            assert!(field(&reply, "error")?.is_string(), "{store}");
        }
        let path = "/facts/read";
        let (status, _) = post_raw(&app, path, "{", Some("application/json")).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{store}");
        let (status, _) = post_raw(&app, path, "{}", None).await?;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{store}");
    }
    Ok(())
}

#[tokio::test]
async fn a_read_leaves_out_facts_pointing_at_a_retired_relation() -> TestResult {
    for (store, app) in stores().await? {
        declare(&app).await?;
        let group = |relations: Value| json!({ "group": relations });
        let taking = json!({ "constraints": ["identity"] });
        let viewer = |subject: Value| {
            json!({ "namespace": "file", "resource": "readme", "relation": "viewer",
                    "subject": subject })
        };
        let eng = viewer(json!({ "namespace": "group", "resource": "eng", "relation": "member" }));
        let ops = viewer(json!({ "namespace": "group", "resource": "ops", "relation": "member" }));
        let alice = viewer(json!({ "identity": "alice" }));
        let (status, written) = write(&app, json!({ "add": [eng, ops, alice] })).await?;
        assert_eq!(status, StatusCode::OK, "{store}: {written}");
        let set = json!({ "namespace": "file", "resource": "readme", "relation": "viewer" });
        let point = with(
            set.clone(),
            "subject",
            json!({ "namespace": "group", "resource": "eng", "relation": "member" }),
        )?;

        let mut based_on = post(&app, "/namespaces/read", json!({ "namespace": "group" }))
            .await?
            .1;
        based_on = field(&based_on, "version")?.clone();
        for relations in [
            json!({ "owner": taking }),
            json!({ "owner": taking, "member": taking }),
        ] {
            let (status, reply) = post(
                &app,
                "/namespaces/write",
                json!({ "new_version": group(relations), "based_on": based_on }),
            )
            .await?;
            assert_eq!(status, StatusCode::OK, "{store}: {reply}");
            based_on = field(&reply, "zookie")?.clone();
            let (_, reply) = read(&app, set.clone()).await?;
            assert_eq!(*field(&reply, "facts")?, json!([alice]), "{store}");
            let (_, reply) = read(&app, point.clone()).await?;
            assert_eq!(*field(&reply, "facts")?, json!([]), "{store}");
        }

        write(&app, json!({ "add": [eng] })).await?;
        let (_, reply) = read(&app, set).await?;
        assert_eq!(*field(&reply, "facts")?, json!([alice, eng]), "{store}");
    }
    Ok(())
}
