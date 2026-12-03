//! A node on the memory table, with the helpers tests reach for: seeding
//! documents, declaring a relation from a rewrite and constraints written
//! with names, and looking names up.

use std::sync::Arc;

use sungma::{
    id::{NamespaceId, RelationId},
    namespace::{Constraint, Namespace, NamespaceError},
    problems::Problems,
    revision::Revision,
    rewrite::Rewrite,
    version::Version,
};
use sungma_check::store::{FactReader, NamespaceReader};
use sungma_lang::{fact, namespace::constraint};
use sungma_names::store::Interner;
use sungma_names::store::Pool;
use sungma_table::memory::{MemorySequence, MemoryTable};
use sungma_write::{
    service::FactWriteService,
    store::{NamespaceWrite, NamespaceWriter},
};

use crate::{CheckReader, Names, Node, SeedError};

type Memory = Arc<MemoryTable>;

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A node on an empty memory table.
pub struct World {
    node: Node<Memory, Arc<MemorySequence>>,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        Self {
            node: Node::memory(),
        }
    }

    /// A world seeded with the documents.
    pub async fn load(namespaces: &[&str], facts: &str) -> Result<Self, SeedError> {
        let world = Self::new();
        world.node.seed(namespaces, facts).await?;
        Ok(world)
    }

    pub fn node(&self) -> &Node<Memory, Arc<MemorySequence>> {
        &self.node
    }

    /// Check's reads: facts and namespace versions.
    pub fn store(&self) -> &CheckReader<Memory> {
        self.node.check()
    }

    pub fn names(&self) -> &Names<Memory> {
        self.node.names()
    }

    /// The name's id in `pool`, minted if it's new there.
    pub async fn intern(&self, pool: Pool, name: &str) -> TestResult<u32> {
        Ok(self.node.interner().intern(pool, name).await?)
    }

    /// Adds the facts in a fact document, in one write; an empty document
    /// writes nothing.
    pub async fn load_facts(&self, json: &str) -> Result<(), SeedError> {
        let facts = fact::parse(json)?;
        if facts.is_empty() {
            return Ok(());
        }
        FactWriteService::new(self.node.interner(), self.node.writer())
            .write(&facts, &[])
            .await?;
        Ok(())
    }

    /// Creates each namespace in the documents; see [`Node::seed`].
    pub async fn load_namespaces(&self, documents: &[&str]) -> Result<(), SeedError> {
        self.node.seed(documents, "[]").await
    }

    pub async fn head(&self) -> TestResult<Revision> {
        Ok(self.store().head().await?)
    }

    /// The namespace's version at the head, `None` when it has none.
    pub async fn latest(&self, namespace: NamespaceId) -> TestResult<Option<Arc<Version>>> {
        let head = self.head().await?;
        Ok(self.store().version(namespace, head).await?)
    }

    /// Declares `relation` in `namespace` with a rewrite that names its
    /// relations and constraints as a document writes them, keeping the
    /// namespace's other relations, as a new version. The namespace is
    /// checked whole, and a refusal fails the test, as does a constraint
    /// that isn't one.
    ///
    /// Each call stores a new version, so a relation it adds gets the
    /// version's revision as its epoch, and facts seeded under it before
    /// the call don't count. Seed facts after declaring their relations.
    pub async fn declare(
        &self,
        namespace: &str,
        relation: &str,
        rewrite: Rewrite<&str>,
        constraints: &[&str],
    ) -> TestResult {
        Ok(self
            .try_declare(namespace, relation, rewrite, constraints)
            .await??)
    }

    /// As [`World::declare`], but a refused namespace is the inner error,
    /// its first problem, which names relations by id.
    pub async fn try_declare(
        &self,
        namespace: &str,
        relation: &str,
        rewrite: Rewrite<&str>,
        constraints: &[&str],
    ) -> TestResult<Result<(), NamespaceError>> {
        let namespace = NamespaceId(self.intern(Pool::Namespaces, namespace).await?);
        let relation = RelationId(self.intern(Pool::Relations, relation).await?);
        let mut names = Vec::new();
        rewrite.visit(&mut |name| names.push(*name));
        let mut ids = Vec::new();
        for name in names {
            ids.push((name, RelationId(self.intern(Pool::Relations, name).await?)));
        }
        let rewrite = rewrite.map(&mut |name| {
            ids.iter()
                .find(|(named, _)| *named == name)
                .map(|(_, id)| *id)
                .unwrap_or(RelationId(u32::MAX))
        });
        let mut interned = Vec::new();
        for text in constraints {
            interned.push(match constraint(text)? {
                Constraint::Identity => Constraint::Identity,
                Constraint::Resource(name) => Constraint::Resource(NamespaceId(
                    self.intern(Pool::Namespaces, name.as_str()).await?,
                )),
                Constraint::Subjectset(name, set) => Constraint::Subjectset(
                    NamespaceId(self.intern(Pool::Namespaces, name.as_str()).await?),
                    RelationId(self.intern(Pool::Relations, set.as_str()).await?),
                ),
            });
        }
        self.redeclare(namespace, relation, Some((rewrite, interned)))
            .await
    }

    /// Writes a version of `namespace` that no longer declares `relation`,
    /// keeping its other relations. A namespace a fact-to-subjectset was
    /// checked against can drop the relation it follows this way.
    pub async fn undeclare(&self, namespace: &str, relation: &str) -> TestResult {
        let namespace = NamespaceId(self.intern(Pool::Namespaces, namespace).await?);
        let relation = RelationId(self.intern(Pool::Relations, relation).await?);
        Ok(self.redeclare(namespace, relation, None).await??)
    }

    /// Writes `namespace`'s next version: its relations but `relation`,
    /// then `relation` as `declared`, when it's given.
    async fn redeclare(
        &self,
        namespace: NamespaceId,
        relation: RelationId,
        declared: Option<(Rewrite, Vec<Constraint>)>,
    ) -> TestResult<Result<(), NamespaceError>> {
        let current = self.latest(namespace).await?;
        let mut relations: Vec<_> = current
            .iter()
            .flat_map(|current| {
                let declared = current.namespace();
                declared.relations().map(move |(relation, rewrite)| {
                    let constraints = declared.constraints(relation).to_vec();
                    (*relation, rewrite.clone(), constraints)
                })
            })
            .filter(|(declared, ..)| *declared != relation)
            .collect();
        if let Some((rewrite, constraints)) = declared {
            relations.push((relation, rewrite, constraints));
        }
        let checked = match Namespace::new(relations) {
            Ok(checked) => checked,
            Err(Problems(problems)) => {
                let first = problems.into_iter().next();
                return Ok(Err(first.ok_or("a refusal without a problem")?.error));
            }
        };
        let write = match current {
            Some(current) => NamespaceWrite::NewVersion {
                based_on: current.revision(),
                namespace: checked,
            },
            None => NamespaceWrite::Create(checked),
        };
        self.node.writer().write_namespace(namespace, write).await?;
        Ok(Ok(()))
    }
}
