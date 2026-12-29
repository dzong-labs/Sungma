//! Contains and Expand against the namespaces in [`common`].

mod world;

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex},
};

use proptest::{prelude::*, sample::subsequence, test_runner::TestCaseError};
use sungma::{
    graph::{Subject, Subjectset},
    id::NamespaceId,
    namespace::Namespace,
    non_empty::NonEmpty,
    revision::Revision,
    rewrite::Rewrite::{self, Computed, Exclusion, Intersection, This, Union},
    store::StoreError,
    version::{Epochs, Version},
};
use sungma_check::{
    closure::{Closure, ClosureError, Expansion, MAX_DEPTH},
    store::FactReader,
    store::NamespaceReader,
};
use sungma_names::store::Pool;
use sungma_write::store::{NamespaceWrite, NamespaceWriter};
use sungma_write::testkit::fail;
use world::{TestResult, World, head, identity, known, world};

/// Retires `namespace`'s latest version.
async fn retire(world: &World, namespace: &str) -> TestResult {
    let id = NamespaceId(world.intern(Pool::Namespaces, namespace).await?);
    let based_on = world.latest(id).await?.ok_or("no version")?.revision();
    let retire = NamespaceWrite::Retire { based_on };
    world.node().writer().write_namespace(id, retire).await?;
    Ok(())
}

/// Whether an identity is in the closure of `namespace:id#relation` at
/// `revision`, or the closure's error.
async fn outcome_at(
    world: &World,
    set: &str,
    who: &str,
    revision: Revision,
) -> TestResult<Result<bool, ClosureError>> {
    let Some(set) = world::subjectset(world, set).await? else {
        return Ok(Ok(false));
    };
    let subject = identity(who)?;
    agree(
        &Closure::new(world.store(), world.store(), &set, revision),
        subject,
    )
    .await
}

/// [`Closure::contains`], checked against [`Closure::decide`]: the same
/// verdict, or both fail.
async fn agree<T: NamespaceReader + Sync, F: FactReader + Sync>(
    closure: &Closure<'_, T, F>,
    subject: Subject,
) -> TestResult<Result<bool, ClosureError>> {
    let fast = closure.contains(&subject).await;
    let decided = closure.decide(subject).await;
    match (&fast, &decided) {
        (Ok(fast), Ok(decided)) => assert_eq!(*fast, decided.outcome.is_member()),
        (Err(_), Err(_)) => {}
        _ => return Err(format!("contains {fast:?} and decide {decided:?} disagree").into()),
    }
    Ok(fast)
}

async fn check_at(world: &World, set: &str, who: &str, revision: Revision) -> TestResult<bool> {
    Ok(outcome_at(world, set, who, revision).await??)
}

/// [`check_at`] the latest revision.
async fn check(world: &World, set: &str, who: &str) -> TestResult<bool> {
    check_at(world, set, who, head(world).await?).await
}

#[tokio::test]
async fn owner_is_editor_and_viewer() -> TestResult {
    let world = world().await?;
    assert!(check(&world, "file:design.md#editor", "carol").await?);
    assert!(check(&world, "file:design.md#viewer", "carol").await?);
    Ok(())
}

#[tokio::test]
async fn group_member_views_through_parent_chain() -> TestResult {
    let world = world().await?;
    assert!(check(&world, "folder:root#viewer", "alice").await?);
    assert!(check(&world, "folder:specs#viewer", "alice").await?);
    assert!(check(&world, "file:design.md#viewer", "alice").await?);
    Ok(())
}

#[tokio::test]
async fn fact_to_subjectset_follows_the_resource_of_a_stored_subjectset() -> TestResult {
    let world = world().await?;
    assert!(check(&world, "file:notes.md#viewer", "alice").await?);
    assert!(!check(&world, "file:notes.md#viewer", "frank").await?);
    Ok(())
}

#[tokio::test]
async fn banned_is_excluded() -> TestResult {
    let world = world().await?;
    assert!(check(&world, "folder:specs#viewer", "bob").await?);
    assert!(!check(&world, "file:design.md#viewer", "bob").await?);
    Ok(())
}

#[tokio::test]
async fn ban_on_a_folder_cuts_off_everything_below_it() -> TestResult {
    let world = world().await?;
    assert!(check(&world, "folder:root#viewer", "erin").await?);
    assert!(!check(&world, "folder:specs#viewer", "erin").await?);
    assert!(!check(&world, "file:design.md#viewer", "erin").await?);
    Ok(())
}

#[tokio::test]
async fn auditor_must_also_be_viewer() -> TestResult {
    let world = world().await?;
    assert!(check(&world, "file:design.md#auditor", "alice").await?);
    assert!(!check(&world, "file:design.md#auditor", "dave").await?);
    Ok(())
}

#[tokio::test]
async fn unknown_names_are_not_members() -> TestResult {
    let world = world().await?;
    assert!(!check(&world, "file:design.md#viewer", "mallory").await?);
    assert!(!check(&world, "file:nowhere.md#viewer", "alice").await?);
    Ok(())
}

/// The docs world plus cycles of stored subjectsets. `ring_a` and `ring_b`
/// contain each other and nobody else. `cyc_a` and `cyc_b` contain each
/// other, and `cyc_a` also reaches alice through `cyc_c`; `cyc_b` is
/// interned first, so the cyclic nested set is read before `cyc_c`.
async fn ringed_world() -> TestResult<World> {
    let world = world().await?;
    let facts = r#"[
        { "namespace": "group", "resource": "ring_a", "relation": "member", "subject": { "namespace": "group", "resource": "ring_b", "relation": "member" } },
        { "namespace": "group", "resource": "ring_b", "relation": "member", "subject": { "namespace": "group", "resource": "ring_a", "relation": "member" } },
        { "namespace": "group", "resource": "cyc_a", "relation": "member", "subject": { "namespace": "group", "resource": "cyc_b", "relation": "member" } },
        { "namespace": "group", "resource": "cyc_b", "relation": "member", "subject": { "namespace": "group", "resource": "cyc_a", "relation": "member" } },
        { "namespace": "group", "resource": "cyc_a", "relation": "member", "subject": { "namespace": "group", "resource": "cyc_c", "relation": "member" } },
        { "namespace": "group", "resource": "cyc_c", "relation": "member", "subject": { "identity": "alice" } },
        { "namespace": "folder", "resource": "open", "relation": "viewer", "subject": { "identity": "alice" } },
        { "namespace": "folder", "resource": "open", "relation": "banned", "subject": { "namespace": "group", "resource": "ring_a", "relation": "member" } },
        { "namespace": "file", "resource": "ring.md", "relation": "viewer", "subject": { "namespace": "group", "resource": "ring_a", "relation": "member" } },
        { "namespace": "file", "resource": "ring.md", "relation": "owner", "subject": { "identity": "alice" } }
    ]"#;
    world.load_facts(facts).await?;
    Ok(world)
}

#[tokio::test]
async fn a_cycle_of_parents_adds_no_member() -> TestResult {
    let world = world().await?;
    assert!(!check(&world, "folder:loop_a#viewer", "alice").await?);
    Ok(())
}

#[tokio::test]
async fn a_cycle_of_subjectsets_adds_no_member() -> TestResult {
    let world = ringed_world().await?;
    assert!(!check(&world, "group:ring_a#member", "alice").await?);
    assert!(!check(&world, "group:cyc_a#member", "bob").await?);
    Ok(())
}

#[tokio::test]
async fn a_cyclic_nested_set_does_not_hide_a_later_one() -> TestResult {
    let world = ringed_world().await?;
    assert!(check(&world, "group:cyc_a#member", "alice").await?);
    assert!(check(&world, "group:cyc_b#member", "alice").await?);
    Ok(())
}

#[tokio::test]
async fn a_cyclic_union_operand_does_not_hide_a_later_one() -> TestResult {
    let world = ringed_world().await?;
    // this cycles through ring_a; editor grants through owner.
    assert!(check(&world, "file:ring.md#viewer", "alice").await?);
    Ok(())
}

#[tokio::test]
async fn a_cycle_under_an_exclusion_excludes_nobody() -> TestResult {
    let world = ringed_world().await?;
    assert!(check(&world, "folder:open#viewer", "alice").await?);
    Ok(())
}

/// Checks `group:g0#member` down a chain of `length` subjectsets, with
/// `more` facts loaded after the chain.
async fn chain(length: usize, more: &[&str]) -> TestResult<Result<bool, ClosureError>> {
    let world = world().await?;
    let mut facts: Vec<String> = (1..length)
        .map(|i| {
            format!(
                r#"{{ "namespace": "group", "resource": "g{}", "relation": "member", "subject": {{ "namespace": "group", "resource": "g{i}", "relation": "member" }} }}"#,
                i - 1
            )
        })
        .collect();
    facts.extend(more.iter().map(ToString::to_string));
    // A unit of work holds 100 rows and each new fact takes two.
    for facts in facts.chunks(40) {
        let facts = format!("[{}]", facts.join(","));
        world.load_facts(&facts).await?;
    }
    outcome_at(&world, "group:g0#member", "alice", head(&world).await?).await
}

#[tokio::test]
async fn a_chain_may_be_max_depth_long() -> TestResult {
    assert!(!chain(MAX_DEPTH, &[]).await??);
    Ok(())
}

#[tokio::test]
async fn a_longer_chain_exceeds_depth() -> TestResult {
    let result = chain(MAX_DEPTH + 1, &[]).await?;
    assert!(matches!(
        result,
        Err(ClosureError::DepthExceeded(MAX_DEPTH))
    ));
    Ok(())
}

#[tokio::test]
async fn passing_the_depth_limit_ends_the_check() -> TestResult {
    // g1 is interned before `holds`, so the chain is walked first, and
    // `holds` would find alice after it.
    let holds = [
        r#"{ "namespace": "group", "resource": "g0", "relation": "member", "subject": { "namespace": "group", "resource": "holds", "relation": "member" } }"#,
        r#"{ "namespace": "group", "resource": "holds", "relation": "member", "subject": { "identity": "alice" } }"#,
    ];
    let result = chain(MAX_DEPTH + 1, &holds).await?;
    assert!(matches!(
        result,
        Err(ClosureError::DepthExceeded(MAX_DEPTH))
    ));
    assert!(chain(MAX_DEPTH, &holds).await??);
    Ok(())
}

/// A namespace a parent may name, checked to declare `viewer` when `file`
/// was written, can lose it later: a namespace write checks only its own
/// references.
#[tokio::test]
async fn late_bound_relation_missing_on_target_is_empty() -> TestResult {
    let world = world().await?;
    world
        .declare("group", "viewer", This, &["@identity"])
        .await?;
    let parents = ["folder", "folder#owner", "group", "@identity"];
    world.declare("file", "parent", This, &parents).await?;
    let facts = r#"[
        { "namespace": "file", "resource": "stray.md", "relation": "parent", "subject": { "namespace": "group", "resource": "eng" } },
        { "namespace": "group", "resource": "eng", "relation": "viewer", "subject": { "identity": "alice" } }
    ]"#;
    world.load_facts(facts).await?;
    assert!(check(&world, "file:stray.md#viewer", "alice").await?);
    // `group` drops `viewer`, keeping `member`, which `folder` names.
    world.undeclare("group", "viewer").await?;
    assert!(!check(&world, "file:stray.md#viewer", "alice").await?);
    Ok(())
}

#[tokio::test]
async fn a_parent_of_an_undeclared_namespace_is_empty() -> TestResult {
    let world = world().await?;
    // `ghost` declares `viewer` when the parent fact is written, then is
    // retired, so no version declares anything.
    world
        .declare("ghost", "viewer", This, &["@identity"])
        .await?;
    let parents = ["folder", "folder#owner", "ghost", "@identity"];
    world.declare("file", "parent", This, &parents).await?;
    let fact = r#"[{ "namespace": "file", "resource": "haunted.md", "relation": "parent", "subject": { "namespace": "ghost", "resource": "attic" } }]"#;
    world.load_facts(fact).await?;
    retire(&world, "ghost").await?;
    assert!(!check(&world, "file:haunted.md#viewer", "alice").await?);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Read {
    Written,
    Subjectsets,
    Subjects,
    /// The version of the subjectset's namespace, for any resource and
    /// relation.
    Version,
}

/// The docs namespace and fact stores, failing the listed reads. With a seed,
/// the operands of every union and intersection and the subjects of every
/// read come back shuffled.
struct Probe<'a> {
    world: &'a World,
    failures: Vec<(Subjectset, Read)>,
    shuffle: Option<u64>,
    /// The namespace of each version read, in order.
    versions_read: Mutex<Vec<NamespaceId>>,
}

impl<'a> Probe<'a> {
    fn new(world: &'a World) -> Self {
        Self {
            world,
            failures: Vec::new(),
            shuffle: None,
            versions_read: Mutex::default(),
        }
    }

    /// Shuffles the subjects read under `set`, when the probe shuffles.
    fn permute<T>(&self, subjects: &mut [T], set: &Subjectset) {
        if let Some(seed) = self.shuffle {
            permute(subjects, &mut seed_for(seed, set));
        }
    }

    fn fail(&self, set: &Subjectset, read: Read) -> Result<(), StoreError> {
        if self
            .failures
            .iter()
            .any(|(failed, at)| failed == set && *at == read)
        {
            return Err(StoreError("injected".to_owned()));
        }
        Ok(())
    }
}

/// A seed for one read, mixed from the probe's seed and what is read, so
/// each read is permuted its own way.
fn seed_for(seed: u64, read: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    (seed, read).hash(&mut hasher);
    hasher.finish()
}

/// Shuffles `items` in place with a generator seeded by `seed`.
fn permute<T>(items: &mut [T], seed: &mut u64) {
    for i in (1..items.len()).rev() {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        items.swap(i, (*seed >> 33) as usize % (i + 1));
    }
}

/// `rewrite` with the operands of each union and intersection permuted by
/// `seed`. An exclusion's sides keep their places.
fn shuffled(rewrite: &Rewrite, seed: &mut u64) -> Result<Rewrite, StoreError> {
    let mut operands = |operands: &[Rewrite]| {
        let mut operands = operands
            .iter()
            .map(|op| shuffled(op, seed))
            .collect::<Result<Vec<_>, _>>()?;
        permute(&mut operands, seed);
        NonEmpty::new(operands)
            .ok_or_else(|| StoreError("a permutation lost its operands".to_owned()))
    };
    Ok(match rewrite {
        Union(ops) => Union(operands(ops)?),
        Intersection(ops) => Intersection(operands(ops)?),
        Exclusion(base, excluded) => Exclusion(
            Box::new(shuffled(base, seed)?),
            Box::new(shuffled(excluded, seed)?),
        ),
        leaf => leaf.clone(),
    })
}

impl NamespaceReader for Probe<'_> {
    async fn version(
        &self,
        namespace: NamespaceId,
        revision: Revision,
    ) -> Result<Option<Arc<Version>>, StoreError> {
        self.versions_read
            .lock()
            .map_err(|error| StoreError(error.to_string()))?
            .push(namespace);
        let failed = self
            .failures
            .iter()
            .any(|(set, read)| *read == Read::Version && set.resource.namespace == namespace);
        if failed {
            return Err(StoreError("injected".to_owned()));
        }
        let version = self.world.store().version(namespace, revision).await?;
        Ok(match (self.shuffle, version) {
            (Some(seed), Some(version)) => Some(reordered(&version, namespace, seed)?),
            (_, version) => version,
        })
    }
}

/// `version` with every rewrite [`shuffled`]. The copy is the first
/// version of a history of its own, at revision 0, so its epochs are 0 and
/// every fact under a relation it declares counts. That matches the
/// version only where every fact was written after its relation's epoch,
/// as in the worlds the shuffling probe reads.
fn reordered(
    version: &Version,
    namespace: NamespaceId,
    seed: u64,
) -> Result<Arc<Version>, StoreError> {
    let relations = version
        .namespace()
        .relations()
        .map(|(relation, rewrite)| {
            let mut seed = seed_for(seed, (namespace, *relation));
            let constraints = version.namespace().constraints(relation).to_vec();
            Ok((*relation, shuffled(rewrite, &mut seed)?, constraints))
        })
        .collect::<Result<_, StoreError>>()?;
    let namespace = Namespace::new(relations)
        .map_err(|problems| StoreError(format!("a reordered namespace: {problems:?}")))?;
    let declared: Vec<_> = namespace
        .relations()
        .map(|(relation, _)| *relation)
        .collect();
    let epochs = Epochs::following(None, declared, Revision(0));
    let version = Version::stored(namespace, Revision(0), epochs)
        .map_err(|error| StoreError(format!("a reordered version: {error:?}")))?;
    Ok(Arc::new(version))
}

impl FactReader for Probe<'_> {
    async fn head(&self) -> Result<Revision, StoreError> {
        self.world.store().head().await
    }

    async fn written(
        &self,
        set: &Subjectset,
        subject: &Subject,
        revision: Revision,
    ) -> Result<Option<Revision>, StoreError> {
        self.fail(set, Read::Written)?;
        self.world.store().written(set, subject, revision).await
    }

    async fn subjectsets(
        &self,
        set: &Subjectset,
        revision: Revision,
    ) -> Result<Vec<(Subjectset, Revision)>, StoreError> {
        self.fail(set, Read::Subjectsets)?;
        let mut nested = self.world.store().subjectsets(set, revision).await?;
        self.permute(&mut nested, set);
        Ok(nested)
    }

    async fn subjects(
        &self,
        set: &Subjectset,
        revision: Revision,
    ) -> Result<Vec<(Subject, Revision)>, StoreError> {
        self.fail(set, Read::Subjects)?;
        let mut subjects = self.world.store().subjects(set, revision).await?;
        self.permute(&mut subjects, set);
        Ok(subjects)
    }
}

/// An [`Closure`] over `checked` whose stores fail `read` of `failed`.
async fn failing<'a>(
    world: &'a World,
    store: &'a mut Option<Probe<'a>>,
    checked: &'a Subjectset,
    failed: &str,
    read: Read,
) -> TestResult<Closure<'a, Probe<'a>, Probe<'a>>> {
    let set = known(world, failed).await?;
    let store = store.insert(Probe {
        failures: vec![(set, read)],
        ..Probe::new(world)
    });
    Ok(Closure::new(store, store, checked, head(world).await?))
}

/// Checks `who` against `checked` with `read` of `failed` failing.
async fn check_failing(
    world: &World,
    checked: &str,
    who: &str,
    failed: &str,
    read: Read,
) -> TestResult<Result<bool, ClosureError>> {
    let who = identity(who)?;
    let checked = known(world, checked).await?;
    let mut store = None;
    let closure = failing(world, &mut store, &checked, failed, read).await?;
    agree(&closure, who).await
}

#[tokio::test]
async fn a_store_error_that_nothing_outweighs_fails_the_check() -> TestResult {
    let world = world().await?;
    let cases = [
        // Every viewer operand is false or failed.
        (
            "file:design.md#viewer",
            "alice",
            "file:design.md#parent",
            Read::Subjects,
        ),
        // The only path to alice fails.
        (
            "file:design.md#viewer",
            "alice",
            "group:eng#member",
            Read::Written,
        ),
        (
            "file:design.md#viewer",
            "alice",
            "folder:specs#viewer",
            Read::Version,
        ),
        // The base holds, and whether alice is banned is unknown.
        (
            "file:design.md#viewer",
            "alice",
            "file:design.md#banned",
            Read::Written,
        ),
        // alice is stored as an auditor, and whether she views is unknown.
        (
            "file:design.md#auditor",
            "alice",
            "group:eng#member",
            Read::Written,
        ),
    ];
    for (checked, who, failed, read) in cases {
        let result = check_failing(&world, checked, who, failed, read).await?;
        assert!(
            matches!(result, Err(ClosureError::Store(_))),
            "{checked} for {who} failing on {failed}: {result:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn an_operand_that_settles_the_check_outweighs_a_store_error() -> TestResult {
    let world = world().await?;
    let facts = r#"[
        { "namespace": "file", "resource": "twin.md", "relation": "parent", "subject": { "namespace": "folder", "resource": "specs" } },
        { "namespace": "file", "resource": "twin.md", "relation": "parent", "subject": { "namespace": "folder", "resource": "shared" } },
        { "namespace": "folder", "resource": "shared", "relation": "viewer", "subject": { "identity": "alice" } }
    ]"#;
    world.load_facts(facts).await?;
    let cases = [
        // A union's later operand holds: alice views through the parent.
        (
            "file:design.md#viewer",
            "alice",
            "file:design.md#viewer",
            Read::Written,
            true,
        ),
        (
            "file:design.md#viewer",
            "alice",
            "file:design.md#viewer",
            Read::Subjectsets,
            true,
        ),
        // A stored subjectset holds after the point lookup fails.
        (
            "file:design.md#viewer",
            "alice",
            "folder:root#viewer",
            Read::Written,
            true,
        ),
        // The second parent holds after the first fails.
        (
            "file:twin.md#viewer",
            "alice",
            "folder:specs#parent",
            Read::Subjects,
            true,
        ),
        // An intersection's later operand is false: erin is banned.
        (
            "file:design.md#auditor",
            "erin",
            "file:design.md#auditor",
            Read::Written,
            false,
        ),
        // The base fails, and bob is banned.
        (
            "file:design.md#viewer",
            "bob",
            "group:eng#member",
            Read::Written,
            false,
        ),
    ];
    for (checked, who, failed, read, expected) in cases {
        let result = check_failing(&world, checked, who, failed, read).await?;
        assert_eq!(
            result.ok(),
            Some(expected),
            "{checked} for {who} failing on {failed}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_store_error_anywhere_in_the_tree_fails_expand() -> TestResult {
    let world = world().await?;
    // The docs namespaces exclude only computed subjectsets, which expand
    // leaves as references without a read.
    let unowned = Exclusion(Box::new(Computed("owner")), Box::new(This));
    world
        .declare("file", "unowned", unowned, &["@identity"])
        .await?;
    let cases = [
        (
            "file:design.md#viewer",
            "file:design.md#viewer",
            Read::Subjects,
        ),
        (
            "file:design.md#viewer",
            "file:design.md#parent",
            Read::Subjects,
        ),
        (
            "file:design.md#unowned",
            "file:design.md#unowned",
            Read::Subjects,
        ),
        (
            "file:design.md#auditor",
            "file:design.md#auditor",
            Read::Subjects,
        ),
        (
            "file:design.md#viewer",
            "file:design.md#viewer",
            Read::Version,
        ),
    ];
    for (checked, failed, read) in cases {
        let checked_set = known(&world, checked).await?;
        let mut store = None;
        let closure = failing(&world, &mut store, &checked_set, failed, read).await?;
        assert!(
            matches!(closure.expand().await, Err(ClosureError::Store(_))),
            "{checked} failing on {failed}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn expand_of_an_undeclared_relation_is_none() -> TestResult {
    let world = world().await?;
    let viewer = known(&world, "group:eng#viewer").await?;
    let expansion = Closure::new(world.store(), world.store(), &viewer, head(&world).await?)
        .expand()
        .await?;
    assert_eq!(expansion, None);
    Ok(())
}

#[tokio::test]
async fn expand_keeps_an_intersection() -> TestResult {
    let world = world().await?;
    let auditor = known(&world, "file:design.md#auditor").await?;
    let expansion = Closure::new(world.store(), world.store(), &auditor, head(&world).await?)
        .expand()
        .await?;
    let alice = identity("alice")?;
    let dave = identity("dave")?;
    let viewer = known(&world, "file:design.md#viewer").await?;
    let expected = Expansion::Intersection(vec![
        Expansion::Subjects(vec![alice, dave]),
        Expansion::Reference(viewer),
    ]);
    assert_eq!(expansion, Some(expected));
    Ok(())
}

#[tokio::test]
async fn facts_written_after_the_revision_are_not_visible() -> TestResult {
    let world = world().await?;
    let before = head(&world).await?;
    let fact = r#"[{ "namespace": "file", "resource": "design.md", "relation": "viewer", "subject": { "identity": "zed" } }]"#;
    world.load_facts(fact).await?;
    assert!(!check_at(&world, "file:design.md#viewer", "zed", before).await?);
    assert!(check(&world, "file:design.md#viewer", "zed").await?);
    Ok(())
}

#[tokio::test]
async fn expand_leaves_referenced_subjectsets_as_leaves() -> TestResult {
    let world = world().await?;
    let set = |text| known(&world, text);
    let viewer = set("file:design.md#viewer").await?;
    let expansion = Closure::new(world.store(), world.store(), &viewer, head(&world).await?)
        .expand()
        .await?
        .ok_or("no expansion")?;
    let expected = Expansion::Exclusion(
        Box::new(Expansion::Union(vec![
            Expansion::Subjects(vec![]),
            Expansion::Reference(set("file:design.md#editor").await?),
            Expansion::Union(vec![Expansion::Reference(
                set("folder:specs#viewer").await?,
            )]),
        ])),
        Box::new(Expansion::Reference(set("file:design.md#banned").await?)),
    );
    assert_eq!(expansion, expected);
    Ok(())
}

#[tokio::test]
async fn expand_lists_direct_subjects_including_subjectsets() -> TestResult {
    let world = world().await?;
    let root_viewer = known(&world, "folder:root#viewer").await?;
    let expansion = Closure::new(
        world.store(),
        world.store(),
        &root_viewer,
        head(&world).await?,
    )
    .expand()
    .await?;
    let Some(Expansion::Exclusion(base, _)) = expansion else {
        return Err(format!("viewer is an exclusion, not {expansion:?}").into());
    };
    let Expansion::Union(operands) = *base else {
        return Err(format!("its base is a union, not {base:?}").into());
    };
    let eng = known(&world, "group:eng#member").await?;
    let erin = identity("erin")?;
    assert_eq!(
        operands.first(),
        Some(&Expansion::Subjects(vec![erin, Subject::Subjectset(eng)]))
    );
    Ok(())
}

const FILES: [&str; 2] = ["f0", "f1"];
const FOLDERS: [&str; 2] = ["d0", "d1"];
const GROUPS: [&str; 2] = ["g0", "g1"];
const PEOPLE: [&str; 3] = ["alice", "bob", "carol"];

/// Every subjectset of the random resources.
fn random_sets() -> Vec<String> {
    let mut sets = Vec::new();
    for file in FILES {
        for relation in ["owner", "parent", "editor", "viewer", "auditor", "banned"] {
            sets.push(format!("file:{file}#{relation}"));
        }
    }
    for folder in FOLDERS {
        for relation in ["owner", "parent", "viewer", "banned"] {
            sets.push(format!("folder:{folder}#{relation}"));
        }
    }
    for group in GROUPS {
        sets.push(format!("group:{group}#member"));
    }
    sets
}

/// Every fact a random world may hold, as fact JSON.
fn candidate_facts() -> Vec<String> {
    let people = PEOPLE.map(|who| format!(r#"{{ "identity": "{who}" }}"#));
    let groups = GROUPS.map(|group| {
        format!(r#"{{ "namespace": "group", "resource": "{group}", "relation": "member" }}"#)
    });
    let folders =
        FOLDERS.map(|folder| format!(r#"{{ "namespace": "folder", "resource": "{folder}" }}"#));
    let mut facts = Vec::new();
    let mut add = |namespace: &str, resource: &str, relation: &str, subjects: &[String]| {
        for subject in subjects {
            facts.push(format!(
                r#"{{ "namespace": "{namespace}", "resource": "{resource}", "relation": "{relation}", "subject": {subject} }}"#
            ));
        }
    };
    for file in FILES {
        for relation in ["owner", "viewer", "auditor", "banned"] {
            add("file", file, relation, &people);
        }
        add("file", file, "viewer", &groups);
        add("file", file, "parent", &folders);
    }
    for folder in FOLDERS {
        for relation in ["viewer", "banned"] {
            add("folder", folder, relation, &people);
            add("folder", folder, relation, &groups);
        }
        add("folder", folder, "parent", &folders);
    }
    for group in GROUPS {
        add("group", group, "member", &people);
        add("group", group, "member", &groups);
    }
    facts
}

/// Every read of a random subjectset that a probe may fail.
fn candidate_failures() -> Vec<(String, Read)> {
    let reads = [
        Read::Written,
        Read::Subjectsets,
        Read::Subjects,
        Read::Version,
    ];
    random_sets()
        .into_iter()
        .flat_map(|set| reads.map(|read| (set.clone(), read)))
        .collect()
}

/// The docs world plus `facts`.
async fn random_world(facts: &[String]) -> TestResult<World> {
    let world = world().await?;
    let facts = format!("[{}]", facts.join(","));
    world.load_facts(&facts).await?;
    Ok(world)
}

/// The verdict, `None` when the check fails.
async fn verdict(probe: &Probe<'_>, set: &Subjectset, who: &Subject) -> TestResult<Option<bool>> {
    let revision = head(probe.world).await?;
    Ok(
        agree(&Closure::new(probe, probe, set, revision), who.clone())
            .await?
            .ok(),
    )
}

async fn errors_follow_kleene_logic(
    facts: Vec<String>,
    failures: Vec<(String, Read)>,
    seed: u64,
) -> Result<(), TestCaseError> {
    let world = random_world(&facts).await.map_err(fail)?;
    let mut failed = Vec::new();
    for (set, read) in failures {
        failed.push((known(&world, &set).await.map_err(fail)?, read));
    }
    let plain = Probe::new(&world);
    let shuffled = Probe {
        shuffle: Some(seed),
        ..Probe::new(&world)
    };
    let failing = Probe {
        failures: failed.clone(),
        ..Probe::new(&world)
    };
    let both = Probe {
        failures: failed,
        shuffle: Some(seed),
        ..Probe::new(&world)
    };
    for name in random_sets() {
        let set = known(&world, &name).await.map_err(fail)?;
        for who in PEOPLE {
            let subject = identity(who).map_err(fail)?;
            let expected = verdict(&plain, &set, &subject).await.map_err(fail)?;
            prop_assert!(expected.is_some(), "{name} for {who}");
            let reordered = verdict(&shuffled, &set, &subject).await.map_err(fail)?;
            prop_assert_eq!(reordered, expected, "{} for {} shuffled", name, who);
            // An error makes a verdict unknown, never wrong.
            let failed = verdict(&failing, &set, &subject).await.map_err(fail)?;
            if failed.is_some() {
                prop_assert_eq!(failed, expected, "{} for {} failing", name, who);
            }
            let both = verdict(&both, &set, &subject).await.map_err(fail)?;
            prop_assert_eq!(both, failed, "{} for {} failing, shuffled", name, who);
        }
    }
    Ok(())
}

proptest! {
    /// With any facts, any failed reads and any operand order, a check
    /// either gives the verdict it gives with nothing failing or fails, and
    /// which one doesn't depend on the order.
    #[test]
    fn errors_follow_kleene_logic_in_any_order(
        facts in subsequence(candidate_facts(), 0..=20),
        failures in subsequence(candidate_failures(), 0..=4),
        seed in any::<u64>(),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(errors_follow_kleene_logic(facts, failures, seed))?;
    }
}

const TEAM_MEMBER: &str = r#"{ "namespace": "team", "resource": "a", "relation": "member" }"#;
const ALICE: &str = r#"{ "identity": "alice" }"#;
const MALLORY: &str = r#"{ "identity": "mallory" }"#;

/// Loads the one fact `set@subject`, `subject` written as fact JSON.
async fn store_fact(world: &World, set: &str, subject: &str) -> TestResult {
    let (resource, relation) = set.split_once('#').ok_or("no relation")?;
    let (namespace, id) = resource.split_once(':').ok_or("no namespace")?;
    let fact = format!(
        r#"[{{ "namespace": "{namespace}", "resource": "{id}", "relation": "{relation}", "subject": {subject} }}]"#
    );
    world.load_facts(&fact).await?;
    Ok(())
}

/// Retires `team`'s `member` and introduces a new relation of that name.
async fn replace_member(world: &World) -> TestResult {
    world.undeclare("team", "member").await?;
    world.declare("team", "member", This, &["@identity"]).await
}

/// `team:a#member` holds alice, and is stored as a viewer of `file:x`.
async fn teamed() -> TestResult<World> {
    let world = World::new();
    world
        .declare("team", "member", This, &["@identity"])
        .await?;
    let takes = ["@identity", "team#member"];
    world.declare("file", "viewer", This, &takes).await?;
    store_fact(&world, "team:a#member", ALICE).await?;
    store_fact(&world, "file:x#viewer", TEAM_MEMBER).await?;
    Ok(world)
}

/// Whether the subjectset `of` is in the closure of `set` at `revision`.
async fn holds_set(world: &World, set: &str, of: &str, revision: Revision) -> TestResult<bool> {
    let set = known(world, set).await?;
    let subject = Subject::Subjectset(known(world, of).await?);
    let closure = Closure::new(world.store(), world.store(), &set, revision);
    Ok(agree(&closure, subject).await??)
}

#[tokio::test]
async fn a_fact_pointing_at_a_retired_relation_stays_orphaned() -> TestResult {
    let world = teamed().await?;
    assert!(check(&world, "file:x#viewer", "alice").await?);
    world.undeclare("team", "member").await?;
    assert!(!check(&world, "file:x#viewer", "alice").await?);
    world
        .declare("team", "member", This, &["@identity"])
        .await?;
    assert!(!check(&world, "team:a#member", "alice").await?);
    store_fact(&world, "team:a#member", MALLORY).await?;
    assert!(check(&world, "team:a#member", "mallory").await?);
    assert!(!check(&world, "file:x#viewer", "mallory").await?);
    Ok(())
}

#[tokio::test]
async fn a_fact_pointing_into_a_retired_namespace_stays_orphaned() -> TestResult {
    let world = teamed().await?;
    retire(&world, "team").await?;
    assert!(!check(&world, "file:x#viewer", "alice").await?);
    world
        .declare("team", "member", This, &["@identity"])
        .await?;
    store_fact(&world, "team:a#member", MALLORY).await?;
    assert!(!check(&world, "file:x#viewer", "mallory").await?);
    Ok(())
}

#[tokio::test]
async fn a_fact_pointing_at_a_retired_relation_of_its_own_namespace_stays_orphaned() -> TestResult {
    let world = World::new();
    world
        .declare("team", "member", This, &["@identity"])
        .await?;
    world
        .declare("team", "viewer", This, &["team#member"])
        .await?;
    store_fact(&world, "team:x#viewer", TEAM_MEMBER).await?;
    world
        .declare("team", "viewer", This, &["@identity"])
        .await?;
    replace_member(&world).await?;
    world
        .declare("team", "viewer", This, &["team#member"])
        .await?;
    store_fact(&world, "team:a#member", MALLORY).await?;
    assert!(!check(&world, "team:x#viewer", "mallory").await?);
    Ok(())
}

#[tokio::test]
async fn a_subjectset_pointing_at_a_retired_relation_is_not_a_member() -> TestResult {
    let world = teamed().await?;
    let before = head(&world).await?;
    assert!(holds_set(&world, "file:x#viewer", "team:a#member", before).await?);
    replace_member(&world).await?;
    let after = head(&world).await?;
    assert!(!holds_set(&world, "file:x#viewer", "team:a#member", after).await?);
    assert!(holds_set(&world, "file:x#viewer", "team:a#member", before).await?);
    Ok(())
}

#[tokio::test]
async fn an_orphaned_fact_on_the_excluded_side_stops_subtracting() -> TestResult {
    let world = World::new();
    world
        .declare("team", "member", This, &["@identity"])
        .await?;
    world
        .declare("file", "banned", This, &["team#member"])
        .await?;
    let unbanned = Exclusion(Box::new(This), Box::new(Computed("banned")));
    world
        .declare("file", "viewer", unbanned, &["@identity"])
        .await?;
    store_fact(&world, "file:x#viewer", MALLORY).await?;
    store_fact(&world, "file:x#banned", TEAM_MEMBER).await?;
    store_fact(&world, "team:a#member", MALLORY).await?;
    assert!(!check(&world, "file:x#viewer", "mallory").await?);
    replace_member(&world).await?;
    store_fact(&world, "team:a#member", MALLORY).await?;
    assert!(check(&world, "file:x#viewer", "mallory").await?);
    Ok(())
}

/// `file:x#viewer` is the viewers of each of its parents, and takes
/// `subject` as one. `folder` declares `viewer` and `owner`.
async fn parented(subject: &str) -> TestResult<World> {
    let world = World::new();
    world
        .declare("folder", "viewer", This, &["@identity"])
        .await?;
    world
        .declare("folder", "owner", This, &["@identity"])
        .await?;
    let parents = ["folder", "folder#owner"];
    world.declare("file", "parent", This, &parents).await?;
    let inherited = Rewrite::FactTo {
        factset: "parent",
        computed: "viewer",
    };
    world.declare("file", "viewer", inherited, &[]).await?;
    store_fact(&world, "file:x#parent", subject).await?;
    Ok(world)
}

const SPECS_OWNER: &str = r#"{ "namespace": "folder", "resource": "specs", "relation": "owner" }"#;
const SPECS: &str = r#"{ "namespace": "folder", "resource": "specs" }"#;

#[tokio::test]
async fn a_factset_fact_pointing_at_a_retired_relation_is_not_followed() -> TestResult {
    let world = parented(SPECS_OWNER).await?;
    store_fact(&world, "folder:specs#viewer", MALLORY).await?;
    assert!(check(&world, "file:x#viewer", "mallory").await?);
    world.undeclare("folder", "owner").await?;
    world
        .declare("folder", "owner", This, &["@identity"])
        .await?;
    assert!(!check(&world, "file:x#viewer", "mallory").await?);
    Ok(())
}

/// A resource member refers to no relation.
#[tokio::test]
async fn a_resource_member_of_a_namespace_created_again_still_counts() -> TestResult {
    let world = parented(SPECS).await?;
    retire(&world, "folder").await?;
    world
        .declare("folder", "viewer", This, &["@identity"])
        .await?;
    store_fact(&world, "folder:specs#viewer", MALLORY).await?;
    assert!(check(&world, "file:x#viewer", "mallory").await?);
    Ok(())
}

#[tokio::test]
async fn an_orphaned_fact_written_again_counts_from_then_on() -> TestResult {
    let world = teamed().await?;
    let before = head(&world).await?;
    replace_member(&world).await?;
    store_fact(&world, "team:a#member", MALLORY).await?;
    let orphaned = head(&world).await?;
    store_fact(&world, "file:x#viewer", TEAM_MEMBER).await?;
    assert!(check(&world, "file:x#viewer", "mallory").await?);
    assert!(!check_at(&world, "file:x#viewer", "mallory", orphaned).await?);
    assert!(check_at(&world, "file:x#viewer", "alice", before).await?);
    Ok(())
}

#[tokio::test]
async fn a_failed_read_of_a_subject_s_namespace_is_unknown() -> TestResult {
    let world = teamed().await?;
    let case = async |who| {
        check_failing(&world, "file:x#viewer", who, "team:a#member", Read::Version).await
    };
    assert!(matches!(case("alice").await?, Err(ClosureError::Store(_))));
    // A direct fact outweighs it.
    store_fact(&world, "file:x#viewer", MALLORY).await?;
    assert!(case("mallory").await??);
    // The asked subjectset is stored there, and whether it counts is unknown.
    let checked = known(&world, "file:x#viewer").await?;
    let asked = Subject::Subjectset(known(&world, "team:a#member").await?);
    let mut store = None;
    let closure = failing(&world, &mut store, &checked, "team:a#member", Read::Version).await?;
    assert!(matches!(
        agree(&closure, asked).await?,
        Err(ClosureError::Store(_))
    ));
    Ok(())
}

/// A fact under a retired relation is orphaned whatever its subject's
/// namespace holds, so that namespace needn't be read.
#[tokio::test]
async fn a_failed_read_of_a_subject_s_namespace_leaves_an_orphaned_fact_orphaned() -> TestResult {
    let world = teamed().await?;
    let takes = ["@identity", "team#member"];
    world.undeclare("file", "viewer").await?;
    world.declare("file", "viewer", This, &takes).await?;
    let result = check_failing(
        &world,
        "file:x#viewer",
        "alice",
        "team:a#member",
        Read::Version,
    )
    .await?;
    assert!(!result?);
    Ok(())
}

#[tokio::test]
async fn a_parent_that_holds_outweighs_a_failed_read_of_another_s_namespace() -> TestResult {
    let world = parented(SPECS_OWNER).await?;
    world
        .declare("shelf", "viewer", This, &["@identity"])
        .await?;
    let parents = ["folder", "folder#owner", "shelf"];
    world.declare("file", "parent", This, &parents).await?;
    store_fact(
        &world,
        "file:x#parent",
        r#"{ "namespace": "shelf", "resource": "s" }"#,
    )
    .await?;
    store_fact(&world, "shelf:s#viewer", MALLORY).await?;
    let case = async |who| {
        check_failing(
            &world,
            "file:x#viewer",
            who,
            "folder:specs#owner",
            Read::Version,
        )
        .await
    };
    assert!(case("mallory").await??);
    assert!(matches!(case("alice").await?, Err(ClosureError::Store(_))));
    Ok(())
}

/// An orphaned fact isn't followed, so it can't pass the depth limit.
#[tokio::test]
async fn an_orphaned_fact_at_the_depth_limit_is_not_followed() -> TestResult {
    let world = World::new();
    world
        .declare("team", "member", This, &["@identity"])
        .await?;
    let takes = ["group#member", "team#member"];
    world.declare("group", "member", This, &takes).await?;
    for i in 1..MAX_DEPTH {
        let next =
            format!(r#"{{ "namespace": "group", "resource": "g{i}", "relation": "member" }}"#);
        store_fact(&world, &format!("group:g{}#member", i - 1), &next).await?;
    }
    let last = format!("group:g{}#member", MAX_DEPTH - 1);
    store_fact(&world, &last, TEAM_MEMBER).await?;
    let latest = head(&world).await?;
    let result = outcome_at(&world, "group:g0#member", "alice", latest).await?;
    assert!(matches!(result, Err(ClosureError::DepthExceeded(_))));
    replace_member(&world).await?;
    assert!(!check(&world, "group:g0#member", "alice").await?);
    Ok(())
}

async fn expanded(world: &World, set: &str) -> TestResult<Option<Expansion>> {
    let set = known(world, set).await?;
    let closure = Closure::new(world.store(), world.store(), &set, head(world).await?);
    Ok(closure.expand().await?)
}

#[tokio::test]
async fn expand_leaves_out_facts_pointing_at_a_retired_relation() -> TestResult {
    let world = teamed().await?;
    store_fact(&world, "file:x#viewer", MALLORY).await?;
    replace_member(&world).await?;
    assert_eq!(
        expanded(&world, "file:x#viewer").await?,
        Some(Expansion::Subjects(vec![identity("mallory")?]))
    );

    let world = parented(SPECS_OWNER).await?;
    world.undeclare("folder", "owner").await?;
    assert_eq!(
        expanded(&world, "file:x#viewer").await?,
        Some(Expansion::Union(vec![]))
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_read_of_a_subject_s_namespace_fails_expand() -> TestResult {
    let cases = [
        (teamed().await?, "team:a#member"),
        (parented(SPECS_OWNER).await?, "folder:specs#owner"),
    ];
    for (world, failed) in cases {
        let checked = known(&world, "file:x#viewer").await?;
        let mut store = None;
        let closure = failing(&world, &mut store, &checked, failed, Read::Version).await?;
        assert!(
            matches!(closure.expand().await, Err(ClosureError::Store(_))),
            "{failed}"
        );
    }
    Ok(())
}

/// The namespaces whose versions `run` reads over a probe of `world`.
async fn versions_read(
    world: &World,
    set: &str,
    run: impl AsyncFnOnce(Closure<'_, Probe<'_>, Probe<'_>>) -> TestResult,
) -> TestResult<Vec<NamespaceId>> {
    let set = known(world, set).await?;
    let probe = Probe::new(world);
    run(Closure::new(&probe, &probe, &set, head(world).await?)).await?;
    let read = probe.versions_read.lock().map_err(|_| "poisoned")?;
    Ok(read.clone())
}

#[tokio::test]
async fn a_namespace_already_read_is_not_read_again_to_judge_a_fact() -> TestResult {
    let world = teamed().await?;
    let second = r#"{ "namespace": "team", "resource": "b", "relation": "member" }"#;
    store_fact(&world, "file:x#viewer", second).await?;
    let file = NamespaceId(world.intern(Pool::Namespaces, "file").await?);
    let team = NamespaceId(world.intern(Pool::Namespaces, "team").await?);
    let member = Subject::Subjectset(known(&world, "team:a#member").await?);

    // The asked subjectset is stored there, so only it is judged.
    let direct = versions_read(&world, "file:x#viewer", async |closure| {
        assert!(closure.contains(&member).await?);
        Ok(())
    })
    .await?;
    assert_eq!(direct, [file, team]);

    // Each followed subjectset's namespace is read once, to judge its fact.
    let followed = versions_read(&world, "file:x#viewer", async |closure| {
        assert!(!closure.contains(&identity("mallory")?).await?);
        Ok(())
    })
    .await?;
    assert_eq!(followed, [file, team, team]);

    let expanded = versions_read(&world, "file:x#viewer", async |closure| {
        closure.expand().await?;
        Ok(())
    })
    .await?;
    assert_eq!(expanded, [file, team]);

    let world = parented(SPECS_OWNER).await?;
    let file = NamespaceId(world.intern(Pool::Namespaces, "file").await?);
    let folder = NamespaceId(world.intern(Pool::Namespaces, "folder").await?);
    let inherited = versions_read(&world, "file:x#viewer", async |closure| {
        assert!(!closure.contains(&identity("mallory")?).await?);
        Ok(())
    })
    .await?;
    assert_eq!(inherited, [file, folder]);
    Ok(())
}
