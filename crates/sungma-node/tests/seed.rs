//! Seeding a node from documents.

use std::sync::Arc;

use bounded_clock::DevClock;
use sungma::revision::Revision;
use sungma_check::store::FactReader;
use sungma_names::store::InternError;
use sungma_names::{resolve, store::Dictionary, store::Pool};
use sungma_node::{Node, SeedError, testkit::World};
use sungma_table::{
    key::Key,
    memory::{MemorySequence, MemoryTable},
    sequence::Sequence,
};
use sungma_write::service::NamespaceWriteServiceError;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const FILE: &str = r#"{ "file": { "owner": { "constraints": ["identity"] }, "viewer": "owner" } }"#;

/// A namespace whose names find no ids left is refused, and stores nothing.
#[tokio::test]
async fn a_namespace_whose_names_find_no_ids_is_not_seeded() -> TestResult {
    for (pool, tag) in [(Pool::Namespaces, 0u8), (Pool::Relations, 1u8)] {
        let sequence = Arc::new(MemorySequence::new());
        sequence.next(&Key::new((3u8, tag), 0u8), u64::MAX).await?;
        let node = Node::new(Arc::new(MemoryTable::new()), sequence, DevClock::default());
        let seeded = node.seed(&[FILE], "[]").await;
        assert!(
            matches!(
                &seeded,
                Err(SeedError::Namespace(NamespaceWriteServiceError::Intern(
                    InternError::Exhausted(p)
                ))) if *p == pool
            ),
            "{seeded:?}"
        );
        assert_eq!(node.check().head().await?, Revision(0));
    }
    Ok(())
}

/// Every document is parsed before anything is written, so a refused one
/// stores nothing, not even a name.
#[tokio::test]
async fn a_refused_document_seeds_nothing() -> TestResult {
    let refused = [
        (vec![FILE, r#"{ "folder": { "viewer": "editor" } }"#], "[]"),
        (vec![FILE], "[{}]"),
    ];
    for (namespaces, facts) in refused {
        let world = World::new();
        assert!(world.node().seed(&namespaces, facts).await.is_err());
        assert_eq!(world.head().await?, Revision(0));
        for (pool, name) in [(Pool::Namespaces, "file"), (Pool::Relations, "owner")] {
            assert_eq!(world.names().lookup(pool, name).await?, None);
        }
    }
    Ok(())
}

/// A fact the namespaces don't declare refuses the facts, after the
/// namespaces were written.
#[tokio::test]
async fn facts_the_namespaces_do_not_declare_are_refused() -> TestResult {
    let world = World::new();
    let facts = r#"[{ "namespace": "file", "resource": "a", "relation": "editor",
        "subject": { "identity": "alice" } }]"#;
    let seeded = world.node().seed(&[FILE], facts).await;
    assert!(matches!(seeded, Err(SeedError::Fact(_))), "{seeded:?}");
    let file = resolve::namespace(world.names(), &"file".parse()?).await;
    assert!(file.is_ok());
    assert_eq!(world.head().await?, Revision(1));
    Ok(())
}

/// A seed holds as many facts as it likes, whatever one write holds.
#[tokio::test]
async fn a_large_seed_is_written_in_parts() -> TestResult {
    let facts: Vec<String> = (0..250)
        .map(|i| {
            format!(
                r#"{{ "namespace": "file", "resource": "f{i}", "relation": "owner", "subject": {{ "identity": "p{i}" }} }}"#
            )
        })
        .collect();
    let world = World::load(&[FILE], &format!("[{}]", facts.join(","))).await?;
    let set = resolve::subjectset(world.names(), &"file:f249#owner".parse()?).await;
    let head = world.head().await?;
    let held = world.store().subjects(&set?, head).await?;
    assert_eq!(held.len(), 1);
    Ok(())
}

/// A seeded namespace is stored as its printed document, which Check reads
/// back as the version that declares its relations.
#[tokio::test]
async fn a_seeded_namespace_reads_back_as_its_version() -> TestResult {
    let world = World::load(&[FILE], "[]").await?;
    let file = resolve::namespace(world.names(), &"file".parse()?).await;
    let version = world.latest(file?).await?.ok_or("no version of file")?;
    for relation in ["owner", "viewer"] {
        let id = world.names().lookup(Pool::Relations, relation).await;
        let id = sungma::id::RelationId(id?.ok_or("no id")?);
        assert!(version.declares(id), "{relation}");
    }
    Ok(())
}
