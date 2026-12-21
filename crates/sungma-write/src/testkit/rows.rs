//! What the row writer does over a table beyond the shared store tests:
//! writers with clocks of their own, the unit of work's limit, names a
//! version needs, races between writers, and spans their pointers disagree
//! with. A table's crate calls [`row_writer_tests!`](crate::row_writer_tests)
//! with a [`Make`] for its table.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use parking_lot::Mutex;

use bounded_clock::{DevClock, Nanos};
use sungma::{
    graph::{Fact, Resource, Subject, Subjectset},
    id::{NamespaceId, RelationId},
    name::{Identity, ResourceId},
    namespace::{Constraint, Namespace},
    revision::Revision,
    rewrite::Rewrite::This,
};
use sungma_check::{
    rows::RowReader,
    store::{FactReader, NamespaceReader},
};
use sungma_names::store::{NameWriter, Pool};
use sungma_names::{read::NameRows, write::NameRowWriter};
use sungma_table::{
    TableError,
    item::{Item, Value},
    key::Key,
    memory::{MemorySequence, MemoryTable},
    read::{Consistency, ItemReader, Query},
    sequence::Sequence,
    write::{CommitError, ItemWriter, Step, Work},
};

use super::{Parse, Print, TestResult, parse, print};
use crate::{
    rows::RowWriter,
    store::{
        FactWrite::{Insert, Retire},
        FactWriteError, FactWriter, NamespaceWrite, NamespaceWriteError, NamespaceWriter,
    },
};

/// Writes a test for each function here, on the tables `$make` makes, a
/// [`Make`].
#[macro_export]
macro_rules! row_writer_tests {
    ($make:expr) => {
        $crate::row_writer_tests!(@each $make;
            a_writer_behind_the_head_catches_up,
            a_writer_that_keeps_losing_races_catches_up_each_time,
            a_write_past_one_unit_of_work_is_refused,
            a_namespace_without_names_is_refused,
            a_namespace_write_reads_and_guards_only_the_namespaces_it_judges,
            a_namespace_write_that_fills_one_unit_of_work_is_written,
            a_span_its_pointer_disagrees_with_is_reported,
        );

        #[::tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn of_writers_on_one_version_exactly_one_succeeds() -> $crate::testkit::TestResult {
            $crate::testkit::rows::of_writers_on_one_version_exactly_one_succeeds($make).await
        }

        #[::tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn an_insert_racing_a_drop_lands_before_it_or_not_at_all() -> $crate::testkit::TestResult {
            $crate::testkit::rows::an_insert_racing_a_drop_lands_before_it_or_not_at_all($make)
                .await
        }
    };
    (@each $make:expr; $($test:ident,)*) => {
        $(
            #[::tokio::test]
            async fn $test() -> $crate::testkit::TestResult {
                use $crate::testkit::rows::Make as _;
                $crate::testkit::rows::$test($make.make().await?).await
            }
        )*
    };
}

/// A table and its sequence, shared by every writer and reader a test makes.
pub trait Table: ItemReader + ItemWriter + Sequence + Clone + Send + Sync + 'static {}

impl<T: ItemReader + ItemWriter + Sequence + Clone + Send + Sync + 'static> Table for T {}

/// Makes a fresh, empty table.
pub trait Make<E>: Send + Sync {
    fn make(&self) -> impl std::future::Future<Output = TestResult<E>> + Send;
}

/// The memory table and sequence as one table.
#[derive(Clone, Default)]
pub struct Memory(Arc<MemoryTable>, Arc<MemorySequence>);

impl ItemReader for Memory {
    async fn get(&self, key: &Key, consistency: Consistency) -> Result<Option<Item>, TableError> {
        self.0.get(key, consistency).await
    }

    async fn query(
        &self,
        query: &Query,
        consistency: Consistency,
    ) -> Result<Vec<(Vec<u8>, Item)>, TableError> {
        self.0.query(query, consistency).await
    }
}

impl ItemWriter for Memory {
    fn max_steps(&self) -> usize {
        self.0.max_steps()
    }

    async fn commit(&self, work: Work) -> Result<(), CommitError> {
        self.0.commit(work).await
    }
}

impl Sequence for Memory {
    async fn next(&self, key: &Key, count: u64) -> Result<std::ops::Range<u64>, TableError> {
        self.1.next(key, count).await
    }
}

/// Makes empty memory tables.
pub struct MakeMemory;

impl Make<Memory> for MakeMemory {
    async fn make(&self) -> TestResult<Memory> {
        Ok(Memory::default())
    }
}

/// A writer with a clock of its own, as a node of its own has.
pub fn writer<E: Table>(
    table: &E,
    clock: DevClock,
) -> RowWriter<E, E, DevClock, NameRows<E>, Print> {
    let names = NameRows::new(table.clone(), Consistency::Strong);
    RowWriter::new(table.clone(), table.clone(), clock, names, print as Print)
}

pub fn reader<E: Table>(table: &E) -> RowReader<E, NameRows<E>, Parse> {
    let names = NameRows::new(table.clone(), Consistency::Eventual);
    RowReader::new(table.clone(), names, parse as Parse, 16)
}

fn names<E: Table>(table: &E) -> NameRowWriter<E, E, E> {
    NameRowWriter::new(table.clone(), table.clone(), table.clone())
}

pub const DOC: NamespaceId = NamespaceId(0);
pub const OWNER: RelationId = RelationId(0);
pub const OTHER: RelationId = RelationId(1);

pub fn declaring(relation: RelationId) -> TestResult<Namespace> {
    Ok(Namespace::new(vec![(
        relation,
        This,
        vec![Constraint::Identity],
    )])?)
}

/// Interns `doc`, `owner` and `other`, and creates `doc` declaring `owner`.
pub async fn declared<E: Table>(table: &E) -> TestResult<Revision> {
    let names = names(table);
    for (pool, name, id) in [
        (Pool::Namespaces, "doc", DOC.0),
        (Pool::Relations, "owner", OWNER.0),
        (Pool::Relations, "other", OTHER.0),
    ] {
        names.insert_if_absent(pool, name, id).await?;
    }
    Ok(writer(table, DevClock::default())
        .write_namespace(DOC, NamespaceWrite::Create(declaring(OWNER)?))
        .await?)
}

/// `doc:id#owner@who`.
pub fn owner(id: &str, who: &str) -> Fact {
    Fact {
        subjectset: Subjectset {
            resource: Resource {
                namespace: DOC,
                id: ResourceId::new_unchecked(id),
            },
            relation: OWNER,
        },
        subject: Subject::Identity(Identity::new_unchecked(who)),
    }
}

/// A writer whose clock is behind the head is refused, moves its clock
/// past the head, and lands its write after every earlier one.
pub async fn a_writer_behind_the_head_catches_up<E: Table>(table: E) -> TestResult {
    declared(&table).await?;
    let ahead = writer(&table, DevClock::default());
    // Further behind than sixteen tries a revision apart would reach.
    for _ in 0..20 {
        ahead.write(&[]).await?;
    }
    let behind = writer(&table, DevClock::default());
    let landed = behind.write(&[Insert(owner("a", "alice"))]).await?;
    assert_eq!(landed, Revision(22));
    let reader = reader(&table);
    assert_eq!(reader.head().await?, Revision(22));
    let set = owner("a", "alice").subjectset;
    assert_eq!(reader.subjects(&set, Revision(21)).await?, []);
    assert_eq!(reader.subjects(&set, Revision(22)).await?.len(), 1);
    let version = writer(&table, DevClock::default())
        .write_namespace(
            DOC,
            NamespaceWrite::NewVersion {
                based_on: Revision(1),
                namespace: declaring(OWNER)?,
            },
        )
        .await?;
    assert_eq!(version, Revision(23));
    let names = NameRows::new(table.clone(), Consistency::Strong);
    let opened = RowWriter::dev(table.clone(), table, names, print as Print).await?;
    assert_eq!(opened.write(&[]).await?, Revision(24));
    Ok(())
}

/// A table where another writer moves the head far ahead just before each
/// of the first `races` commits, so each of them loses its race.
#[derive(Clone)]
struct Racing<E> {
    table: E,
    races: Arc<AtomicUsize>,
}

impl<E: Table> ItemReader for Racing<E> {
    async fn get(&self, key: &Key, consistency: Consistency) -> Result<Option<Item>, TableError> {
        self.table.get(key, consistency).await
    }

    async fn query(
        &self,
        query: &Query,
        consistency: Consistency,
    ) -> Result<Vec<(Vec<u8>, Item)>, TableError> {
        self.table.query(query, consistency).await
    }
}

impl<E: Table> ItemWriter for Racing<E> {
    fn max_steps(&self) -> usize {
        self.table.max_steps()
    }

    async fn commit(&self, work: Work) -> Result<(), CommitError> {
        let racing = self
            .races
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            });
        if racing.is_ok() {
            let head = sungma_schema::head::read(&self.table, Consistency::Strong)
                .await
                .map_err(|error| TableError(error.to_string()))?
                .ok_or_else(|| TableError("no head to race past".to_owned()))?;
            let ahead = sungma_schema::head::step(Some(head), Revision(head.0 + 100));
            self.table.commit(Work(vec![ahead])).await?;
        }
        self.table.commit(work).await
    }
}

impl<E: Table> Sequence for Racing<E> {
    async fn next(&self, key: &Key, count: u64) -> Result<std::ops::Range<u64>, TableError> {
        self.table.next(key, count).await
    }
}

/// A write whose head step is refused moves its clock past the head
/// before trying again, so each lost race costs one try, and a write that
/// loses ten in a row still lands.
pub async fn a_writer_that_keeps_losing_races_catches_up_each_time<E: Table>(
    table: E,
) -> TestResult {
    declared(&table).await?;
    let racing = Racing {
        table,
        races: Arc::new(AtomicUsize::new(10)),
    };
    let writer = writer(&racing, DevClock::default());
    let landed = writer.write(&[Insert(owner("a", "alice"))]).await;
    assert_eq!(landed?, Revision(1 + 10 * 100 + 1));
    Ok(())
}

/// A unit of work holds 100 rows; a larger write is refused before it's
/// committed, takes no revision, and stores nothing.
pub async fn a_write_past_one_unit_of_work_is_refused<E: Table>(table: E) -> TestResult {
    declared(&table).await?;
    let writer = writer(&table, DevClock::default());
    let reader = reader(&table);
    let grants = |count: usize| -> Vec<_> {
        (0..count)
            .map(|i| Insert(owner("a", &format!("p{i}"))))
            .collect()
    };
    // The head, a check of `doc`, and a pointer and a span per grant.
    let full = grants(49);
    let mut past = full.clone();
    past.push(Retire(owner("b", "absent")));
    // The head and a pointer check per retirement of an absent fact.
    let retires: Vec<_> = (0..100)
        .map(|i| Retire(owner("b", &format!("p{i}"))))
        .collect();
    let mut head = Revision(1);
    let fewer = retires.get(..99).ok_or("fewer than 99 retirements")?;
    for (refused, fits) in [
        (past.as_slice(), full.as_slice()),
        (retires.as_slice(), fewer),
    ] {
        let refusal = writer
            .write(refused)
            .await
            .err()
            .ok_or("a write past one unit of work landed")?;
        assert!(
            refusal.to_string().contains("more than one write holds"),
            "{refusal}"
        );
        assert_eq!(reader.head().await?, head);
        head = Revision(head.0 + 1);
        assert_eq!(writer.write(fits).await?, head);
    }
    // A pointer and a closed span per retirement of a stored fact, and the
    // head, a check of `doc`, and a pointer and a span for the new grant.
    let mut retires: Vec<_> = (0..49)
        .map(|i| Retire(owner("a", &format!("p{i}"))))
        .collect();
    retires.push(Insert(owner("c", "new")));
    let refusal = writer
        .write(&retires)
        .await
        .err()
        .ok_or("a write past one unit of work landed")?;
    assert!(
        matches!(refusal, FactWriteError::TooLarge { rows: 102, .. }),
        "{refusal}"
    );
    assert_eq!(reader.head().await?, head);
    Ok(())
}

/// A namespace write prints its document, so it needs a name for the
/// namespace and each relation.
pub async fn a_namespace_without_names_is_refused<E: Table>(table: E) -> TestResult {
    let writer = writer(&table, DevClock::default());
    let refused = writer
        .write_namespace(DOC, NamespaceWrite::Create(declaring(OWNER)?))
        .await
        .err()
        .ok_or("a namespace without names was written")?;
    assert_eq!(
        refused.to_string(),
        "store failure: Namespaces id 0 has no name"
    );
    let names = names(&table);
    names.insert_if_absent(Pool::Namespaces, "doc", 0).await?;
    let refused = writer
        .write_namespace(DOC, NamespaceWrite::Create(declaring(OWNER)?))
        .await
        .err()
        .ok_or("a relation without a name was written")?;
    assert_eq!(
        refused.to_string(),
        "store failure: Relations id 0 has no name"
    );
    Ok(())
}

/// A table that records the key of every item read and every step
/// committed, and holds a unit of work to at most `most` steps.
#[derive(Clone)]
struct Watched<E> {
    table: E,
    read: Arc<Mutex<Vec<Key>>>,
    committed: Arc<Mutex<Vec<Key>>>,
    most: usize,
}

impl<E: Table> Watched<E> {
    fn new(table: E, most: usize) -> Self {
        Self {
            table,
            read: Arc::default(),
            committed: Arc::default(),
            most,
        }
    }
}

impl<E: Table> ItemReader for Watched<E> {
    async fn get(&self, key: &Key, consistency: Consistency) -> Result<Option<Item>, TableError> {
        self.read.lock().push(key.clone());
        self.table.get(key, consistency).await
    }

    async fn query(
        &self,
        query: &Query,
        consistency: Consistency,
    ) -> Result<Vec<(Vec<u8>, Item)>, TableError> {
        self.table.query(query, consistency).await
    }
}

impl<E: Table> ItemWriter for Watched<E> {
    fn max_steps(&self) -> usize {
        self.most.min(self.table.max_steps())
    }

    async fn commit(&self, work: Work) -> Result<(), CommitError> {
        let keys = work.0.iter().map(|step| step.key().clone());
        self.committed.lock().extend(keys);
        self.table.commit(work).await
    }
}

impl<E: Table> Sequence for Watched<E> {
    async fn next(&self, key: &Key, count: u64) -> Result<std::ops::Range<u64>, TableError> {
        self.table.next(key, count).await
    }
}

/// A namespace write reads and guards the latest row of each namespace
/// whose relations it judges: one a constraint `namespace#relation` names,
/// or one a fact-to-subjectset's factset takes. A namespace named only by
/// a plain resource constraint is neither read nor guarded.
pub async fn a_namespace_write_reads_and_guards_only_the_namespaces_it_judges<E: Table>(
    table: E,
) -> TestResult {
    declared(&table).await?;
    let (plain, followed, constrained) = (NamespaceId(5), NamespaceId(6), NamespaceId(7));
    let viewer = RelationId(2);
    let names = names(&table);
    for (pool, name, id) in [
        (Pool::Namespaces, "plain", plain.0),
        (Pool::Namespaces, "followed", followed.0),
        (Pool::Namespaces, "constrained", constrained.0),
        (Pool::Relations, "viewer", viewer.0),
    ] {
        names.insert_if_absent(pool, name, id).await?;
    }
    let watched = Watched::new(table, usize::MAX);
    let writer = writer(&watched, DevClock::default());
    let latest = |namespace| sungma_schema::namespaces::latest_key(namespace);
    let seen = |keys: &Arc<Mutex<Vec<Key>>>, namespace| keys.lock().contains(&latest(namespace));
    // `doc` is judged through the factset `other` takes it in.
    let following = Namespace::new(vec![
        (OWNER, This, vec![Constraint::Resource(plain)]),
        (OTHER, This, vec![Constraint::Resource(DOC)]),
        (
            viewer,
            sungma::rewrite::Rewrite::FactTo {
                factset: OTHER,
                computed: OWNER,
            },
            vec![],
        ),
    ])?;
    writer
        .write_namespace(followed, NamespaceWrite::Create(following))
        .await?;
    for keys in [&watched.read, &watched.committed] {
        assert!(seen(keys, DOC));
        assert!(!seen(keys, plain));
    }
    watched.read.lock().clear();
    watched.committed.lock().clear();
    // `doc` is judged through the constraint `doc#owner`.
    let constraining = Namespace::new(vec![(
        OWNER,
        This,
        vec![
            Constraint::Resource(plain),
            Constraint::Subjectset(DOC, OWNER),
        ],
    )])?;
    writer
        .write_namespace(constrained, NamespaceWrite::Create(constraining))
        .await?;
    for keys in [&watched.read, &watched.committed] {
        assert!(seen(keys, DOC));
        assert!(!seen(keys, plain));
    }
    Ok(())
}

/// A namespace write takes the head, the namespace's entry and its latest
/// row, and a check of each namespace it's judged by: a write that needs
/// exactly a unit of work is written, and one a step past it is refused.
pub async fn a_namespace_write_that_fills_one_unit_of_work_is_written<E: Table>(
    table: E,
) -> TestResult {
    declared(&table).await?;
    let (one, two) = (NamespaceId(7), NamespaceId(8));
    let names = names(&table);
    for (name, id) in [("one", one.0), ("two", two.0)] {
        names.insert_if_absent(Pool::Namespaces, name, id).await?;
    }
    let writer = writer(&Watched::new(table, 4), DevClock::default());
    let judged_by = |namespaces: &[NamespaceId]| -> TestResult<NamespaceWrite> {
        let constraints = namespaces
            .iter()
            .map(|&namespace| Constraint::Subjectset(namespace, OWNER))
            .collect();
        Ok(NamespaceWrite::Create(Namespace::new(vec![(
            OWNER,
            This,
            constraints,
        )])?))
    };
    writer.write_namespace(one, judged_by(&[DOC])?).await?;
    let refused = writer
        .write_namespace(two, judged_by(&[DOC, one])?)
        .await
        .err()
        .ok_or("a write past one unit of work landed")?;
    assert!(
        matches!(refused, NamespaceWriteError::TooLarge { rows: 5, most: 4 }),
        "{refused}"
    );
    Ok(())
}

/// A span whose row disagrees with its fact's pointer can't be closed by
/// trying again: the write reports the row rather than a lost race.
pub async fn a_span_its_pointer_disagrees_with_is_reported<E: Table>(table: E) -> TestResult {
    declared(&table).await?;
    let writer = writer(&table, DevClock::default());
    let fact = owner("a", "alice");
    let written = writer.write(&[Insert(fact.clone())]).await?;
    // Retire the span behind the pointer's back.
    let span = sungma_schema::facts::span(&fact.subjectset, &fact.subject, written);
    let retire = Step::Update {
        key: span,
        set: Item::new().with("retired", Value::Number(written.0 + 1)),
        remove: vec![],
        expect: vec![],
    };
    table.commit(Work(vec![retire])).await?;
    let refused = writer
        .write(&[Retire(fact)])
        .await
        .err()
        .ok_or("a span its pointer disagrees with was closed")?;
    let message = refused.to_string();
    assert!(!message.contains("races"), "{message}");
    assert!(message.contains("span"), "{message}");
    Ok(())
}

/// Writers each with a clock of its own, all based on one version, race
/// for it: the unit of work's conditions let exactly one through.
pub async fn of_writers_on_one_version_exactly_one_succeeds<E: Table>(
    make: impl Make<E>,
) -> TestResult {
    for _ in 0..5 {
        let table = make.make().await?;
        let first = declared(&table).await?;
        let mut racers = Vec::new();
        for _ in 0..4 {
            let node = writer(&table, DevClock::default());
            let write = NamespaceWrite::NewVersion {
                based_on: first,
                namespace: declaring(OWNER)?,
            };
            racers.push(tokio::spawn(async move {
                node.write_namespace(DOC, write).await.is_ok()
            }));
        }
        let mut stored = 0;
        for racer in racers {
            stored += usize::from(racer.await?);
        }
        assert_eq!(stored, 1);
    }
    Ok(())
}

/// A fact write is judged by the latest versions when it lands: an insert
/// under a relation another writer drops at the same time lands before the
/// drop, or is refused.
pub async fn an_insert_racing_a_drop_lands_before_it_or_not_at_all<E: Table>(
    make: impl Make<E>,
) -> TestResult {
    for _ in 0..10 {
        let table = make.make().await?;
        let first = declared(&table).await?;
        // Far ahead, so the head never refuses the insert.
        let facts = writer(&table, DevClock::starting_after(Nanos(1000)));
        let namespaces = writer(&table, DevClock::default());
        let grants: Vec<_> = (0..40)
            .map(|i| Insert(owner("a", &format!("p{i}"))))
            .collect();
        let write = NamespaceWrite::NewVersion {
            based_on: first,
            namespace: declaring(OTHER)?,
        };
        let insert = tokio::spawn(async move { facts.write(&grants).await });
        let drop = tokio::spawn(async move { namespaces.write_namespace(DOC, write).await });
        let (inserted, dropped) = (insert.await?, drop.await??);
        let reader = reader(&table);
        let latest = reader
            .version(DOC, Revision(2000))
            .await?
            .ok_or("no version after the drop")?;
        assert!(latest.declares(OTHER));
        match inserted {
            Ok(revision) => {
                let at_insert = reader
                    .version(DOC, revision)
                    .await?
                    .ok_or("no version at the insert")?;
                assert!(
                    at_insert.declares(OWNER),
                    "{revision:?} landed after the drop at {dropped:?}"
                );
            }
            Err(refused) => assert!(
                matches!(refused, FactWriteError::Undeclared(_)),
                "{refused}"
            ),
        }
    }
    Ok(())
}
