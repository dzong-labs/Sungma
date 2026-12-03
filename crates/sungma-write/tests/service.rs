//! The write services over the in-memory store.

use sungma::{
    name::{FactName, NamespaceName, RelationName, SubjectName},
    namespace::{Constraint, Namespace, NamespaceError},
    revision::Revision,
    rewrite::Rewrite,
    store::StoreError,
};
use sungma_check::store::FactReader;
use sungma_clock::ClockFault;
use sungma_names::{resolve, store::Dictionary, store::Pool};
use sungma_node::testkit::World;
use sungma_write::{
    service::{
        FactWriteService, FactWriteServiceError, NamespaceWriteService, NamespaceWriteServiceError,
        SeedError, seed,
    },
    store::{FactWrite, FactWriteError, FactWriter, NamespaceWrite, NamespaceWriteError},
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn relations(names: &[&str]) -> TestResult<Namespace<RelationName, NamespaceName>> {
    let declared = names
        .iter()
        .map(|name| Ok((name.parse()?, Rewrite::This, vec![Constraint::Identity])))
        .collect::<TestResult<_>>()?;
    Namespace::new(declared).map_err(|problems| format!("{problems:?}").into())
}

fn owner(identity: &str) -> TestResult<FactName> {
    Ok(FactName {
        subjectset: "file:readme#owner".parse()?,
        subject: SubjectName::Identity(identity.parse()?),
    })
}

/// `file` declaring `owner`, written through the service.
async fn declared(world: &World) -> TestResult<Revision> {
    Ok(
        NamespaceWriteService::new(world.node().interner(), world.node().writer())
            .write(
                &"file".parse()?,
                NamespaceWrite::Create(relations(&["owner"])?),
            )
            .await?,
    )
}

#[tokio::test]
async fn a_refused_insert_is_named_as_the_caller_named_it() -> TestResult {
    let world = World::new();
    declared(&world).await?;
    world.intern(Pool::Namespaces, "folder").await?;
    let undeclared = FactName {
        subjectset: "folder:root#owner".parse()?,
        subject: SubjectName::Identity("alice".parse()?),
    };
    let dictionary = world.names();
    let written = FactWriteService::new(dictionary, world.node().writer())
        .write(&[owner("alice")?, undeclared.clone()], &[])
        .await;
    assert!(
        matches!(&written, Err(FactWriteServiceError::Undeclared(name)) if *name == undeclared),
        "{written:?}"
    );
    Ok(())
}

/// A writer that fails as told.
struct Failing<F>(F);

impl<F: Fn() -> FactWriteError + Sync> FactWriter for Failing<F> {
    async fn write(&self, _: &[FactWrite]) -> Result<Revision, FactWriteError> {
        Err((self.0)())
    }
}

#[tokio::test]
async fn a_writer_that_fails_fails_the_write() -> TestResult {
    let world = World::new();
    declared(&world).await?;
    let dictionary = world.names();
    let clock = Failing(|| ClockFault::Drifted.into());
    let written = FactWriteService::new(dictionary, &clock)
        .write(&[owner("alice")?], &[])
        .await;
    assert!(
        matches!(
            written,
            Err(FactWriteServiceError::Clock(ClockFault::Drifted))
        ),
        "{written:?}"
    );
    let store = Failing(|| StoreError("down".to_owned()).into());
    let written = FactWriteService::new(dictionary, &store)
        .write(&[], &[owner("alice")?])
        .await;
    assert!(
        matches!(written, Err(FactWriteServiceError::Store(_))),
        "{written:?}"
    );
    // A writer that refuses a fact it wasn't asked to add has failed.
    let unasked = sungma::graph::Fact {
        subjectset: sungma::graph::Subjectset {
            resource: sungma::graph::Resource {
                namespace: sungma::id::NamespaceId(99),
                id: "x".parse()?,
            },
            relation: sungma::id::RelationId(99),
        },
        subject: sungma::graph::Subject::Identity("x".parse()?),
    };
    let confused = Failing(|| FactWriteError::Unsatisfied(unasked.clone()));
    let written = FactWriteService::new(dictionary, &confused)
        .write(&[owner("alice")?], &[])
        .await;
    assert!(
        matches!(written, Err(FactWriteServiceError::Store(_))),
        "{written:?}"
    );
    let confused = Failing(|| FactWriteError::Undeclared(unasked.clone()));
    let written = FactWriteService::new(dictionary, &confused)
        .write(&[owner("alice")?], &[])
        .await;
    assert!(
        matches!(written, Err(FactWriteServiceError::Store(_))),
        "{written:?}"
    );
    Ok(())
}

#[tokio::test]
async fn retiring_a_namespace_never_interned_interns_nothing() -> TestResult {
    let world = World::new();
    let retired = NamespaceWriteService::new(world.node().interner(), world.node().writer())
        .write(
            &"file".parse()?,
            NamespaceWrite::Retire {
                based_on: Revision(1),
            },
        )
        .await;
    assert!(
        matches!(
            retired,
            Err(NamespaceWriteServiceError::Write(
                NamespaceWriteError::NothingToRetire
            ))
        ),
        "{retired:?}"
    );
    assert_eq!(world.names().lookup(Pool::Namespaces, "file").await?, None);
    Ok(())
}

/// Names are interned before the write, so a conflict leaves them.
#[tokio::test]
async fn a_conflict_leaves_its_names_interned() -> TestResult {
    let world = World::new();
    let latest = declared(&world).await?;
    let written = NamespaceWriteService::new(world.node().interner(), world.node().writer())
        .write(
            &"file".parse()?,
            NamespaceWrite::Create(relations(&["owner", "viewer"])?),
        )
        .await;
    assert!(
        matches!(
            written,
            Err(NamespaceWriteServiceError::Write(NamespaceWriteError::Conflict {
                latest: Some(revision)
            })) if revision == latest
        ),
        "{written:?}"
    );
    assert!(
        world
            .names()
            .lookup(Pool::Relations, "viewer")
            .await?
            .is_some()
    );
    Ok(())
}

#[tokio::test]
async fn a_new_version_and_a_retirement_follow_the_latest_version() -> TestResult {
    let world = World::new();
    let first = declared(&world).await?;
    let service = NamespaceWriteService::new(world.node().interner(), world.node().writer());
    let file = "file".parse()?;
    let second = service
        .write(
            &file,
            NamespaceWrite::NewVersion {
                based_on: first,
                namespace: relations(&["owner", "viewer"])?,
            },
        )
        .await?;
    assert!(second > first);
    let retired = service
        .write(&file, NamespaceWrite::Retire { based_on: second })
        .await?;
    assert!(retired > second);
    let id = sungma::id::NamespaceId(world.intern(Pool::Namespaces, "file").await?);
    assert!(world.latest(id).await?.is_none());
    Ok(())
}

fn file() -> TestResult<Vec<(NamespaceName, Namespace<RelationName, NamespaceName>)>> {
    Ok(vec![("file".parse()?, relations(&["owner"])?)])
}

/// A seed holds as many facts as it likes, whatever one write holds, and
/// takes a revision for each namespace and each write of facts.
#[tokio::test]
async fn a_large_seed_is_written_in_parts() -> TestResult {
    let world = World::new();
    let facts = (0..250)
        .map(|i| {
            Ok(FactName {
                subjectset: format!("file:f{i}#owner").parse()?,
                subject: SubjectName::Identity(format!("p{i}").parse()?),
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    let node = world.node();
    seed(node.interner(), node.writer(), file()?, &facts).await?;
    // One namespace, then 250 facts at 24 a write.
    assert_eq!(world.head().await?, Revision(1 + 11));
    for i in [0, 249] {
        let set = format!("file:f{i}#owner").parse()?;
        let set = resolve::subjectset(world.names(), &set).await?;
        let held = world.store().subjects(&set, world.head().await?).await;
        assert_eq!(held?.len(), 1, "f{i}");
    }
    Ok(())
}

#[tokio::test]
async fn a_seed_of_nothing_writes_nothing() -> TestResult {
    let world = World::new();
    let node = world.node();
    seed(node.interner(), node.writer(), Vec::new(), &[]).await?;
    assert_eq!(world.head().await?, Revision(0));
    Ok(())
}

/// A namespace that has a version can't be created again.
#[tokio::test]
async fn a_seed_into_a_store_with_the_namespace_is_refused() -> TestResult {
    let world = World::new();
    let node = world.node();
    seed(node.interner(), node.writer(), file()?, &[]).await?;
    let seeded = seed(node.interner(), node.writer(), file()?, &[]).await;
    assert!(matches!(seeded, Err(SeedError::Namespace(_))), "{seeded:?}");
    Ok(())
}

/// A fact the namespaces don't declare refuses the facts, after the
/// namespaces were written.
#[tokio::test]
async fn facts_the_namespaces_do_not_declare_are_refused() -> TestResult {
    let world = World::new();
    let node = world.node();
    let editor = FactName {
        subjectset: "file:a#editor".parse()?,
        subject: SubjectName::Identity("alice".parse()?),
    };
    let seeded = seed(node.interner(), node.writer(), file()?, &[editor]).await;
    assert!(matches!(seeded, Err(SeedError::Fact(_))), "{seeded:?}");
    assert_eq!(world.head().await?, Revision(1));
    Ok(())
}

/// A fact whose subject its relation's constraints don't admit is refused,
/// named as the caller named it.
#[tokio::test]
async fn a_fact_its_relation_does_not_admit_is_named_as_the_caller_named_it() -> TestResult {
    let world = World::new();
    declared(&world).await?;
    world.intern(Pool::Namespaces, "folder").await?;
    let folder = FactName {
        subjectset: "file:readme#owner".parse()?,
        subject: SubjectName::Resource("folder:root".parse()?),
    };
    let written = FactWriteService::new(world.names(), world.node().writer())
        .write(&[owner("alice")?, folder.clone()], &[])
        .await;
    assert!(
        matches!(&written, Err(FactWriteServiceError::Unsatisfied(name)) if *name == folder),
        "{written:?}"
    );
    assert_eq!(
        written.err().ok_or("the fact was written")?.to_string(),
        "'file:readme#owner@folder:root' has a subject its relation's constraints don't admit"
    );
    Ok(())
}

/// A namespace's constraints are interned and stored with it, and one that
/// names a relation another namespace doesn't declare is refused with its
/// names.
#[tokio::test]
async fn constraints_are_interned_and_checked_against_other_namespaces() -> TestResult {
    let world = World::new();
    let service = NamespaceWriteService::new(world.node().interner(), world.node().writer());
    let doc = |text: &str| -> TestResult<_> {
        Ok(sungma_lang::namespace::parse(text)
            .map_err(sungma_lang::namespace::Refusal)?
            .relations)
    };
    let refused = service
        .write(
            &"file".parse()?,
            NamespaceWrite::Create(doc(
                r#"{ "file": { "owner": { "constraints": ["group#member", "folder"] } } }"#,
            )?),
        )
        .await;
    let Err(NamespaceWriteServiceError::Write(NamespaceWriteError::References(problems))) = refused
    else {
        return Err(format!("expected refused references, got {refused:?}").into());
    };
    assert_eq!(
        problems
            .iter()
            .map(|problem| &problem.error)
            .collect::<Vec<_>>(),
        [&NamespaceError::UndeclaredConstraint {
            relation: "owner".to_owned(),
            constraint: "group#member".to_owned(),
        }]
    );
    service
        .write(
            &"group".parse()?,
            NamespaceWrite::Create(doc(
                r#"{ "group": { "member": { "constraints": ["group#member", "identity"] } } }"#,
            )?),
        )
        .await?;
    service
        .write(
            &"file".parse()?,
            NamespaceWrite::Create(doc(
                r#"{ "file": { "owner": { "constraints": ["group#member", "folder"] } } }"#,
            )?),
        )
        .await?;
    let folder = resolve::namespace(world.names(), &"folder".parse()?).await;
    let folder =
        folder.map_err(|error| format!("the constraint's namespace isn't interned: {error}"))?;
    let file = resolve::namespace(world.names(), &"file".parse()?).await?;
    let owner = resolve::relation(world.names(), &"owner".parse()?).await?;
    let version = world.latest(file).await?.ok_or("no version of file")?;
    assert!(
        version
            .namespace()
            .constraints(&owner)
            .contains(&Constraint::Resource(folder))
    );
    let lookup = world.names().lookup(Pool::Namespaces, "group").await?;
    assert!(lookup.is_some());
    Ok(())
}
