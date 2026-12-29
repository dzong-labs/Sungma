//! The file, folder and group namespaces and their facts, on a memory
//! node. The namespaces are documents under `sungma/tests/fixtures/namespaces`,
//! and the facts are `sungma/tests/fixtures/docs.facts.json`.

// Each test file compiles this module separately and uses only part of it.
#![allow(dead_code)]

use sungma::{
    graph::{Subject, Subjectset},
    revision::Revision,
};
use sungma_names::resolve;

pub use sungma_node::testkit::{TestResult, World};

pub const NAMESPACES: [&str; 3] = [
    include_str!("../../../sungma/tests/fixtures/namespaces/group.theory"),
    include_str!("../../../sungma/tests/fixtures/namespaces/folder.theory"),
    include_str!("../../../sungma/tests/fixtures/namespaces/file.theory"),
];

pub const FACTS: &str = include_str!("../../../sungma/tests/fixtures/docs.facts.json");

pub async fn world() -> TestResult<World> {
    Ok(World::load(&NAMESPACES, FACTS).await?)
}

/// Resolves `namespace:id#relation`; `None` if any name was never interned.
pub async fn subjectset(world: &World, text: &str) -> TestResult<Option<Subjectset>> {
    Ok(resolve::known(
        resolve::subjectset(world.names(), &text.parse()?).await,
    )?)
}

/// An identity is not interned, so it needs no lookup.
pub fn identity(identity: &str) -> TestResult<Subject> {
    Ok(Subject::Identity(identity.parse()?))
}

/// The revision of the latest write.
pub async fn head(world: &World) -> TestResult<Revision> {
    world.head().await
}

/// [`subjectset`], failing the test when a name was never interned.
pub async fn known(world: &World, text: &str) -> TestResult<Subjectset> {
    Ok(subjectset(world, text)
        .await?
        .ok_or_else(|| format!("{text} names something never interned"))?)
}
