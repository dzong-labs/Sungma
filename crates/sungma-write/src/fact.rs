//! The rules every [`FactWriter`](crate::store::FactWriter) applies to an
//! insert, kept here so each store applies the same ones. See
//! `docs/specs/one-timeline.md`.

use std::convert::Infallible;

use sungma::{
    graph::{Fact, Subject, Subjectset},
    id::NamespaceId,
    revision::Revision,
    version::{self, Constraints, Epochs},
};

use crate::store::{FactWrite, FactWriteError};

/// Refuses the first insert in `writes` whose relation, or whose
/// subjectset subject's relation, the latest version doesn't declare, or
/// whose subject none of its relation's constraints admits. `latest` gives
/// the epochs and constraints of a namespace's latest version, `None` when
/// it has none.
pub fn check_inserts<'v>(
    writes: &[FactWrite],
    latest: impl Fn(NamespaceId) -> Option<(&'v Epochs, &'v Constraints)>,
) -> Result<(), FactWriteError> {
    let declares = |set: &Subjectset| {
        latest(set.resource.namespace).is_some_and(|(epochs, _)| epochs.declares(set.relation))
    };
    let admits = |fact: &Fact| {
        let set = &fact.subjectset;
        latest(set.resource.namespace)
            .is_some_and(|(_, constraints)| constraints.admits(set.relation, &fact.subject))
    };
    for write in writes {
        let FactWrite::Insert(fact) = write else {
            continue;
        };
        let subject = match &fact.subject {
            Subject::Subjectset(subject) => declares(subject),
            Subject::Identity(_) | Subject::ResourceMember(_) => true,
        };
        if !(declares(&fact.subjectset) && subject) {
            return Err(FactWriteError::Undeclared(fact.clone()));
        }
        if !admits(fact) {
            return Err(FactWriteError::Unsatisfied(fact.clone()));
        }
    }
    Ok(())
}

/// Whether inserting `fact` opens a new span. `open` is the revision that
/// wrote the fact's open span, `None` when it has none, and `latest` gives
/// the epochs of a namespace's latest version. An open span that doesn't
/// count, by [`version::counts`], closes and a new one opens.
pub fn opens_span<'v>(
    fact: &Fact,
    open: Option<Revision>,
    latest: impl Fn(NamespaceId) -> Option<&'v Epochs>,
) -> bool {
    open.is_none_or(|written| {
        let Ok(counts) = version::counts(&fact.subjectset, &fact.subject, written, |namespace| {
            Ok::<_, Infallible>(latest(namespace))
        });
        !counts
    })
}
