//! A namespace version gives each relation it declares an epoch, which the
//! relation keeps for as long as each next version declares it.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use std::collections::HashMap;

use sungma::{
    id::{NamespaceId, RelationId},
    namespace::{Constraint, Namespace},
    revision::Revision,
    rewrite::Rewrite::This,
    version::{Epochs, StoredVersionError, Version},
};

const OWNER: RelationId = RelationId(0);
const BANNED: RelationId = RelationId(1);

fn declaring(relations: &[RelationId]) -> Namespace {
    let constraints = vec![Constraint::Identity];
    let relations = relations
        .iter()
        .map(|&relation| (relation, This, constraints.clone()));
    Namespace::new(relations.collect()).unwrap()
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
) -> Result<Version, StoredVersionError> {
    let epochs = epochs
        .iter()
        .map(|&(relation, epoch)| (relation, Revision(epoch)))
        .collect::<HashMap<_, _>>();
    Version::stored(declaring(relations), Revision(30), Epochs::new(epochs))
}

#[test]
fn a_stored_version_keeps_its_epochs() {
    let version = stored(&[OWNER, BANNED], &[(OWNER, 10), (BANNED, 30)]).unwrap();
    assert_eq!(version.revision(), Revision(30));
    assert_eq!(version.epoch(OWNER), Some(Revision(10)));
    assert_eq!(version.epoch(BANNED), Some(Revision(30)));
    assert!(version.declares(OWNER));
    assert!(!version.declares(RelationId(2)));
    assert!(version.counts(BANNED, Revision(30)));
    assert!(!version.counts(BANNED, Revision(29)));
    assert!(version.namespace().rewrite(&OWNER).is_some());
}

#[test]
fn a_stored_version_needs_an_epoch_for_exactly_each_relation() {
    assert_eq!(
        stored(&[OWNER, BANNED], &[(OWNER, 10)]).unwrap_err(),
        StoredVersionError::NoEpoch(BANNED)
    );
    assert_eq!(
        stored(&[OWNER], &[(OWNER, 10), (BANNED, 10)]).unwrap_err(),
        StoredVersionError::Undeclared(BANNED)
    );
    assert_eq!(
        stored(&[OWNER], &[(OWNER, 31)]).unwrap_err(),
        StoredVersionError::LaterEpoch(OWNER)
    );
}

#[test]
fn constraints_admit_by_relation_and_ignore_order() {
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
    .unwrap();
    let constraints = Constraints::of(&namespace);
    let alice = Subject::Identity("alice".parse().unwrap());
    let root = Subject::ResourceMember(Resource {
        namespace: folder,
        id: "root".parse().unwrap(),
    });
    assert!(constraints.admits(OWNER, &alice));
    assert!(constraints.admits(OWNER, &root));
    assert!(!constraints.admits(BANNED, &alice));
    assert!(!constraints.admits(RelationId(9), &alice));
    let listed: Vec<_> = constraints.iter().collect();
    assert_eq!(
        listed,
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
}
