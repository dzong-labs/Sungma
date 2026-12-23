//! A decision: one membership judged at one revision, carrying what a
//! replay needs to judge it again.

use sungma::{
    graph::{Fact, Subject, Subjectset},
    non_empty::NonEmpty,
    revision::Revision,
};

/// A version of the evaluation rules. Bumped whenever a change could make
/// the same facts and namespaces at the same revision decide differently.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Semantics(pub u32);

/// The evaluation rules this build decides by.
pub const SEMANTICS: Semantics = Semantics(1);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// `grounds` are the stored facts that establish the membership, in
    /// evaluation order. Rewrite steps that read no fact leave no ground,
    /// but every membership rests on at least one fact.
    Member { grounds: NonEmpty<Fact> },
    /// No derivation exists, so there is nothing to cite.
    NotMember,
}

impl Outcome {
    pub fn is_member(&self) -> bool {
        matches!(self, Outcome::Member { .. })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Decision {
    pub subjectset: Subjectset,
    pub subject: Subject,
    pub revision: Revision,
    pub semantics: Semantics,
    pub outcome: Outcome,
}
