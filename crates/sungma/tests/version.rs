//! A namespace version gives each relation it declares an epoch, which the
//! relation keeps for as long as each next version declares it.

use std::collections::HashMap;

use sungma::{
    graph::{Resource, Subject, Subjectset},
    id::{NamespaceId, RelationId},
    namespace::{Constraint, Namespace},
    revision::Revision,
    rewrite::Rewrite::This,
    version::{Epochs, StoredVersionError, Version, counts},
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const OWNER: RelationId = RelationId(0);
const BANNED: RelationId = RelationId(1);

fn declaring(relations: &[RelationId]) -> TestResult<Namespace> {
    let constraints = vec![Constraint::Identity];
    let relations = relations
        .iter()
        .map(|&relation| (relation, This, constraints.clone()));
    Ok(Namespace::new(relations.collect())?)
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

const FILE: NamespaceId = NamespaceId(0);
const TEAM: NamespaceId = NamespaceId(1);
const GONE: NamespaceId = NamespaceId(2);

fn resource(namespace: NamespaceId) -> TestResult<Resource> {
    Ok(Resource {
        namespace,
        id: "a".parse()?,
    })
}

fn set(namespace: NamespaceId, relation: RelationId) -> TestResult<Subjectset> {
    Ok(Subjectset {
        resource: resource(namespace)?,
        relation,
    })
}

#[test]
fn a_fact_counts_from_its_relation_s_epoch() -> TestResult {
    let epochs = Epochs::following(None, [OWNER], Revision(10));
    let alice = Subject::Identity("alice".parse()?);
    let judged = |relation, written| -> TestResult<bool> {
        let set = set(FILE, relation)?;
        Ok(counts(&set, &alice, Revision(written), |_| {
            Ok::<_, String>(Some(&epochs))
        })?)
    };
    assert!(!judged(OWNER, 9)?);
    assert!(judged(OWNER, 10)?);
    assert!(judged(OWNER, 11)?);
    assert!(!judged(BANNED, 11)?);
    let mut all: Vec<_> = epochs.iter().collect();
    all.sort();
    assert_eq!(all, [(OWNER, Revision(10))]);
    Ok(())
}

#[test]
fn a_fact_counts_only_from_the_epoch_of_each_relation_it_refers_to() -> TestResult {
    let file = Epochs::following(None, [OWNER], Revision(10));
    let team = Epochs::following(None, [OWNER], Revision(20));
    let under = set(FILE, OWNER)?;
    let judged = |subject: &Subject, written| {
        counts(&under, subject, Revision(written), |namespace| {
            Ok::<_, String>(match namespace {
                FILE => Some(&file),
                TEAM => Some(&team),
                _ => None,
            })
        })
    };
    let members = Subject::Subjectset(set(TEAM, OWNER)?);
    assert!(!judged(&members, 19)?);
    assert!(judged(&members, 20)?);
    assert!(!judged(&Subject::Subjectset(set(TEAM, BANNED)?), 20)?);
    assert!(!judged(&Subject::Subjectset(set(GONE, OWNER)?), 20)?);
    // A resource member refers to no relation.
    assert!(judged(&Subject::ResourceMember(resource(GONE)?), 10)?);
    Ok(())
}

#[test]
fn a_subject_s_namespace_is_asked_for_only_when_the_fact_s_own_relation_counts() -> TestResult {
    let file = Epochs::following(None, [OWNER], Revision(10));
    let under = set(FILE, OWNER)?;
    let members = Subject::Subjectset(set(TEAM, OWNER)?);
    let judged = |written| {
        counts(&under, &members, Revision(written), |namespace| {
            if namespace == FILE {
                Ok(Some(&file))
            } else {
                Err(namespace)
            }
        })
    };
    assert_eq!(judged(9), Ok(false));
    assert_eq!(judged(10), Err(TEAM));
    Ok(())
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
    assert_eq!(version.epochs().epoch(BANNED), Some(Revision(30)));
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
    use sungma::{rewrite::Rewrite::Computed, version::Constraints};
    let folder = NamespaceId(3);
    let namespace = Namespace::new(vec![
        (
            OWNER,
            This,
            vec![Constraint::Resource(folder), Constraint::Identity],
        ),
        (BANNED, Computed(OWNER), vec![]),
    ])?;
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
