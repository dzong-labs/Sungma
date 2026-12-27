//! The tests every store runs, against its own ports. A store's crate
//! implements [`Stores`], or takes [`Contexts`] over its table, and calls
//! [`store_tests!`](crate::store_tests), which writes a test for each
//! function here. Facts and namespace
//! versions are stamped from a counting clock that starts at 1, as
//! `DevClock` counts.

pub mod rows;

use std::{collections::HashSet, future::Future, sync::Arc};

use bounded_clock::DevClock;
use proptest::{prop_assert, prop_assert_eq, test_runner::TestCaseError};
use sungma::{
    graph::{Fact, Resource, Subject, Subjectset},
    id::{NamespaceId, RelationId},
    name::{Identity, ResourceId},
    name::{NamespaceName, RelationName},
    namespace::{Constraint, Namespace, NamespaceError},
    revision::Revision,
    rewrite::Rewrite::{self, Computed, FactTo, This},
    version::Version,
};
use sungma_check::{
    closure::{Closure, Expansion},
    rows::RowReader,
    store::FactReader,
    store::NamespaceReader,
};
use sungma_lang::namespace;
use sungma_names::store::Pool;
use sungma_names::{read::NameRows, store::NameWriter, write::NameRowWriter};
use sungma_table::{
    read::{Consistency, ItemReader},
    sequence::Sequence,
    write::ItemWriter,
};

use crate::rows::RowWriter;
use crate::store::{
    FactWrite::{self, Insert, Retire},
    FactWriteError, FactWriter,
    NamespaceWrite::{self, Create, NewVersion},
    NamespaceWriteError, NamespaceWriter,
};

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// One store's ports, empty when the store is made.
pub trait Stores: Send + Sync + 'static {
    type Reader: FactReader + NamespaceReader + Send + Sync;
    type Writer: FactWriter + NamespaceWriter + Send + Sync;
    type Names: NameWriter + Send + Sync;

    fn reader(&self) -> &Self::Reader;
    fn writer(&self) -> &Self::Writer;
    fn names(&self) -> &Self::Names;
}

pub type Print =
    fn(&NamespaceName, &Namespace<RelationName, NamespaceName>) -> Result<String, String>;
pub type Parse =
    fn(&str) -> Result<(NamespaceName, Namespace<RelationName, NamespaceName>), String>;

/// The canonical document, printed with `sungma-lang`.
pub fn print(
    name: &NamespaceName,
    relations: &Namespace<RelationName, NamespaceName>,
) -> Result<String, String> {
    namespace::print(name, relations).map_err(|error| error.to_string())
}

pub fn parse(
    document: &str,
) -> Result<(NamespaceName, Namespace<RelationName, NamespaceName>), String> {
    namespace::parse(document)
        .map(|document| (document.namespace, document.relations))
        .map_err(|refusal| refusal.joined("; "))
}

/// The write and Check contexts over one table `E` and sequence `S`.
pub struct Contexts<E, S> {
    reader: RowReader<E, NameRows<E>, Parse>,
    writer: RowWriter<E, E, DevClock, NameRows<E>, Print>,
    names: NameRowWriter<E, E, S>,
}

impl<E: ItemReader + ItemWriter + Clone + Sync, S> Contexts<E, S> {
    pub async fn new(table: E, sequence: S) -> TestResult<Self> {
        let names = |consistency| NameRows::new(table.clone(), consistency);
        Ok(Self {
            reader: RowReader::new(table.clone(), names(Consistency::Eventual), parse, 64),
            writer: RowWriter::dev(
                table.clone(),
                table.clone(),
                names(Consistency::Strong),
                print as Print,
            )
            .await?,
            names: NameRowWriter::new(table.clone(), table, sequence),
        })
    }
}

impl<E, S> Stores for Contexts<E, S>
where
    E: ItemReader + ItemWriter + Send + Sync + 'static,
    S: Sequence + Send + Sync + 'static,
{
    type Reader = RowReader<E, NameRows<E>, Parse>;
    type Writer = RowWriter<E, E, DevClock, NameRows<E>, Print>;
    type Names = NameRowWriter<E, E, S>;

    fn reader(&self) -> &Self::Reader {
        &self.reader
    }

    fn writer(&self) -> &Self::Writer {
        &self.writer
    }

    fn names(&self) -> &Self::Names {
        &self.names
    }
}

/// Writes a test for each function in [`crate::testkit`], against the
/// stores `$make()` gives, an `async fn` that makes empty ones or fails. The
/// history property runs `$cases` cases and shrinks a failing one at most
/// `$shrink` times: a store whose every case makes a table shrinks less.
#[macro_export]
macro_rules! store_tests {
    ($make:path, cases = $cases:expr, shrink = $shrink:expr) => {
        $crate::store_tests!(@each $make;
            each_write_is_the_next_revision,
            a_batch_lands_at_one_revision,
            a_retired_fact_stays_visible_before_its_retirement,
            a_fact_stored_again_is_visible_in_each_span,
            inserting_a_stored_fact_keeps_its_revision,
            retiring_an_absent_fact_changes_nothing,
            a_batch_that_writes_a_fact_twice_lands_its_net_change,
            subjects_are_read_in_order,
            an_insert_under_an_undeclared_relation_stores_nothing,
            an_insert_its_relation_does_not_admit_stores_nothing,
            inserting_a_fact_from_before_its_epoch_opens_a_new_span,
            inserting_a_fact_from_before_its_subject_s_epoch_opens_a_new_span,
            creating_a_namespace_that_has_a_current_version_is_refused,
            a_new_version_closes_the_current_one,
            a_write_based_on_an_older_version_stores_nothing,
            a_retired_namespace_declares_nothing_until_it_is_created_again,
            a_read_between_two_versions_sees_the_earlier_one,
            the_one_timeline_sample,
            a_path_through_a_fact_from_before_its_epoch_is_closed,
            a_version_naming_a_relation_another_namespace_lacks_is_refused,
            a_version_naming_more_namespaces_than_one_write_checks_is_refused,
            a_version_naming_many_namespaces_it_doesnt_judge_is_written,
        );

        /// Writers on separate threads, all based on one version, race
        /// for it.
        #[::tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn of_writes_based_on_one_version_exactly_one_succeeds() -> $crate::testkit::TestResult {
            $crate::testkit::of_writes_based_on_one_version_exactly_one_succeeds(|| $make())
                .await
        }

        ::proptest::proptest! {
            #![proptest_config(::proptest::test_runner::Config {
                cases: $cases,
                max_shrink_iters: $shrink,
                ..::proptest::test_runner::Config::default()
            })]

            /// A read at a revision sees exactly the facts that applying
            /// every batch up to it, in order, leaves stored.
            #[test]
            fn a_read_at_a_revision_sees_the_facts_stored_then(
                batches in $crate::testkit::batches(),
            ) {
                let runtime = ::tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let stores = $make().await.map_err($crate::testkit::fail)?;
                    $crate::testkit::reads_match_the_history(stores, batches).await
                })?;
            }
        }
    };
    (@each $make:path; $($test:ident,)*) => {
        $(
            #[::tokio::test]
            async fn $test() -> $crate::testkit::TestResult {
                $crate::testkit::$test($make().await?).await
            }
        )*
    };
}

// Names stand in for ids, so a store that keeps names can print documents.

/// Interns a name for the namespace and for every relation and namespace
/// it names.
async fn intern<S: Stores>(stores: &S, id: NamespaceId, namespace: &Namespace) -> TestResult {
    let names = stores.names();
    for id in std::iter::once(id).chain(namespace.namespaces().into_iter().copied()) {
        names
            .insert_if_absent(Pool::Namespaces, &format!("ns{}", id.0), id.0)
            .await?;
    }
    for &relation in namespace.names() {
        names
            .insert_if_absent(Pool::Relations, &format!("r{}", relation.0), relation.0)
            .await?;
    }
    Ok(())
}

/// Writes to the namespace, interning its names first: the outer result is
/// the interning's, the inner the write's.
async fn try_write_namespace<S: Stores>(
    stores: &S,
    id: NamespaceId,
    write: NamespaceWrite,
) -> TestResult<Result<Revision, NamespaceWriteError>> {
    if let Create(namespace) | NewVersion { namespace, .. } = &write {
        intern(stores, id, namespace).await?;
    }
    Ok(stores.writer().write_namespace(id, write).await)
}

async fn write_namespace<S: Stores>(
    stores: &S,
    id: NamespaceId,
    write: NamespaceWrite,
) -> TestResult<Revision> {
    Ok(try_write_namespace(stores, id, write).await??)
}

async fn create<S: Stores>(
    stores: &S,
    id: NamespaceId,
    namespace: Namespace,
) -> TestResult<Revision> {
    write_namespace(stores, id, Create(namespace)).await
}

/// Namespace `id` declaring each of `relations` as `this`, taking
/// identities, its own resources, and, when it declares [`MEMBER`], its own
/// members.
fn declaring(id: NamespaceId, relations: &[RelationId]) -> TestResult<Namespace> {
    let mut constraints = vec![Constraint::Identity, Constraint::Resource(id)];
    if relations.contains(&MEMBER) {
        constraints.push(Constraint::Subjectset(id, MEMBER));
    }
    let relations = relations
        .iter()
        .map(|&relation| (relation, This, constraints.clone()))
        .collect();
    Ok(Namespace::new(relations)?)
}

fn person(name: &str) -> Subject {
    Subject::Identity(Identity::new_unchecked(name))
}

fn resource(namespace: NamespaceId, id: &str) -> Resource {
    Resource {
        namespace,
        id: ResourceId::new_unchecked(id),
    }
}

fn at(resource: Resource, relation: RelationId) -> Subjectset {
    Subjectset { resource, relation }
}

// Facts through the write port: facts keep their history, so a read at
// any revision sees the facts stored then.

const DOC: NamespaceId = NamespaceId(0);
const OWNER: RelationId = RelationId(2);
const MEMBER: RelationId = RelationId(5);

/// The namespace declares both relations, at revision 1.
async fn declared<S: Stores>(stores: S) -> TestResult<S> {
    create(&stores, DOC, declaring(DOC, &[OWNER, MEMBER])?).await?;
    Ok(stores)
}

fn set() -> Subjectset {
    at(resource(DOC, "doc"), OWNER)
}

fn alice() -> Subject {
    person("alice")
}

fn bob() -> Subject {
    person("bob")
}

fn fact(subject: Subject) -> Fact {
    Fact {
        subjectset: set(),
        subject,
    }
}

async fn stored<S: Stores>(stores: &S, revision: u64) -> TestResult<Vec<Subject>> {
    Ok(stores
        .reader()
        .subjects(&set(), Revision(revision))
        .await?
        .into_iter()
        .map(|(subject, _)| subject)
        .collect())
}

async fn written<S: Stores>(stores: &S, revision: u64) -> TestResult<Option<Revision>> {
    Ok(stores
        .reader()
        .written(&set(), &alice(), Revision(revision))
        .await?)
}

async fn write<S: Stores>(stores: &S, writes: &[FactWrite]) -> TestResult<Revision> {
    Ok(stores.writer().write(writes).await?)
}

pub async fn each_write_is_the_next_revision<S: Stores>(stores: S) -> TestResult {
    let stores = declared(stores).await?;
    assert_eq!(write(&stores, &[Insert(fact(alice()))]).await?, Revision(2));
    assert_eq!(write(&stores, &[]).await?, Revision(3));
    assert_eq!(stores.reader().head().await?, Revision(3));
    Ok(())
}

pub async fn a_batch_lands_at_one_revision<S: Stores>(stores: S) -> TestResult {
    let stores = declared(stores).await?;
    let revision = write(&stores, &[Insert(fact(alice())), Insert(fact(bob()))]).await?;
    assert_eq!(revision, Revision(2));
    assert_eq!(stored(&stores, 1).await?, []);
    assert_eq!(stored(&stores, 2).await?, [alice(), bob()]);
    Ok(())
}

pub async fn a_retired_fact_stays_visible_before_its_retirement<S: Stores>(
    stores: S,
) -> TestResult {
    let stores = declared(stores).await?;
    write(&stores, &[Insert(fact(alice()))]).await?;
    write(&stores, &[Retire(fact(alice()))]).await?;
    assert_eq!(written(&stores, 2).await?, Some(Revision(2)));
    assert_eq!(written(&stores, 3).await?, None);
    Ok(())
}

pub async fn a_fact_stored_again_is_visible_in_each_span<S: Stores>(stores: S) -> TestResult {
    let stores = declared(stores).await?;
    write(&stores, &[Insert(fact(alice()))]).await?;
    write(&stores, &[Retire(fact(alice()))]).await?;
    write(&stores, &[Insert(fact(alice()))]).await?;
    let mut seen = Vec::new();
    for revision in 2..=4 {
        seen.push(written(&stores, revision).await?);
    }
    assert_eq!(seen, [Some(Revision(2)), None, Some(Revision(4))]);
    Ok(())
}

pub async fn inserting_a_stored_fact_keeps_its_revision<S: Stores>(stores: S) -> TestResult {
    let stores = declared(stores).await?;
    write(&stores, &[Insert(fact(alice()))]).await?;
    write(&stores, &[Insert(fact(alice()))]).await?;
    assert_eq!(written(&stores, 3).await?, Some(Revision(2)));
    write(&stores, &[Retire(fact(alice()))]).await?;
    assert_eq!(written(&stores, 4).await?, None);
    Ok(())
}

pub async fn retiring_an_absent_fact_changes_nothing<S: Stores>(stores: S) -> TestResult {
    let stores = declared(stores).await?;
    write(&stores, &[Retire(fact(alice()))]).await?;
    write(&stores, &[Insert(fact(alice()))]).await?;
    write(&stores, &[Retire(fact(bob()))]).await?;
    assert_eq!(stored(&stores, 4).await?, [alice()]);
    Ok(())
}

/// A batch may write one fact more than once; it lands what applying its
/// writes in order leaves.
pub async fn a_batch_that_writes_a_fact_twice_lands_its_net_change<S: Stores>(
    stores: S,
) -> TestResult {
    let stores = declared(stores).await?;
    write(&stores, &[Insert(fact(alice())), Retire(fact(alice()))]).await?;
    assert_eq!(written(&stores, 2).await?, None);
    write(&stores, &[Insert(fact(alice())), Insert(fact(alice()))]).await?;
    assert_eq!(written(&stores, 3).await?, Some(Revision(3)));
    let reopened = write(&stores, &[Retire(fact(alice())), Insert(fact(alice()))]).await?;
    assert_eq!(written(&stores, 4).await?, Some(reopened));
    write(&stores, &[Insert(fact(alice())), Retire(fact(alice()))]).await?;
    assert_eq!(written(&stores, 5).await?, None);
    assert_eq!(written(&stores, 4).await?, Some(reopened));
    Ok(())
}

/// Subjects come back as they sort: identities, then subjectsets, then
/// resource members.
pub async fn subjects_are_read_in_order<S: Stores>(stores: S) -> TestResult {
    let stores = declared(stores).await?;
    let member = Subject::Subjectset(Subjectset {
        relation: MEMBER,
        ..set()
    });
    let resource = Subject::ResourceMember(set().resource);
    let mut subjects = vec![resource, member, bob(), alice(), person("al")];
    let writes: Vec<_> = subjects.iter().cloned().map(fact).map(Insert).collect();
    write(&stores, &writes).await?;
    subjects.sort();
    assert_eq!(stored(&stores, 2).await?, subjects);
    Ok(())
}

/// An insert the latest versions don't declare is refused with the whole
/// batch, and takes no revision.
pub async fn an_insert_under_an_undeclared_relation_stores_nothing<S: Stores>(
    stores: S,
) -> TestResult {
    let stores = declared(stores).await?;
    let undeclared = Subjectset {
        relation: RelationId(9),
        ..set()
    };
    let refusals = [
        Fact {
            subjectset: undeclared.clone(),
            subject: alice(),
        },
        fact(Subject::Subjectset(undeclared)),
        Fact {
            subjectset: at(resource(NamespaceId(7), "doc"), OWNER),
            subject: alice(),
        },
    ];
    for refused in refusals {
        let result = stores
            .writer()
            .write(&[Insert(fact(bob())), Insert(refused.clone())])
            .await;
        assert!(
            matches!(&result, Err(FactWriteError::Undeclared(fact)) if *fact == refused),
            "{result:?}"
        );
    }
    assert_eq!(stores.reader().head().await?, Revision(1));
    assert_eq!(stored(&stores, 1).await?, []);
    let member = Subject::Subjectset(Subjectset {
        relation: MEMBER,
        ..set()
    });
    let resource = Subject::ResourceMember(set().resource);
    write(
        &stores,
        &[
            Insert(fact(member)),
            Insert(fact(resource)),
            Retire(fact(bob())),
        ],
    )
    .await?;
    Ok(())
}

/// An insert whose subject none of its relation's constraints admits is
/// refused with the whole batch, and so is one under a computed relation,
/// which has none.
pub async fn an_insert_its_relation_does_not_admit_stores_nothing<S: Stores>(
    stores: S,
) -> TestResult {
    create(&stores, GROUP, declaring(GROUP, &[MEMBER])?).await?;
    let only_people = Namespace::new(vec![
        (OWNER, This, vec![Constraint::Identity]),
        (MEMBER, This, vec![Constraint::Subjectset(GROUP, MEMBER)]),
        (BANNED, Computed(OWNER), vec![]),
    ])?;
    create(&stores, DOC, only_people).await?;
    let group = at(resource(GROUP, "eng"), MEMBER);
    let refusals = [
        fact(Subject::ResourceMember(set().resource)),
        fact(Subject::Subjectset(group.clone())),
        Fact {
            subjectset: at(resource(DOC, "doc"), MEMBER),
            subject: alice(),
        },
        Fact {
            subjectset: at(resource(DOC, "doc"), MEMBER),
            subject: Subject::Subjectset(at(resource(GROUP, "eng"), OWNER)),
        },
        Fact {
            subjectset: at(resource(DOC, "doc"), BANNED),
            subject: alice(),
        },
    ];
    let head = stores.reader().head().await?;
    for refused in refusals {
        let result = stores
            .writer()
            .write(&[Insert(fact(bob())), Insert(refused.clone())])
            .await;
        let expected = match &refused.subject {
            // `group#owner` isn't declared, which is found first.
            Subject::Subjectset(set) if set.relation == OWNER => {
                matches!(&result, Err(FactWriteError::Undeclared(fact)) if *fact == refused)
            }
            _ => matches!(&result, Err(FactWriteError::Unsatisfied(fact)) if *fact == refused),
        };
        assert!(expected, "{refused:?}: {result:?}");
    }
    assert_eq!(stores.reader().head().await?, head);
    let member = Fact {
        subjectset: at(resource(DOC, "doc"), MEMBER),
        subject: Subject::Subjectset(group),
    };
    write(&stores, &[Insert(fact(alice())), Insert(member)]).await?;
    Ok(())
}

/// A version whose constraint names a relation another namespace's latest
/// version doesn't declare, or whose fact-to-subjectset follows one, is
/// refused, and so is one naming a namespace never written or retired. One
/// whose references hold is stored.
pub async fn a_version_naming_a_relation_another_namespace_lacks_is_refused<S: Stores>(
    stores: S,
) -> TestResult {
    let members = |namespace| {
        Namespace::new(vec![(
            OWNER,
            This,
            vec![Constraint::Subjectset(namespace, MEMBER)],
        )])
    };
    let following = |namespace| {
        Namespace::new(vec![
            (PARENT, This, vec![Constraint::Resource(namespace)]),
            (
                INHERITED,
                FactTo {
                    factset: PARENT,
                    computed: MEMBER,
                },
                vec![],
            ),
        ])
    };
    let refused = |result: Result<Revision, NamespaceWriteError>, error: NamespaceError| {
        assert!(
            matches!(&result, Err(NamespaceWriteError::References(problems))
                if matches!(problems.0.as_slice(), [problem] if problem.error == error)),
            "{result:?}"
        );
    };
    let undeclared = || NamespaceError::UndeclaredConstraint {
        relation: "r2".to_owned(),
        constraint: "ns1#r5".to_owned(),
    };
    let unfollowed = || NamespaceError::UndeclaredFollowed {
        relation: "r4".to_owned(),
        namespace: "ns1".to_owned(),
        followed: "r5".to_owned(),
    };
    // GROUP isn't written yet.
    refused(
        try_write_namespace(&stores, DOC, Create(members(GROUP)?)).await?,
        undeclared(),
    );
    refused(
        try_write_namespace(&stores, DOC, Create(following(GROUP)?)).await?,
        unfollowed(),
    );
    // GROUP declares `owner` but not `member`.
    let group = create(&stores, GROUP, declaring(GROUP, &[OWNER])?).await?;
    refused(
        try_write_namespace(&stores, DOC, Create(members(GROUP)?)).await?,
        undeclared(),
    );
    refused(
        try_write_namespace(&stores, DOC, Create(following(GROUP)?)).await?,
        unfollowed(),
    );
    let group = write_namespace(
        &stores,
        GROUP,
        NewVersion {
            based_on: group,
            namespace: declaring(GROUP, &[MEMBER])?,
        },
    )
    .await?;
    let doc = create(&stores, DOC, members(GROUP)?).await?;
    let latest = latest(&stores, DOC).await?.ok_or("no latest version")?;
    assert_eq!(latest.revision(), doc);
    let retired = NamespaceWrite::Retire { based_on: group };
    write_namespace(&stores, GROUP, retired).await?;
    let again = NewVersion {
        based_on: doc,
        namespace: following(GROUP)?,
    };
    refused(
        try_write_namespace(&stores, DOC, again).await?,
        unfollowed(),
    );
    // A namespace that names itself is judged by the version being written.
    let own = Namespace::new(vec![
        (MEMBER, This, vec![Constraint::Identity]),
        (OWNER, This, vec![Constraint::Subjectset(DOC, MEMBER)]),
        (
            INHERITED,
            FactTo {
                factset: OWNER,
                computed: MEMBER,
            },
            vec![],
        ),
    ])?;
    let again = NewVersion {
        based_on: doc,
        namespace: own,
    };
    write_namespace(&stores, DOC, again).await?;
    Ok(())
}

/// Relations taking, between them, each of `constraints`.
fn taking(constraints: &[Constraint]) -> TestResult<Namespace> {
    let relations = constraints
        .chunks(32)
        .zip(10..)
        .map(|(constraints, relation)| (RelationId(relation), This, constraints.to_vec()))
        .collect();
    Ok(Namespace::new(relations)?)
}

/// A version whose constraints name more namespaces' relations than one
/// write can check is refused before it takes a revision, and before it
/// judges them.
pub async fn a_version_naming_more_namespaces_than_one_write_checks_is_refused<S: Stores>(
    stores: S,
) -> TestResult {
    let many = (1..=200)
        .map(|id| Constraint::Subjectset(NamespaceId(id), MEMBER))
        .collect::<Vec<_>>();
    let result = try_write_namespace(&stores, DOC, Create(taking(&many)?)).await?;
    assert!(
        matches!(result, Err(NamespaceWriteError::TooLarge { rows: 203, .. })),
        "{result:?}"
    );
    assert_eq!(stores.reader().head().await?, Revision(0));
    Ok(())
}

/// A plain resource constraint is never judged, so a version may name more
/// such namespaces than one write could check.
pub async fn a_version_naming_many_namespaces_it_doesnt_judge_is_written<S: Stores>(
    stores: S,
) -> TestResult {
    let many = (1..=200)
        .map(|id| Constraint::Resource(NamespaceId(id)))
        .collect::<Vec<_>>();
    let written = write_namespace(&stores, DOC, Create(taking(&many)?)).await?;
    assert_eq!(written, Revision(1));
    Ok(())
}

/// The latest version at the head.
async fn latest<S: Stores>(stores: &S, id: NamespaceId) -> TestResult<Option<Arc<Version>>> {
    let reader = stores.reader();
    let head = reader.head().await?;
    Ok(reader.version(id, head).await?)
}

/// Writes `namespace` as the next version of whatever is latest.
async fn redeclare<S: Stores>(
    stores: &S,
    id: NamespaceId,
    namespace: Namespace,
) -> TestResult<Revision> {
    let based_on = latest(stores, id)
        .await?
        .ok_or("no version to redeclare")?
        .revision();
    write_namespace(
        stores,
        id,
        NewVersion {
            based_on,
            namespace,
        },
    )
    .await
}

/// Inserts the fact of `subject`, replaces each relation not in `kept` with
/// a new one of its name, and inserts the fact again, twice: the first opens
/// a new span and the second keeps it.
async fn reinserting_opens_a_new_span<S: Stores>(
    stores: S,
    subject: Subject,
    kept: &[RelationId],
) -> TestResult {
    let stores = declared(stores).await?;
    let fact = fact(subject);
    let insert = [Insert(fact.clone())];
    let reader = stores.reader();
    let written = |revision| reader.written(&fact.subjectset, &fact.subject, Revision(revision));
    write(&stores, &insert).await?;
    redeclare(&stores, DOC, declaring(DOC, kept)?).await?;
    let back = redeclare(&stores, DOC, declaring(DOC, &[OWNER, MEMBER])?).await?;
    assert_eq!(back, Revision(4));
    write(&stores, &insert).await?;
    assert_eq!(written(4).await?, Some(Revision(2)));
    assert_eq!(written(5).await?, Some(Revision(5)));
    write(&stores, &insert).await?;
    assert_eq!(written(6).await?, Some(Revision(5)));
    Ok(())
}

/// A fact written before its relation's epoch is stored again in a new
/// span when it's inserted again, and one written after keeps its span.
pub async fn inserting_a_fact_from_before_its_epoch_opens_a_new_span<S: Stores>(
    stores: S,
) -> TestResult {
    reinserting_opens_a_new_span(stores, alice(), &[MEMBER]).await
}

/// The same for the epoch of its subject's relation.
pub async fn inserting_a_fact_from_before_its_subject_s_epoch_opens_a_new_span<S: Stores>(
    stores: S,
) -> TestResult {
    reinserting_opens_a_new_span(stores, Subject::Subjectset(other()), &[OWNER]).await
}

/// A second subjectset, also stored as a subject.
fn other() -> Subjectset {
    Subjectset {
        relation: MEMBER,
        ..set()
    }
}

fn sets() -> [Subjectset; 2] {
    [set(), other()]
}

fn subjects() -> [Subject; 3] {
    [alice(), bob(), Subject::Subjectset(other())]
}

/// `(insert, set, subject)`: an insert or a retirement of the fact of
/// `sets()[set]` and `subjects()[subject]`.
pub type Write = (bool, usize, usize);

/// Up to 10 batches of up to 4 writes each.
pub fn batches() -> impl proptest::strategy::Strategy<Value = Vec<Vec<Write>>> {
    use proptest::{collection::vec, prelude::any};
    vec(vec((any::<bool>(), 0..2usize, 0..3usize), 0..4), 0..10)
}

/// A failed property case, for an error that isn't an assertion's.
pub fn fail(error: impl std::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

fn pick<T: Clone>(items: &[T], index: usize) -> Result<T, TestCaseError> {
    items
        .get(index)
        .cloned()
        .ok_or_else(|| fail(format!("no item {index} of {}", items.len())))
}

/// Writes `batches` and compares every read at every revision with a model
/// that applies each batch's writes in order to a set of facts.
pub async fn reads_match_the_history<S: Stores>(
    stores: S,
    batches: Vec<Vec<Write>>,
) -> Result<(), TestCaseError> {
    let stores = declared(stores).await.map_err(fail)?;
    let reader = stores.reader();
    let first = reader.head().await?.0;
    let (sets, subjects) = (sets(), subjects());
    let mut state = HashSet::new();
    let mut states = vec![state.clone()];
    for (i, batch) in batches.iter().enumerate() {
        let writes = batch
            .iter()
            .map(|&(insert, set, subject)| {
                let fact = Fact {
                    subjectset: pick(&sets, set)?,
                    subject: pick(&subjects, subject)?,
                };
                Ok(if insert { Insert(fact) } else { Retire(fact) })
            })
            .collect::<Result<Vec<FactWrite>, TestCaseError>>()?;
        let revision = stores.writer().write(&writes).await?;
        prop_assert_eq!(revision, Revision(first + i as u64 + 1));
        for &(insert, set, subject) in batch {
            if insert {
                state.insert((set, subject));
            } else {
                state.remove(&(set, subject));
            }
        }
        states.push(state.clone());
    }
    let head = Revision(first + batches.len() as u64);
    prop_assert_eq!(reader.head().await?, head);
    for (i, state) in states.iter().enumerate() {
        let revision = Revision(first + i as u64);
        for (i, set) in sets.iter().enumerate() {
            let expected = state
                .iter()
                .filter(|&&(stored, _)| stored == i)
                .map(|&(_, subject)| pick(&subjects, subject))
                .collect::<Result<HashSet<Subject>, TestCaseError>>()?;
            let stored = reader.subjects(set, revision).await?;
            prop_assert_eq!(stored.len(), expected.len(), "{:?}", revision);
            prop_assert!(stored.iter().all(|(_, written)| *written <= revision));
            let stored: HashSet<Subject> = stored.into_iter().map(|(subject, _)| subject).collect();
            prop_assert_eq!(stored, expected.clone());
            let nested: HashSet<Subject> = reader
                .subjectsets(set, revision)
                .await?
                .into_iter()
                .map(|(nested, _)| Subject::Subjectset(nested))
                .collect();
            let expected_nested = expected
                .iter()
                .filter(|subject| matches!(subject, Subject::Subjectset(_)))
                .cloned()
                .collect();
            prop_assert_eq!(nested, expected_nested);
            for subject in &subjects {
                let written = reader.written(set, subject, revision).await?;
                prop_assert_eq!(written.is_some(), expected.contains(subject));
            }
        }
    }
    Ok(())
}

// Namespaces through the write port: a write is refused unless the
// namespace is still at the version it was based on, and a read at a
// revision sees the version whose span covers it.

const FILE: NamespaceId = NamespaceId(0);
const BANNED: RelationId = RelationId(1);
const FILE_OWNER: RelationId = RelationId(0);

fn conflict(result: Result<Revision, NamespaceWriteError>) -> TestResult<Option<Revision>> {
    match result {
        Err(NamespaceWriteError::Conflict { latest }) => Ok(latest),
        other => Err(format!("expected a conflict, got {other:?}").into()),
    }
}

/// The relation's rewrite at the latest revision.
async fn rewrite<S: Stores>(stores: &S, relation: RelationId) -> TestResult<Option<Arc<Rewrite>>> {
    let Some(version) = latest(stores, FILE).await? else {
        return Ok(None);
    };
    Ok(version.namespace().rewrite(&relation).cloned())
}

fn refused_retirement(result: Result<Revision, NamespaceWriteError>) -> bool {
    matches!(result, Err(NamespaceWriteError::NothingToRetire))
}

pub async fn creating_a_namespace_that_has_a_current_version_is_refused<S: Stores>(
    stores: S,
) -> TestResult {
    let created = create(&stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
    assert_eq!(created, Revision(1));
    let refused = try_write_namespace(&stores, FILE, Create(declaring(FILE, &[BANNED])?)).await?;
    assert_eq!(conflict(refused)?, Some(created));
    assert!(rewrite(&stores, BANNED).await?.is_none());
    Ok(())
}

pub async fn a_new_version_closes_the_current_one<S: Stores>(stores: S) -> TestResult {
    let first = create(&stores, FILE, declaring(FILE, &[FILE_OWNER, BANNED])?).await?;
    let second = redeclare(&stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
    assert_eq!(second, Revision(2));
    let latest = latest(&stores, FILE).await?.ok_or("no latest version")?;
    assert_eq!(latest.revision(), second);
    assert_eq!(latest.epoch(FILE_OWNER), Some(first));
    assert!(rewrite(&stores, FILE_OWNER).await?.is_some());
    assert!(rewrite(&stores, BANNED).await?.is_none());
    Ok(())
}

pub async fn a_write_based_on_an_older_version_stores_nothing<S: Stores>(stores: S) -> TestResult {
    let first = create(&stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
    let based_on = |namespace| NewVersion {
        based_on: first,
        namespace,
    };
    let second = write_namespace(&stores, FILE, based_on(declaring(FILE, &[FILE_OWNER])?)).await?;
    let refused = try_write_namespace(&stores, FILE, based_on(declaring(FILE, &[BANNED])?)).await?;
    assert_eq!(conflict(refused)?, Some(second));
    let refused =
        try_write_namespace(&stores, FILE, NamespaceWrite::Retire { based_on: first }).await?;
    assert_eq!(conflict(refused)?, Some(second));
    assert_eq!(
        latest(&stores, FILE)
            .await?
            .ok_or("no latest version")?
            .revision(),
        second
    );
    assert!(rewrite(&stores, BANNED).await?.is_none());
    Ok(())
}

/// Writers on separate tasks, all based on one version, race for it. Each
/// round gets stores from `make`.
pub async fn of_writes_based_on_one_version_exactly_one_succeeds<S, F, M>(make: M) -> TestResult
where
    S: Stores,
    F: Future<Output = TestResult<S>>,
    M: Fn() -> F,
{
    for _ in 0..10 {
        let stores = Arc::new(make().await?);
        let first = create(&*stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
        intern(&*stores, FILE, &declaring(FILE, &[BANNED])?).await?;
        let mut writers = Vec::new();
        for relation in [FILE_OWNER, BANNED, FILE_OWNER, BANNED] {
            let stores = Arc::clone(&stores);
            let write = NewVersion {
                based_on: first,
                namespace: declaring(FILE, &[relation])?,
            };
            writers.push(tokio::spawn(async move {
                stores.writer().write_namespace(FILE, write).await.is_ok()
            }));
        }
        let mut stored = 0;
        for writer in writers {
            stored += usize::from(writer.await?);
        }
        assert_eq!(stored, 1);
    }
    Ok(())
}

pub async fn a_retired_namespace_declares_nothing_until_it_is_created_again<S: Stores>(
    stores: S,
) -> TestResult {
    let first = create(&stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
    let retire = || NamespaceWrite::Retire { based_on: first };
    let retired = write_namespace(&stores, FILE, retire()).await?;
    assert!(latest(&stores, FILE).await?.is_none());
    assert!(rewrite(&stores, FILE_OWNER).await?.is_none());
    let refused = try_write_namespace(
        &stores,
        FILE,
        NewVersion {
            based_on: first,
            namespace: declaring(FILE, &[FILE_OWNER])?,
        },
    )
    .await?;
    assert_eq!(conflict(refused)?, None);
    assert!(refused_retirement(
        try_write_namespace(&stores, FILE, retire()).await?
    ));
    assert!(refused_retirement(
        try_write_namespace(&stores, NamespaceId(3), retire()).await?
    ));
    let again = create(&stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
    assert!(again > retired);
    assert_eq!(
        latest(&stores, FILE)
            .await?
            .ok_or("no latest version")?
            .epoch(FILE_OWNER),
        Some(again)
    );
    Ok(())
}

pub async fn a_read_between_two_versions_sees_the_earlier_one<S: Stores>(stores: S) -> TestResult {
    let reader = stores.reader();
    let opened = |version: Option<Arc<Version>>| version.map(|version| version.revision());
    assert_eq!(opened(reader.version(FILE, Revision(0)).await?), None);
    let first = create(&stores, FILE, declaring(FILE, &[FILE_OWNER])?).await?;
    create(&stores, NamespaceId(1), declaring(FILE, &[])?).await?;
    let second = write_namespace(
        &stores,
        FILE,
        NewVersion {
            based_on: first,
            namespace: declaring(FILE, &[FILE_OWNER, BANNED])?,
        },
    )
    .await?;
    let retired =
        write_namespace(&stores, FILE, NamespaceWrite::Retire { based_on: second }).await?;
    assert_eq!(
        [first, second, retired].map(|revision| revision.0),
        [1, 3, 4]
    );
    let mut seen = Vec::new();
    for revision in 0..=4 {
        seen.push(opened(reader.version(FILE, Revision(revision)).await?));
    }
    assert_eq!(seen, [None, Some(first), Some(first), Some(second), None]);
    assert!(reader.version(NamespaceId(2), Revision(4)).await?.is_none());
    Ok(())
}

// The sample in `docs/specs/one-timeline.md`, judged by the closure: facts
// and namespace versions on one timeline, read at each revision.

fn file_set(relation: RelationId) -> Subjectset {
    at(resource(FILE, "a"), relation)
}

async fn grant<S: Stores>(stores: &S, relation: RelationId, who: &str) -> TestResult<Revision> {
    let fact = Fact {
        subjectset: file_set(relation),
        subject: person(who),
    };
    write(stores, &[Insert(fact)]).await
}

/// Whether each of `owner@carol`, `banned@bob` and `banned@erin` counts.
async fn counted<S: Stores>(stores: &S, revision: Revision) -> TestResult<[bool; 3]> {
    let reader = stores.reader();
    let mut counts = [false; 3];
    for (count, (relation, who)) in
        counts
            .iter_mut()
            .zip([(FILE_OWNER, "carol"), (BANNED, "bob"), (BANNED, "erin")])
    {
        let set = file_set(relation);
        let closure = Closure::new(reader, reader, &set, revision);
        *count = closure.contains(&person(who)).await?;
    }
    Ok(counts)
}

/// The sample's revisions are 10, 12, 14 and so on; the clock counts 1, 2,
/// 3, in the same order.
pub async fn the_one_timeline_sample<S: Stores>(stores: S) -> TestResult {
    let version_1 = create(&stores, FILE, declaring(FILE, &[FILE_OWNER, BANNED])?).await?;
    grant(&stores, FILE_OWNER, "carol").await?;
    let bob = grant(&stores, BANNED, "bob").await?;
    let version_2 = write_namespace(
        &stores,
        FILE,
        NewVersion {
            based_on: version_1,
            namespace: declaring(FILE, &[FILE_OWNER])?,
        },
    )
    .await?;
    let version_3 = write_namespace(
        &stores,
        FILE,
        NewVersion {
            based_on: version_2,
            namespace: declaring(FILE, &[FILE_OWNER, BANNED])?,
        },
    )
    .await?;
    let erin = grant(&stores, BANNED, "erin").await?;
    let retired = write_namespace(
        &stores,
        FILE,
        NamespaceWrite::Retire {
            based_on: version_3,
        },
    )
    .await?;
    let version_4 = create(&stores, FILE, declaring(FILE, &[FILE_OWNER, BANNED])?).await?;
    let bob_again = grant(&stores, BANNED, "bob").await?;

    // Read at 15: version 1, and both facts were written after epoch 10.
    assert_eq!(counted(&stores, bob).await?, [true, true, false]);
    // Read at 25: version 2 doesn't declare `banned`.
    assert_eq!(counted(&stores, version_2).await?, [true, false, false]);
    // Read at 35: `banned` has epoch 30, after Bob's fact but not Erin's.
    assert_eq!(counted(&stores, erin).await?, [true, false, true]);
    // Read at 45: retired, so no version declares anything.
    assert_eq!(counted(&stores, retired).await?, [false; 3]);
    // Read at 55: every epoch is 50, and every fact is older.
    assert_eq!(counted(&stores, version_4).await?, [false; 3]);
    // Read at 65: Bob's fact, written again, opened a new span after 50.
    assert_eq!(counted(&stores, bob_again).await?, [false, true, false]);
    Ok(())
}

const GROUP: NamespaceId = NamespaceId(1);
const VIEWER: RelationId = RelationId(2);
const PARENT: RelationId = RelationId(3);
const INHERITED: RelationId = RelationId(4);

/// `viewer` and `parent` hold facts, and `inherited` is the viewers of
/// each parent.
fn file(relations: &[RelationId]) -> TestResult<Namespace> {
    let rule = |relation| match relation {
        INHERITED => FactTo {
            factset: PARENT,
            computed: VIEWER,
        },
        _ => This,
    };
    let constraints = |relation| match relation {
        VIEWER => vec![Constraint::Identity, Constraint::Subjectset(GROUP, MEMBER)],
        PARENT => vec![Constraint::Resource(FILE)],
        _ => vec![],
    };
    let relations: Vec<_> = relations
        .iter()
        .map(|&relation| (relation, rule(relation), constraints(relation)))
        .collect();
    Ok(Namespace::new(relations)?)
}

/// Whether Alice, a member of `group:eng`, views `file:a` through the
/// nested fact `file:a#viewer@group:eng#member`, and whether Bob, a viewer
/// of `file:root`, inherits `file:a` through the fact
/// `file:a#parent@file:root`. The expansion of `file:a#viewer` lists the
/// facts that count under it.
async fn reached<S: Stores>(stores: &S, revision: Revision) -> TestResult<(bool, bool, Expansion)> {
    let reader = stores.reader();
    let viewer = file_set(VIEWER);
    let inherited = file_set(INHERITED);
    let alice = Closure::new(reader, reader, &viewer, revision)
        .contains(&person("alice"))
        .await?;
    let bob = Closure::new(reader, reader, &inherited, revision)
        .contains(&person("bob"))
        .await?;
    let expanded = Closure::new(reader, reader, &viewer, revision)
        .expand()
        .await?
        .ok_or("no expansion of file:a#viewer")?;
    Ok((alice, bob, expanded))
}

/// A nested subjectset and a parent link written before their relation's
/// epoch don't count, though the facts they lead to do.
pub async fn a_path_through_a_fact_from_before_its_epoch_is_closed<S: Stores>(
    stores: S,
) -> TestResult {
    create(&stores, GROUP, declaring(GROUP, &[MEMBER])?).await?;
    let first = create(&stores, FILE, file(&[VIEWER, PARENT, INHERITED])?).await?;
    let eng = Subject::Subjectset(at(resource(GROUP, "eng"), MEMBER));
    let nested = Fact {
        subjectset: file_set(VIEWER),
        subject: eng.clone(),
    };
    let parent = Fact {
        subjectset: file_set(PARENT),
        subject: Subject::ResourceMember(resource(FILE, "root")),
    };
    let root = || Fact {
        subjectset: at(resource(FILE, "root"), VIEWER),
        subject: person("bob"),
    };
    let grants = [
        Insert(Fact {
            subjectset: at(resource(GROUP, "eng"), MEMBER),
            subject: person("alice"),
        }),
        Insert(nested.clone()),
        Insert(parent.clone()),
        Insert(root()),
    ];
    let granted = write(&stores, &grants).await?;
    let (alice, bob, expanded) = reached(&stores, granted).await?;
    assert!(alice && bob);
    assert_eq!(expanded, Expansion::Subjects(vec![eng.clone()]));

    // `viewer` and `parent` leave and come back, so their epochs move past
    // every fact above. Bob's viewer fact on the root is written again, so
    // only the parent link is from before the epoch.
    let dropped = write_namespace(
        &stores,
        FILE,
        NewVersion {
            based_on: first,
            namespace: declaring(FILE, &[FILE_OWNER])?,
        },
    )
    .await?;
    write_namespace(
        &stores,
        FILE,
        NewVersion {
            based_on: dropped,
            namespace: file(&[VIEWER, PARENT, INHERITED])?,
        },
    )
    .await?;
    let rewritten = write(&stores, &[Insert(root())]).await?;
    let (alice, bob, expanded) = reached(&stores, rewritten).await?;
    assert!(!alice && !bob);
    assert_eq!(expanded, Expansion::Subjects(vec![]));

    let again = write(&stores, &[Insert(nested), Insert(parent)]).await?;
    let (alice, bob, _) = reached(&stores, again).await?;
    assert!(alice && bob);
    Ok(())
}
