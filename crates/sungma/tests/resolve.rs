//! Resolving names to ids through a dictionary, and back.

use std::fmt::Display;

use sungma::{
    graph::Fact,
    id::{NamespaceId, RelationId},
    name::{FactName, NamespaceName, RelationName, SubjectName},
    namespace::{Constraint, Namespace, Problem},
    rewrite::Rewrite,
};
use sungma_names::store::NameWriter;
use sungma_names::write::NameRowWriter;
use sungma_names::{
    resolve::{self, ResolveError, UnknownName},
    store::Pool,
};
use sungma_node::testkit::World;
use sungma_table::memory::MemorySequence;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// `file`, `folder` and `group`, and the relations `owner`, `parent`,
/// `member` and `viewer`.
async fn world() -> TestResult<World> {
    let world = World::new();
    for namespace in ["file", "folder", "group"] {
        world.intern(Pool::Namespaces, namespace).await?;
    }
    for relation in ["owner", "parent", "member", "viewer"] {
        world.intern(Pool::Relations, relation).await?;
    }
    Ok(world)
}

fn fact(subjectset: &str, subject: SubjectName) -> TestResult<FactName> {
    Ok(FactName {
        subjectset: subjectset.parse()?,
        subject,
    })
}

fn subjects() -> TestResult<[SubjectName; 3]> {
    Ok([
        SubjectName::Identity("alice".parse()?),
        SubjectName::Resource("folder:root".parse()?),
        SubjectName::Subjectset("group:eng#member".parse()?),
    ])
}

/// The id `ids` pairs with `name`.
fn found<N: PartialEq + Display, I: Copy>(ids: &[(N, I)], name: &N) -> TestResult<I> {
    let (_, id) = ids
        .iter()
        .find(|(n, _)| n == name)
        .ok_or_else(|| format!("{name} wasn't resolved"))?;
    Ok(*id)
}

fn listed(problems: Vec<Problem>) -> String {
    format!("{problems:?}")
}

#[tokio::test]
async fn a_fact_resolves_to_ids_and_back_to_its_names() -> TestResult {
    let world = world().await?;
    let dictionary = world.names();
    for subject in subjects()? {
        let name = fact("file:readme#viewer", subject)?;
        let Fact {
            subjectset,
            subject,
        } = resolve::fact(dictionary, &name).await?;
        assert_eq!(
            resolve::subjectset_name(dictionary, &subjectset).await?,
            name.subjectset
        );
        assert_eq!(
            resolve::subject_name(dictionary, &subject).await?,
            name.subject
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_name_never_interned_is_unknown() -> TestResult {
    let world = world().await?;
    let dictionary = world.names();
    let [alice, ..] = subjects()?;
    let cases = [
        (
            fact("user:a#owner", alice.clone())?,
            UnknownName::Namespace("user".parse()?),
        ),
        (
            fact("file:a#editor", alice)?,
            UnknownName::Relation("editor".parse()?),
        ),
        (
            fact("file:a#owner", SubjectName::Resource("user:a".parse()?))?,
            UnknownName::Namespace("user".parse()?),
        ),
        (
            fact(
                "file:a#owner",
                SubjectName::Subjectset("group:eng#admin".parse()?),
            )?,
            UnknownName::Relation("admin".parse()?),
        ),
    ];
    for (name, unknown) in cases {
        let resolved = resolve::fact(dictionary, &name).await;
        assert!(
            matches!(&resolved, Err(ResolveError::Unknown(found)) if *found == unknown),
            "{name}: {resolved:?}"
        );
        assert_eq!(resolve::known(resolved)?, None, "{name}");
    }
    Ok(())
}

#[tokio::test]
async fn an_id_with_no_name_or_a_stored_non_name_fails_as_the_store() -> TestResult {
    let world = world().await?;
    let table = world.node().table();
    NameRowWriter::new(table, table, MemorySequence::new())
        .insert_if_absent(Pool::Relations, "Not a name!", 1000)
        .await?;
    let dictionary = world.names();
    let missing = resolve::namespace_name(dictionary, NamespaceId(999)).await;
    assert!(
        missing
            .err()
            .ok_or("a missing id was named")?
            .0
            .contains("999")
    );
    let malformed = resolve::relation_name(dictionary, RelationId(1000)).await;
    assert!(
        malformed
            .err()
            .ok_or("a non-name was read")?
            .0
            .contains("Not a name!")
    );
    Ok(())
}

#[tokio::test]
async fn a_store_failure_is_not_an_unknown_name() {
    let resolved: Result<(), ResolveError> =
        Err(sungma::store::StoreError("down".to_owned()).into());
    assert!(resolve::known(resolved).is_err());
}

#[tokio::test]
async fn a_namespace_gets_its_relation_names_back() -> TestResult {
    let world = world().await?;
    let dictionary = world.names();
    let named = |name: &str| name.parse::<RelationName>();
    let folder = "folder".parse::<NamespaceName>()?;
    let namespace = Namespace::new(vec![
        (named("owner")?, Rewrite::This, vec![Constraint::Identity]),
        (
            named("parent")?,
            Rewrite::This,
            vec![
                Constraint::Resource(folder.clone()),
                Constraint::Subjectset(folder, named("owner")?),
            ],
        ),
        (
            named("viewer")?,
            Rewrite::Union(sungma::nonempty![
                Rewrite::Computed(named("owner")?),
                Rewrite::FactTo {
                    factset: named("parent")?,
                    computed: named("member")?,
                },
            ]),
            vec![],
        ),
    ])
    .map_err(listed)?;
    let mut ids = Vec::new();
    for name in namespace.names() {
        ids.push((name.clone(), resolve::relation(dictionary, name).await?));
    }
    let mut namespace_ids = Vec::new();
    for name in namespace.namespaces() {
        namespace_ids.push((name.clone(), resolve::namespace(dictionary, name).await?));
    }
    let interned =
        namespace.try_map(|name| found(&ids, name), |name| found(&namespace_ids, name))?;
    let back = resolve::namespace_names(dictionary, &interned).await?;
    let relations = |namespace: &Namespace<RelationName, NamespaceName>| {
        namespace
            .relations()
            .map(|(name, rewrite)| {
                let constraints = namespace.constraints(name).to_vec();
                (name.clone(), rewrite.clone(), constraints)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(relations(&back), relations(&namespace));
    let resolved = resolve::namespace(dictionary, &"file".parse::<NamespaceName>()?).await;
    assert!(resolved.is_ok());
    Ok(())
}

fn identities() -> Vec<Constraint<NamespaceName, RelationName>> {
    vec![Constraint::Identity]
}

#[test]
fn a_namespace_names_each_relation_once_in_the_order_met() -> TestResult {
    let named = |name: &str| name.parse::<RelationName>();
    let namespace = Namespace::new(vec![
        (
            named("viewer")?,
            Rewrite::Exclusion(
                Box::new(Rewrite::Intersection(sungma::nonempty![
                    Rewrite::Computed(named("owner")?),
                    Rewrite::FactTo {
                        factset: named("parent")?,
                        computed: named("viewer")?,
                    },
                ])),
                Box::new(Rewrite::Computed(named("banned")?)),
            ),
            vec![],
        ),
        (named("owner")?, Rewrite::This, identities()),
        (named("parent")?, Rewrite::This, identities()),
        (named("banned")?, Rewrite::This, identities()),
    ])
    .map_err(listed)?;
    let names: Vec<&str> = namespace.names().iter().map(|name| name.as_str()).collect();
    assert_eq!(names, ["viewer", "owner", "parent", "banned"]);
    Ok(())
}

#[test]
fn a_fact_name_reads_as_the_string_form() -> TestResult {
    let [identity, resource, subjectset] = subjects()?;
    for (subject, text) in [
        (identity, "file:readme#viewer@alice"),
        (resource, "file:readme#viewer@folder:root"),
        (subjectset, "file:readme#viewer@group:eng#member"),
    ] {
        assert_eq!(fact("file:readme#viewer", subject)?.to_string(), text);
    }
    Ok(())
}
