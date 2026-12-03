//! Minting ids from leased blocks, with nodes simulated as interners
//! sharing one store.

use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    ops::Range,
};

use proptest::{collection::vec, prelude::*, test_runner::TestCaseError};
use sungma::store::StoreError;
use sungma_names::{
    intern::LeasingInterner,
    read::NameRows,
    store::{
        Dictionary, InternError, Interner, NameReader, NameWriter,
        Pool::{self, Relations},
        ReadingDictionary,
    },
    write::NameRowWriter,
};
use sungma_table::{
    memory::{MemorySequence, MemoryTable},
    read::Consistency,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Names over the memory table, which every node shares.
#[derive(Default)]
struct Store {
    table: MemoryTable,
    sequence: MemorySequence,
}

impl Store {
    fn rows(&self) -> NameRows<&MemoryTable> {
        NameRows::new(&self.table, Consistency::Strong)
    }

    fn writer(&self) -> NameRowWriter<&MemoryTable, &MemoryTable, &MemorySequence> {
        NameRowWriter::new(&self.table, &self.table, &self.sequence)
    }

    async fn name(&self, pool: Pool, id: u32) -> Result<Option<String>, StoreError> {
        self.rows().name(pool, id).await
    }
}

/// One node's view of a shared store. A stale node never finds a name, as
/// if another node's insert hadn't reached it; an exhausted node finds no
/// ids left to lease.
#[derive(Clone, Copy)]
struct Node<'a> {
    store: &'a Store,
    stale: bool,
    exhausted: bool,
}

/// A node that reads and writes through `node`.
fn interner(node: Node<'_>, size: u32) -> TestResult<LeasingInterner<Node<'_>, Node<'_>>> {
    let block = NonZeroU32::new(size).ok_or("a block of no ids")?;
    Ok(LeasingInterner::new(node, node, block))
}

fn node(store: &Store, size: u32) -> TestResult<LeasingInterner<Node<'_>, Node<'_>>> {
    interner(
        Node {
            store,
            stale: false,
            exhausted: false,
        },
        size,
    )
}

impl NameReader for Node<'_> {
    async fn id(&self, pool: Pool, name: &str) -> Result<Option<u32>, StoreError> {
        if self.stale {
            return Ok(None);
        }
        self.store.rows().id(pool, name).await
    }

    async fn name(&self, pool: Pool, id: u32) -> Result<Option<String>, StoreError> {
        self.store.name(pool, id).await
    }
}

impl NameWriter for Node<'_> {
    async fn insert_if_absent(&self, pool: Pool, name: &str, id: u32) -> Result<u32, StoreError> {
        self.store.writer().insert_if_absent(pool, name, id).await
    }

    async fn lease(&self, pool: Pool, count: u32) -> Result<Range<u32>, StoreError> {
        if self.exhausted {
            return Ok(0..0);
        }
        self.store.writer().lease(pool, count).await
    }
}

#[tokio::test]
async fn a_name_is_minted_once() -> TestResult {
    let store = Store::default();
    let node = node(&store, 10)?;
    let alice = node.intern(Relations, "alice").await?;
    let bob = node.intern(Relations, "bob").await?;
    assert_ne!(alice, bob);
    assert_eq!(node.intern(Relations, "alice").await?, alice);
    assert_eq!(node.lookup(Relations, "alice").await?, Some(alice));
    assert_eq!(node.lookup(Relations, "carol").await?, None);
    assert_eq!(node.name(Relations, bob).await?.as_deref(), Some("bob"));
    assert_eq!(node.name(Relations, 99).await?, None);
    Ok(())
}

#[tokio::test]
async fn a_reading_dictionary_finds_what_an_interner_minted() -> TestResult {
    let store = Store::default();
    let alice = node(&store, 10)?.intern(Relations, "alice").await?;
    let names = ReadingDictionary(Node {
        store: &store,
        stale: false,
        exhausted: false,
    });
    assert_eq!(names.lookup(Relations, "alice").await?, Some(alice));
    assert_eq!(names.lookup(Relations, "bob").await?, None);
    assert_eq!(
        names.name(Relations, alice).await?.as_deref(),
        Some("alice")
    );
    Ok(())
}

#[tokio::test]
async fn each_pool_mints_its_own_ids() -> TestResult {
    let store = Store::default();
    let node = node(&store, 10)?;
    let pools = [Pool::Namespaces, Pool::Relations];
    for pool in pools {
        assert_eq!(node.intern(pool, "x").await?, 0, "{pool:?}");
    }
    for pool in pools {
        assert_eq!(node.intern(pool, &format!("{pool:?}")).await?, 1);
    }
    for pool in pools {
        let name = format!("{pool:?}");
        assert_eq!(node.name(pool, 1).await?, Some(name));
    }
    Ok(())
}

#[tokio::test]
async fn nodes_mint_from_their_own_blocks() -> TestResult {
    let store = Store::default();
    let (a, b) = (node(&store, 2)?, node(&store, 2)?);
    let mut ids = Vec::new();
    for (node, name) in [(&a, "w"), (&a, "x"), (&b, "y"), (&a, "z")] {
        ids.push(node.intern(Relations, name).await?);
    }
    assert_eq!(ids, [0, 1, 2, 4]);
    Ok(())
}

#[tokio::test]
async fn the_first_insert_of_a_name_wins() -> TestResult {
    let store = Store::default();
    let a = node(&store, 10)?;
    let b = interner(
        Node {
            store: &store,
            stale: true,
            exhausted: false,
        },
        10,
    )?;
    let first = a.intern(Relations, "alice").await?;
    // b misses a's insert, mints 10 from its own block, and loses.
    assert_eq!(b.intern(Relations, "alice").await?, first);
    assert_eq!(store.name(Relations, 10).await?, None);
    Ok(())
}

#[tokio::test]
async fn interning_fails_once_the_ids_run_out() -> TestResult {
    let store = Store::default();
    let node = interner(
        Node {
            store: &store,
            stale: false,
            exhausted: true,
        },
        10,
    )?;
    let error = node
        .intern(Relations, "alice")
        .await
        .err()
        .ok_or("interned")?;
    assert!(
        matches!(error, InternError::Exhausted(Relations)),
        "{error}"
    );
    Ok(())
}

/// `(node, pool, name)`: the node interns name `n{name}` in `POOLS[pool]`.
type Intern = (usize, usize, usize);

const POOLS: [Pool; 2] = [Relations, Pool::Namespaces];

/// Nodes of the given block sizes, stale or not, intern names in turn.
async fn ids_are_unique_and_stable(
    nodes: Vec<(u32, bool)>,
    interns: Vec<Intern>,
) -> Result<(), TestCaseError> {
    let store = Store::default();
    let nodes: Vec<_> = nodes
        .into_iter()
        .map(|(size, stale)| {
            let node = Node {
                store: &store,
                stale,
                exhausted: false,
            };
            interner(node, size).map_err(|error| TestCaseError::fail(error.to_string()))
        })
        .collect::<Result<_, _>>()?;
    let mut ids = HashMap::new();
    for (node, pool, name) in interns {
        let name = format!("n{name}");
        let node = nodes
            .get(node % nodes.len())
            .ok_or_else(|| TestCaseError::fail("no node"))?;
        let in_pool = *POOLS
            .get(pool)
            .ok_or_else(|| TestCaseError::fail("no pool"))?;
        let id = node.intern(in_pool, &name).await?;
        let first = *ids.entry((pool, name.clone())).or_insert(id);
        prop_assert_eq!(id, first, "{} in {:?}", name, in_pool);
        prop_assert_eq!(store.name(in_pool, id).await?, Some(name));
    }
    let mut taken = HashSet::new();
    for ((pool, name), id) in ids {
        prop_assert!(taken.insert((pool, id)), "{name} shares {id}");
    }
    Ok(())
}

proptest! {
    /// However nodes interleave, a name keeps one id in its pool and no
    /// two names in a pool share one.
    #[test]
    fn a_name_keeps_one_id_across_nodes(
        nodes in vec((1..4u32, any::<bool>()), 1..4),
        interns in vec((0..4usize, 0..2usize, 0..6usize), 0..40),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(ids_are_unique_and_stable(nodes, interns))?;
    }
}
