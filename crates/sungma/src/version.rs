//! Namespace versions, each with the epoch of every relation it declares.
//! See `docs/specs/one-timeline.md`.
//!
//! A writer gives a new version its [`Epochs`] with [`Epochs::following`],
//! and a reader builds the [`Version`] it reads back with
//! [`Version::stored`]. Whether a fact counts is [`counts`], for every
//! reader.

use std::{collections::HashMap, sync::Arc};

use thiserror::Error;

use crate::{
    graph::{Subject, Subjectset},
    id::{NamespaceId, RelationId},
    namespace::{Constraint, Namespace},
    revision::Revision,
};

/// The epoch of each relation a namespace version declares: the revision
/// it was last declared at.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Epochs(HashMap<RelationId, Revision>);

impl Epochs {
    pub fn new(epochs: HashMap<RelationId, Revision>) -> Self {
        Self(epochs)
    }

    /// `None` when the relation isn't declared.
    pub fn epoch(&self, relation: RelationId) -> Option<Revision> {
        self.0.get(&relation).copied()
    }

    pub fn declares(&self, relation: RelationId) -> bool {
        self.0.contains_key(&relation)
    }

    fn covers(&self, relation: RelationId, written: Revision) -> bool {
        self.epoch(relation).is_some_and(|epoch| written >= epoch)
    }

    /// The epochs of a version opening at `at` that declares `declared`,
    /// after `previous`, the epochs of the version before it, `None` when
    /// it's the first or follows a retirement. A relation `previous`
    /// declares keeps its epoch, and any other gets `at`.
    pub fn following(
        previous: Option<&Epochs>,
        declared: impl IntoIterator<Item = RelationId>,
        at: Revision,
    ) -> Self {
        Self(
            declared
                .into_iter()
                .map(|relation| {
                    let epoch = previous.and_then(|previous| previous.epoch(relation));
                    (relation, epoch.unwrap_or(at))
                })
                .collect(),
        )
    }

    /// Each declared relation and its epoch, in no order.
    pub fn iter(&self) -> impl Iterator<Item = (RelationId, Revision)> + '_ {
        self.0.iter().map(|(relation, epoch)| (*relation, *epoch))
    }
}

/// The constraints of each relation a namespace version declares that has
/// any, as a store keeps them beside its epochs, so a fact write can judge a
/// fact's subject without reading the version's document. Order carries no
/// meaning, so each relation's are kept sorted, and two sets of the same
/// constraints are equal.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Constraints(HashMap<RelationId, Vec<Constraint>>);

impl Constraints {
    pub fn new(constraints: HashMap<RelationId, Vec<Constraint>>) -> Self {
        Self(
            constraints
                .into_iter()
                .map(|(relation, mut constraints)| {
                    constraints.sort();
                    (relation, constraints)
                })
                .collect(),
        )
    }

    /// The constraints of each relation `namespace` declares that has any.
    pub fn of(namespace: &Namespace) -> Self {
        Self::new(
            namespace
                .relations()
                .map(|(relation, _)| (*relation, namespace.constraints(relation).to_vec()))
                .filter(|(_, constraints)| !constraints.is_empty())
                .collect(),
        )
    }

    /// Whether a fact under `relation` may bind `subject`: one of the
    /// relation's constraints admits it. A relation with none admits nothing.
    pub fn admits(&self, relation: RelationId, subject: &Subject) -> bool {
        self.0
            .get(&relation)
            .is_some_and(|constraints| constraints.iter().any(|c| c.admits(subject)))
    }

    /// Each relation with constraints and its constraints, in no order.
    pub fn iter(&self) -> impl Iterator<Item = (RelationId, &[Constraint])> + '_ {
        self.0
            .iter()
            .map(|(relation, constraints)| (*relation, constraints.as_slice()))
    }
}

/// A stored namespace version.
#[derive(Debug)]
pub struct Version {
    namespace: Arc<Namespace>,
    revision: Revision,
    /// Every relation the namespace declares has one.
    epochs: Epochs,
}

impl Version {
    /// A version a store wrote, read back with the epochs it stored.
    /// Refused unless every relation the namespace declares has an epoch,
    /// no other relation has one, and none is later than `revision`.
    pub fn stored(
        namespace: Namespace,
        revision: Revision,
        epochs: Epochs,
    ) -> Result<Self, StoredVersionError> {
        for (relation, _) in namespace.relations() {
            let epoch = epochs
                .epoch(*relation)
                .ok_or(StoredVersionError::NoEpoch(*relation))?;
            if epoch > revision {
                return Err(StoredVersionError::LaterEpoch(*relation));
            }
        }
        if let Some((relation, _)) = epochs
            .iter()
            .find(|(relation, _)| namespace.rewrite(relation).is_none())
        {
            return Err(StoredVersionError::Undeclared(relation));
        }
        Ok(Self {
            namespace: Arc::new(namespace),
            revision,
            epochs,
        })
    }

    pub fn namespace(&self) -> &Arc<Namespace> {
        &self.namespace
    }

    /// Where this version's span opens.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// `None` when this version doesn't declare the relation.
    pub fn epoch(&self, relation: RelationId) -> Option<Revision> {
        self.epochs.epoch(relation)
    }

    pub fn declares(&self, relation: RelationId) -> bool {
        self.epochs.declares(relation)
    }

    pub fn epochs(&self) -> &Epochs {
        &self.epochs
    }
}

/// Whether the fact binding `subject` to `set`, its span opened at
/// `written`, counts: every relation it refers to, the one it's stored
/// under and a subjectset subject's, is declared with an epoch at or before
/// `written`.
///
/// `epochs` gives a namespace's epochs at the revision judged, `None` when
/// it has no version then. It's asked only for what the answer still
/// depends on, and its first error is returned.
pub fn counts<'a, E>(
    set: &Subjectset,
    subject: &Subject,
    written: Revision,
    mut epochs: impl FnMut(NamespaceId) -> Result<Option<&'a Epochs>, E>,
) -> Result<bool, E> {
    let mut covered = |set: &Subjectset| {
        let epochs = epochs(set.resource.namespace)?;
        Ok(epochs.is_some_and(|epochs| epochs.covers(set.relation, written)))
    };
    Ok(covered(set)?
        && match subject {
            Subject::Subjectset(subject) => covered(subject)?,
            Subject::Identity(_) | Subject::ResourceMember(_) => true,
        })
}

/// Why [`Version::stored`] refused what a store read back.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum StoredVersionError {
    #[error("relation {0:?} is declared but has no epoch")]
    NoEpoch(RelationId),
    #[error("relation {0:?} has an epoch but isn't declared")]
    Undeclared(RelationId),
    #[error("relation {0:?} has an epoch later than its version")]
    LaterEpoch(RelationId),
}
