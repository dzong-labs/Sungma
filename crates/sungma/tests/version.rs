//! A namespace version gives each relation it declares an epoch, which the
//! relation keeps for as long as each next version declares it.

use std::collections::HashMap;

use sungma::{
    id::{NamespaceId, RelationId},
    namespace::{Constraint, Namespace},
    revision::Revision,
    rewrite::Rewrite::This,
    version::{Epochs, StoredVersionError, Version},
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const OWNER: RelationId = RelationId(0);
const BANNED: RelationId = RelationId(1);

fn listed<P: std::fmt::Debug>(problems: Vec<P>) -> String {
    format!("{problems:?}")
}

fn declaring(relations: &[RelationId]) -> TestResult<Namespace> {
    let constraints = vec![Constraint::Identity];
    let relations = relations
        .iter()
        .map(|&relation| (relation, This, constraints.clone()));
    Ok(Namespace::new(relations.collect()).map_err(listed)?)
}

#[test]
fn a_first_version_starts_every_epoch() {
    let epochs = Epochs::following(None, [OWNER, BANNED], Revision(10));
    assert_eq!(epochs.epoch(OWNER), Some(Revision(10)));
    assert_eq!(epochs.epoch(BANNED), Some(Revision(10)));
    assert!(epochs.declares(OWNER));
}

/// The sample in `docs/specs/one-timeline.md`, without its facts.
#[test]
fn a_relation_brought_back_gets_a_new_epoch() {
    let first = Epochs::following(None, [OWNER, BANNED], Revision(10));
    let dropped = Epochs::following(Some(&first), [OWNER], Revision(20));
    assert_eq!(dropped.epoch(OWNER), Some(Revision(10)));
    assert_eq!(dropped.epoch(BANNED), None);
    let back = Epochs::following(Some(&dropped), [OWNER, BANNED], Revision(30));
    assert_eq!(back.epoch(OWNER), Some(Revision(10)));
    assert_eq!(back.epoch(BANNED), Some(Revision(30)));
    // A version after a retirement follows none.
    let again = Epochs::following(None, [OWNER, BANNED], Revision(50));
    assert_eq!(again.epoch(OWNER), Some(Revision(50)));
    assert_eq!(again.epoch(BANNED), Some(Revision(50)));
}

#[test]
fn a_fact_counts_from_its_relation_s_epoch() {
    let epochs = Epochs::following(None, [OWNER], Revision(10));
    assert!(!epochs.counts(OWNER, Revision(9)));
    assert!(epochs.counts(OWNER, Revision(10)));
    assert!(epochs.counts(OWNER, Revision(11)));
    assert!(!epochs.counts(BANNED, Revision(11)));
    let mut all: Vec<_> = epochs.iter().collect();
    all.sort();
    assert_eq!(all, [(OWNER, Revision(10))]);
}

fn stored(
    relations: &[RelationId],
    epochs: &[(RelationId, u64)],
) -> TestResult<Result<Version, StoredVersionError>> {
    let epochs = epochs
        .iter()
        .map(|&(relation, epoch)| (relation, Revision(epoch)))
        .collect::<HashMap<_, _>>();
    Ok(Version::stored(
        declaring(relations)?,
        Revision(30),
        Epochs::new(epochs),
    ))
}

#[test]
fn a_stored_version_keeps_its_epochs() -> TestResult {
    let version = stored(&[OWNER, BANNED], &[(OWNER, 10), (BANNED, 30)])??;
    assert_eq!(version.revision(), Revision(30));
    assert_eq!(version.epoch(OWNER), Some(Revision(10)));
    assert_eq!(version.epoch(BANNED), Some(Revision(30)));
    assert!(version.declares(OWNER));
    assert!(!version.declares(RelationId(2)));
    assert!(version.counts(BANNED, Revision(30)));
    assert!(!version.counts(BANNED, Revision(29)));
    assert!(version.namespace().rewrite(&OWNER).is_some());
    Ok(())
}

#[test]
fn a_stored_version_needs_an_epoch_for_exactly_each_relation() -> TestResult {
    assert_eq!(
        stored(&[OWNER, BANNED], &[(OWNER, 10)])?
            .err()
            .ok_or("stored")?,
        StoredVersionError::NoEpoch(BANNED)
    );
    assert_eq!(
        stored(&[OWNER], &[(OWNER, 10), (BANNED, 10)])?
            .err()
            .ok_or("stored")?,
        StoredVersionError::Undeclared(BANNED)
    );
    assert_eq!(
        stored(&[OWNER], &[(OWNER, 31)])?.err().ok_or("stored")?,
        StoredVersionError::LaterEpoch(OWNER)
    );
    Ok(())
}

#[test]
fn constraints_admit_by_relation_and_ignore_order() -> TestResult {
    use sungma::{
        graph::{Resource, Subject},
        rewrite::Rewrite::Computed,
        version::Constraints,
    };
    let folder = NamespaceId(3);
    let namespace = Namespace::new(vec![
        (
            OWNER,
            This,
            vec![Constraint::Resource(folder), Constraint::Identity],
        ),
        (BANNED, Computed(OWNER), vec![]),
    ])
    .map_err(listed)?;
    let constraints = Constraints::of(&namespace);
    let alice = Subject::Identity("alice".parse()?);
    let root = Subject::ResourceMember(Resource {
        namespace: folder,
        id: "root".parse()?,
    });
    assert!(constraints.admits(OWNER, &alice));
    assert!(constraints.admits(OWNER, &root));
    assert!(!constraints.admits(BANNED, &alice));
    assert!(!constraints.admits(RelationId(9), &alice));
    let kept: Vec<_> = constraints.iter().collect();
    assert_eq!(
        kept,
        [(
            OWNER,
            &[Constraint::Identity, Constraint::Resource(folder)][..]
        )]
    );
    let reordered = Constraints::new(HashMap::from([(
        OWNER,
        vec![Constraint::Resource(folder), Constraint::Identity],
    )]));
    assert_eq!(reordered, constraints);
    Ok(())
}
