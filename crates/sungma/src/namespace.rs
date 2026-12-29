//! A namespace: the declared relations of one kind of resource, their
//! rewrites, and their constraints.
//!
//! A namespace checks itself whole when it is built, so every [`Namespace`] is
//! valid and a stored one always evaluates. [`Namespace::new`] refuses, with
//! every problem it finds:
//!
//! - a relation declared twice;
//! - a rewrite tree deeper than the depth limit, [`DEFAULT_REWRITE_DEPTH`]
//!   unless [`Namespace::with_depth`] gives another;
//! - a computed subjectset or factset naming a relation the namespace doesn't
//!   declare;
//! - a relation that reads `this` without constraints, or one with
//!   constraints that doesn't read `this`;
//! - a constraint declared twice on one relation;
//! - a cycle of computed subjectsets, such as `viewer: editor` with
//!   `editor: viewer`, or `viewer: this ! viewer`. Relations that reach
//!   each other, a strongly connected component, are one problem however
//!   many cycles they form.
//!
//! A computed cycle comes back to its relation without reading a fact, so it
//! can never establish a membership. A cycle through a fact-to-subjectset
//! reads a fact at each step, as with folders inside folders, and is left
//! to evaluation.
//!
//! A namespace doesn't know its own name or the other namespaces, so the
//! checks that reach past it, a constraint `namespace#relation` and the
//! relation a fact-to-subjectset follows, are made by
//! [`Namespace::references`], against whatever namespaces the caller knows,
//! or by [`Namespace::own_references`] for those back to itself.
//!
//! Every name a [`NamespaceError`] carries is [`quote`]d.

use std::{
    cell::LazyCell,
    collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
    fmt::{self, Display},
    hash::Hash,
    sync::Arc,
};

use thiserror::Error;

use crate::{
    graph::Subject,
    id::{NamespaceId, RelationId},
    name::quote,
    problems::Problems,
    rewrite::Rewrite,
};

/// How deeply rewrite operators may nest unless a caller says otherwise. A
/// leaf is one level.
pub const DEFAULT_REWRITE_DEPTH: usize = 100;

/// The identity constraint as it's written. A name can't start with `@`, so
/// it can never be a namespace.
pub const IDENTITY: &str = "@identity";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NamespaceError {
    /// A rewrite tree deeper than the limit it carries.
    #[error("a rewrite tree deeper than {0} levels is refused")]
    TooDeep(usize),
    #[error("relation '{0}' is declared more than once")]
    DuplicateRelation(String),
    #[error("relation '{relation}' references '{target}', which the namespace doesn't declare")]
    DanglingReference { relation: String, target: String },
    /// A path from a relation back to itself, naming every relation on
    /// the way.
    #[error("rewrite cycle: {}", .path.join(" -> "))]
    RewriteCycle { path: Vec<String> },
    #[error("relation '{0}' reads 'this' and declares no constraints")]
    Unconstrained(String),
    #[error("relation '{0}' declares constraints and doesn't read 'this'")]
    ConstrainedComputed(String),
    #[error("relation '{relation}' declares constraint '{constraint}' more than once")]
    DuplicateConstraint {
        relation: String,
        constraint: String,
    },
    /// A constraint `namespace#relation` whose namespace doesn't declare
    /// the relation.
    #[error(
        "relation '{relation}' has constraint '{constraint}', whose namespace doesn't declare its relation"
    )]
    UndeclaredConstraint {
        relation: String,
        constraint: String,
    },
    /// A fact-to-subjectset whose factset's constraints name a namespace
    /// that doesn't declare the relation it follows.
    #[error(
        "relation '{relation}' follows '{followed}', which namespace '{namespace}' doesn't declare"
    )]
    UndeclaredFollowed {
        relation: String,
        namespace: String,
        followed: String,
    },
    #[error("more than {0} problems, the rest not listed")]
    TooManyProblems(usize),
}

/// A problem with a namespace, at the position of the relation it was found
/// at, counting from 0 in declaration order.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("{error}")]
pub struct Problem {
    pub at: usize,
    pub error: NamespaceError,
}

/// A kind of subject a relation's facts may bind. Generic over how
/// namespaces and relations are named, as [`Namespace`] is.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Constraint<N = NamespaceId, R = RelationId> {
    /// `@identity`: an identity.
    Identity,
    /// `namespace`: a resource member of the namespace, `namespace:id`.
    Resource(N),
    /// `namespace#relation`: a subjectset of the namespace's relation.
    Subjectset(N, R),
}

impl<N, R> Constraint<N, R> {
    /// The namespace the constraint names, `None` for an identity.
    pub fn namespace(&self) -> Option<&N> {
        match self {
            Constraint::Identity => None,
            Constraint::Resource(namespace) | Constraint::Subjectset(namespace, _) => {
                Some(namespace)
            }
        }
    }

    /// The constraint with its names passed through `namespace` and
    /// `relation`, stopping at the first error.
    pub fn try_map<M, S, E>(
        &self,
        namespace: &mut impl FnMut(&N) -> Result<M, E>,
        relation: &mut impl FnMut(&R) -> Result<S, E>,
    ) -> Result<Constraint<M, S>, E> {
        Ok(match self {
            Constraint::Identity => Constraint::Identity,
            Constraint::Resource(name) => Constraint::Resource(namespace(name)?),
            Constraint::Subjectset(name, set) => {
                Constraint::Subjectset(namespace(name)?, relation(set)?)
            }
        })
    }
}

impl Constraint {
    /// Whether a fact may bind `subject` under this constraint.
    pub fn admits(&self, subject: &Subject) -> bool {
        match (self, subject) {
            (Constraint::Identity, Subject::Identity(_)) => true,
            (Constraint::Resource(namespace), Subject::ResourceMember(resource)) => {
                resource.namespace == *namespace
            }
            (Constraint::Subjectset(namespace, relation), Subject::Subjectset(set)) => {
                set.resource.namespace == *namespace && set.relation == *relation
            }
            _ => false,
        }
    }
}

/// As a document writes it: `@identity`, `namespace` or
/// `namespace#relation`.
impl<N: Display, R: Display> Display for Constraint<N, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Constraint::Identity => f.write_str(IDENTITY),
            Constraint::Resource(namespace) => namespace.fmt(f),
            Constraint::Subjectset(namespace, relation) => write!(f, "{namespace}#{relation}"),
        }
    }
}

/// One relation as it's declared: its name, its rewrite, and its
/// constraints, empty for a computed relation.
pub type Declared<R, N> = (R, Rewrite<R>, Vec<Constraint<N, R>>);

/// A relation as a namespace holds it.
#[derive(Debug)]
struct Relation<R, N> {
    name: R,
    rewrite: Arc<Rewrite<R>>,
    constraints: Vec<Constraint<N, R>>,
}

/// A valid namespace. Generic over how relations and namespaces are named:
/// storage holds interned [`RelationId`]s and [`NamespaceId`]s, and a
/// namespace document names them.
///
/// A namespace may declare no relations. Its resources are then only ever
/// subjects, `namespace:id`, of facts in other namespaces, as a `user` type
/// is in other ReBAC models.
#[derive(Debug)]
pub struct Namespace<R = RelationId, N = NamespaceId> {
    /// In declaration order.
    relations: Vec<Relation<R, N>>,
    index: HashMap<R, usize>,
}

impl<R, N> Namespace<R, N>
where
    R: Eq + Hash + Clone + Display,
    N: Eq + Hash + Clone + Display,
{
    /// The relations, or every problem with them, in declaration order.
    ///
    /// Linear in the namespace's size, its relations, the nodes of their
    /// rewrites and their constraints, with hashing taken as constant: each
    /// relation is indexed once and each rewrite walked once, the cycle
    /// search visits each relation and each computed edge once, and a
    /// cycle's shortest path is searched only within its own component.
    /// Sorting the problems found adds `p log p` for `p` problems.
    pub fn new(relations: Vec<Declared<R, N>>) -> Result<Self, Problems<Problem>> {
        Self::with_depth(relations, DEFAULT_REWRITE_DEPTH)
    }

    /// Like [`Namespace::new`], with rewrites nesting at most `depth`
    /// levels.
    pub fn with_depth(
        relations: Vec<Declared<R, N>>,
        depth: usize,
    ) -> Result<Self, Problems<Problem>> {
        // Each relation at its first declaration; a later one is a problem.
        let mut index = HashMap::new();
        for (at, (relation, ..)) in relations.iter().enumerate() {
            index.entry(relation.clone()).or_insert(at);
        }
        let problems = problems(&relations, &index, depth);
        if !problems.is_empty() {
            return Err(Problems(problems));
        }
        let relations = relations
            .into_iter()
            .map(|(name, rewrite, constraints)| Relation {
                name,
                rewrite: Arc::new(rewrite),
                constraints,
            })
            .collect();
        Ok(Self { relations, index })
    }

    /// Refuses a relation named twice.
    fn indexed(relations: Vec<Relation<R, N>>) -> Result<Self, NamespaceError> {
        let mut index = HashMap::new();
        for (at, relation) in relations.iter().enumerate() {
            if index.insert(relation.name.clone(), at).is_some() {
                let name = quote(&relation.name.to_string());
                return Err(NamespaceError::DuplicateRelation(name));
            }
        }
        Ok(Self { relations, index })
    }

    /// `None` when the namespace doesn't declare the relation.
    #[expect(
        clippy::indexing_slicing,
        reason = "index holds each relation's position in relations"
    )]
    pub fn rewrite(&self, relation: &R) -> Option<&Arc<Rewrite<R>>> {
        self.index
            .get(relation)
            .map(|&at| &self.relations[at].rewrite)
    }

    /// The relation's constraints, in declaration order: empty when it's
    /// computed or the namespace doesn't declare it.
    #[expect(
        clippy::indexing_slicing,
        reason = "index holds each relation's position in relations"
    )]
    pub fn constraints(&self, relation: &R) -> &[Constraint<N, R>] {
        self.index
            .get(relation)
            .map_or(&[], |&at| &self.relations[at].constraints)
    }

    /// Every declared relation and its rewrite, in declaration order.
    pub fn relations(&self) -> impl Iterator<Item = (&R, &Rewrite<R>)> {
        self.relations
            .iter()
            .map(|relation| (&relation.name, &*relation.rewrite))
    }

    /// Every relation the namespace names, declared, referenced from a
    /// rewrite or named by a constraint, each once, in the order first met.
    pub fn names(&self) -> Vec<&R> {
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        let mut name = |relation| {
            if seen.insert(relation) {
                names.push(relation);
            }
        };
        for relation in &self.relations {
            name(&relation.name);
            relation.rewrite.visit(&mut name);
            for constraint in &relation.constraints {
                if let Constraint::Subjectset(_, set) = constraint {
                    name(set);
                }
            }
        }
        names
    }

    /// Every namespace the constraints name, each once, in the order first
    /// met.
    pub fn namespaces(&self) -> Vec<&N> {
        let mut seen = HashSet::new();
        self.relations
            .iter()
            .flat_map(|relation| &relation.constraints)
            .filter_map(Constraint::namespace)
            .filter(|namespace| seen.insert(*namespace))
            .collect()
    }

    /// Every namespace whose relations [`references`](Self::references)
    /// asks about, each once, in the order first met: the namespace of each
    /// constraint `namespace#relation`, and each namespace a
    /// fact-to-subjectset's factset takes. A namespace named only by a
    /// plain resource constraint, which nothing judges, isn't one.
    pub fn judged(&self) -> Vec<&N> {
        let mut seen = HashSet::new();
        let mut factsets = HashSet::new();
        let mut judged = Vec::new();
        let mut judge = |namespace| {
            if seen.insert(namespace) {
                judged.push(namespace);
            }
        };
        for relation in &self.relations {
            for constraint in &relation.constraints {
                if let Constraint::Subjectset(namespace, _) = constraint {
                    judge(namespace);
                }
            }
            for (factset, _) in relation.rewrite.fact_tos() {
                if !factsets.insert(factset) {
                    continue;
                }
                let constraints = self.constraints(factset).iter();
                constraints
                    .filter_map(Constraint::namespace)
                    .for_each(&mut judge);
            }
        }
        judged
    }

    /// The same namespace with every relation renamed by `relation` and
    /// every namespace by `namespace`, as when its names are interned.
    /// Renaming doesn't change any rewrite's shape, so a one-to-one rename
    /// keeps the namespace valid. A rename that gives two relations one
    /// name is refused.
    ///
    /// Each rename is called once for each distinct name, and every
    /// reference to a name gets the same result, so a rename that would
    /// answer differently on a second call can't leave a reference
    /// dangling.
    pub fn map<S, M>(
        &self,
        mut relation: impl FnMut(&R) -> S,
        mut namespace: impl FnMut(&N) -> M,
    ) -> Result<Namespace<S, M>, NamespaceError>
    where
        S: Eq + Hash + Clone + Display,
        M: Eq + Hash + Clone + Display,
    {
        self.try_map(
            |name| Ok(relation(name)),
            |name| Ok::<_, NamespaceError>(namespace(name)),
        )
    }

    /// Like [`Namespace::map`], with renames that can fail, as interning
    /// can. The first error stops the rename and is returned.
    pub fn try_map<S, M, E>(
        &self,
        relation: impl FnMut(&R) -> Result<S, E>,
        namespace: impl FnMut(&N) -> Result<M, E>,
    ) -> Result<Namespace<S, M>, E>
    where
        S: Eq + Hash + Clone + Display,
        M: Eq + Hash + Clone + Display,
        E: From<NamespaceError>,
    {
        let mut relation = once(relation);
        let mut namespace = once(namespace);
        let relations = self
            .relations
            .iter()
            .map(|declared| {
                let name = relation(&declared.name)?;
                let rewrite = (*declared.rewrite)
                    .clone()
                    .try_map(&mut |reference| relation(&reference))?;
                let constraints = declared
                    .constraints
                    .iter()
                    .map(|constraint| constraint.try_map(&mut namespace, &mut relation))
                    .collect::<Result<_, E>>()?;
                Ok(Relation {
                    name,
                    rewrite: Arc::new(rewrite),
                    constraints,
                })
            })
            .collect::<Result<_, E>>()?;
        Ok(Namespace::indexed(relations)?)
    }

    /// Every problem with the references that reach past this namespace,
    /// whose name is `own`, in declaration order:
    ///
    /// - a constraint `namespace#relation` whose namespace doesn't declare
    ///   the relation;
    /// - a fact-to-subjectset whose factset's constraints name a namespace
    ///   that doesn't declare the relation it follows, each such namespace
    ///   and relation once for each relation.
    ///
    /// This namespace answers for references to itself. `declares` answers
    /// for every other: whether namespace `N` declares relation `R`, or
    /// `None` when the caller doesn't know that namespace and leaves the
    /// reference to be checked elsewhere. The search stops at `most`
    /// problems, since there can be one for each constraint times each
    /// relation followed.
    pub fn references(
        &self,
        own: &N,
        declares: impl Fn(&N, &R) -> Option<bool>,
        most: usize,
    ) -> Vec<Problem> {
        self.references_to(own, declares, |_| true, most)
    }

    /// What [`references`](Self::references) reports when the caller knows
    /// no other namespace, in time linear in the namespace's size.
    pub fn own_references(&self, own: &N) -> Vec<Problem> {
        self.references_to(own, |_, _| None, |namespace| namespace == own, usize::MAX)
    }

    /// [`references`](Self::references), following fact-to-subjectsets only
    /// into the namespaces `followed_into` keeps.
    fn references_to(
        &self,
        own: &N,
        declares: impl Fn(&N, &R) -> Option<bool>,
        followed_into: impl Fn(&N) -> bool,
        most: usize,
    ) -> Vec<Problem> {
        let undeclared = |namespace: &N, relation: &R| {
            let declared = if namespace == own {
                Some(self.index.contains_key(relation))
            } else {
                declares(namespace, relation)
            };
            declared == Some(false)
        };
        // Each factset's namespaces, each once, so its constraints are read
        // once however many fact-to-subjectsets name it.
        let factsets: HashMap<&R, Vec<&N>> = self
            .relations
            .iter()
            .map(|declared| {
                let mut seen = HashSet::new();
                let namespaces = declared
                    .constraints
                    .iter()
                    .filter_map(Constraint::namespace)
                    .filter(|namespace| followed_into(namespace))
                    .filter(|namespace| seen.insert(*namespace))
                    .collect();
                (&declared.name, namespaces)
            })
            .collect();
        // The namespaces that lack what a `(factset, computed)` follows.
        let mut lacking: HashMap<(&R, &R), Vec<&N>> = HashMap::new();
        let mut problems = Vec::new();
        for (at, declared) in self.relations.iter().enumerate() {
            let name = LazyCell::new(|| quote(&declared.name.to_string()));
            for constraint in &declared.constraints {
                if let Constraint::Subjectset(namespace, relation) = constraint
                    && undeclared(namespace, relation)
                {
                    let error = NamespaceError::UndeclaredConstraint {
                        relation: name.clone(),
                        constraint: quote(&constraint.to_string()),
                    };
                    problems.push(Problem { at, error });
                    if problems.len() >= most {
                        return problems;
                    }
                }
            }
            let mut walked = HashSet::new();
            let mut reported = HashSet::new();
            for (factset, computed) in declared.rewrite.fact_tos() {
                if !walked.insert((factset, computed)) {
                    continue;
                }
                let namespaces = lacking.entry((factset, computed)).or_insert_with(|| {
                    let namespaces = factsets.get(factset).into_iter().flatten().copied();
                    namespaces
                        .filter(|namespace| undeclared(namespace, computed))
                        .collect()
                });
                for &namespace in namespaces.iter() {
                    if reported.insert((namespace, computed)) {
                        let error = NamespaceError::UndeclaredFollowed {
                            relation: name.clone(),
                            namespace: quote(&namespace.to_string()),
                            followed: quote(&computed.to_string()),
                        };
                        problems.push(Problem { at, error });
                        if problems.len() >= most {
                            return problems;
                        }
                    }
                }
            }
        }
        problems
    }
}

/// `rename`, asked once for each distinct name, every later call given
/// the first answer.
fn once<A: Eq + Hash + Clone, B: Clone, E>(
    mut rename: impl FnMut(&A) -> Result<B, E>,
) -> impl FnMut(&A) -> Result<B, E> {
    let mut renamed = HashMap::new();
    move |name: &A| {
        if let Some(answer) = renamed.get(name) {
            return Ok(B::clone(answer));
        }
        let answer = rename(name)?;
        renamed.insert(name.clone(), answer.clone());
        Ok(answer)
    }
}

/// Every problem in a whole namespace, as the [module](self) describes, in
/// declaration order. A relation's dangling targets are each reported once,
/// and a cycle at the relation of its component the check meets first.
/// `declared` holds each relation at its first declaration, and rewrites
/// nest at most `depth` levels.
#[expect(
    clippy::indexing_slicing,
    reason = "every position is below relations.len(), and a cycle starts and ends at its root"
)]
fn problems<R: Eq + Hash + Display, N: Eq + Hash + Display>(
    relations: &[Declared<R, N>],
    declared: &HashMap<R, usize>,
    depth: usize,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut problem = |at, error| problems.push(Problem { at, error });
    for (at, (relation, ..)) in relations.iter().enumerate() {
        if declared.get(relation) != Some(&at) {
            let name = quote(&relation.to_string());
            problem(at, NamespaceError::DuplicateRelation(name));
        }
    }
    let mut edges = vec![Vec::new(); relations.len()];
    for (at, (relation, rewrite, constraints)) in relations.iter().enumerate() {
        // Quoted once, however many problems name it.
        let name = LazyCell::new(|| quote(&relation.to_string()));
        for constraint in repeated(constraints) {
            let error = NamespaceError::DuplicateConstraint {
                relation: name.clone(),
                constraint: quote(&constraint.to_string()),
            };
            problem(at, error);
        }
        if let Err(error) = check_tree(rewrite, 1, depth) {
            // A tree past the depth limit isn't walked further, so one built
            // in code, however deep, can't overflow the stack.
            problem(at, error);
            continue;
        }
        let mut computed = Vec::new();
        let mut factsets = Vec::new();
        for leaf in rewrite.leaves() {
            match leaf {
                Rewrite::Computed(target) => computed.push(target),
                Rewrite::FactTo { factset, .. } => factsets.push(factset),
                _ => {}
            }
        }
        let reads_this = rewrite.reads_this();
        if reads_this && constraints.is_empty() {
            problem(at, NamespaceError::Unconstrained(name.clone()));
        } else if !reads_this && !constraints.is_empty() {
            problem(at, NamespaceError::ConstrainedComputed(name.clone()));
        }
        let mut dangling = HashSet::new();
        for target in computed.iter().chain(&factsets) {
            if !declared.contains_key(target) && dangling.insert(*target) {
                problem(
                    at,
                    NamespaceError::DanglingReference {
                        relation: name.clone(),
                        target: quote(&target.to_string()),
                    },
                );
            }
        }
        if declared.get(relation) == Some(&at) {
            edges[at] = computed
                .iter()
                .filter_map(|target| declared.get(target).copied())
                .collect();
        }
    }
    let mut components = Components::new(&edges);
    for at in 0..relations.len() {
        components.visit(at);
    }
    for cycle in components.cycles {
        let path = cycle
            .iter()
            .map(|&at| quote(&relations[at].0.to_string()))
            .collect();
        problem(cycle[0], NamespaceError::RewriteCycle { path });
    }
    problems.sort_by_key(|problem| problem.at);
    problems
}

/// Each constraint declared more than once, once.
fn repeated<N: Eq + Hash, R: Eq + Hash>(
    constraints: &[Constraint<N, R>],
) -> impl Iterator<Item = &Constraint<N, R>> {
    let mut seen = HashSet::new();
    let mut twice = HashSet::new();
    constraints
        .iter()
        .filter(move |constraint| !seen.insert(*constraint) && twice.insert(*constraint))
}

/// Refuses nesting past `depth`.
/// `level` is the depth of `rewrite`, the root being 1.
fn check_tree<R>(rewrite: &Rewrite<R>, level: usize, depth: usize) -> Result<(), NamespaceError> {
    if level > depth {
        return Err(NamespaceError::TooDeep(depth));
    }
    match rewrite {
        Rewrite::This | Rewrite::Computed(_) | Rewrite::FactTo { .. } => Ok(()),
        Rewrite::Union(operands) | Rewrite::Intersection(operands) => operands
            .iter()
            .try_for_each(|operand| check_tree(operand, level + 1, depth)),
        Rewrite::Exclusion(base, excluded) => {
            check_tree(base, level + 1, depth)?;
            check_tree(excluded, level + 1, depth)
        }
    }
}

/// Tarjan's strongly connected components over computed edges, collecting
/// a cycle through each component that has one.
struct Components<'e> {
    edges: &'e [Vec<usize>],
    /// The order each relation was met in, `None` before it is.
    met: Vec<Option<usize>>,
    /// The earliest relation met that each reaches and is still open.
    low: Vec<usize>,
    open: Vec<usize>,
    on_open: Vec<bool>,
    count: usize,
    cycles: Vec<Vec<usize>>,
}

#[expect(
    clippy::indexing_slicing,
    reason = "every position is below edges.len(), the length of each table"
)]
impl<'e> Components<'e> {
    fn new(edges: &'e [Vec<usize>]) -> Self {
        Self {
            edges,
            met: vec![None; edges.len()],
            low: vec![0; edges.len()],
            open: Vec::new(),
            on_open: vec![false; edges.len()],
            count: 0,
            cycles: Vec::new(),
        }
    }

    /// Depth-first from `start`, with its own stack rather than recursion,
    /// so a long chain of relations built in code can't overflow the stack.
    /// Each step consumes an edge, so the walk always ends.
    fn visit(&mut self, start: usize) {
        if self.met[start].is_some() {
            return;
        }
        let edges = self.edges;
        // Each relation being visited, and the edges it has left to follow.
        let mut path = Vec::new();
        let mut entering = Some(start);
        loop {
            if let Some(at) = entering.take() {
                self.met[at] = Some(self.count);
                self.low[at] = self.count;
                self.count += 1;
                self.open.push(at);
                self.on_open[at] = true;
                path.push((at, edges[at].iter()));
            }
            let Some((at, rest)) = path.last_mut() else {
                return;
            };
            let at = *at;
            if let Some(&target) = rest.next() {
                match self.met[target] {
                    None => entering = Some(target),
                    Some(met) if self.on_open[target] => self.low[at] = self.low[at].min(met),
                    Some(_) => {}
                }
                continue;
            }
            path.pop();
            if let Some((parent, _)) = path.last() {
                self.low[*parent] = self.low[*parent].min(self.low[at]);
            }
            if Some(self.low[at]) == self.met[at] {
                self.close_component(at);
            }
        }
    }

    /// Pops the component `root` met first, keeping a cycle through it.
    fn close_component(&mut self, root: usize) {
        let mut members = HashSet::new();
        while let Some(member) = self.open.pop() {
            self.on_open[member] = false;
            members.insert(member);
            if member == root {
                break;
            }
        }
        if let Some(cycle) = cycle_through(self.edges, root, &members) {
            self.cycles.push(cycle);
        }
    }
}

/// The shortest path from `root` back to itself, searching only the
/// `members` of its component, so the search costs no more than the
/// component. `None` when there's none: a lone relation that doesn't name
/// itself.
#[expect(
    clippy::indexing_slicing,
    reason = "every position is below edges.len()"
)]
fn cycle_through(
    edges: &[Vec<usize>],
    root: usize,
    members: &HashSet<usize>,
) -> Option<Vec<usize>> {
    let mut from = HashMap::new();
    let mut queue = VecDeque::from([root]);
    while let Some(at) = queue.pop_front() {
        for &target in &edges[at] {
            if target == root {
                let mut path = vec![at];
                let mut step = at;
                while let Some(&previous) = from.get(&step) {
                    path.push(previous);
                    step = previous;
                }
                path.reverse();
                path.push(root);
                return Some(path);
            }
            if !members.contains(&target) {
                continue;
            }
            if let Entry::Vacant(entry) = from.entry(target) {
                entry.insert(at);
                queue.push_back(target);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::Rewrite::{Computed, This};

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

    /// Relation `relation`, reading `this` and taking identities.
    fn stored(relation: i32) -> Declared<i32, &'static str> {
        (relation, This, vec![Constraint::Identity])
    }

    #[test]
    fn renaming_keeps_order_rewrites_and_constraints() -> TestResult {
        let namespace = Namespace::new(vec![
            (2, This, vec![Constraint::Subjectset("group", 1)]),
            (0, Computed(2), vec![]),
            stored(1),
        ])?;
        let renamed = namespace.map(|relation| relation + 10, |namespace| namespace.len())?;
        let order: Vec<_> = renamed.relations().map(|(relation, _)| *relation).collect();
        assert_eq!(order, [12, 10, 11]);
        assert_eq!(
            renamed.rewrite(&10).map(|rewrite| &**rewrite),
            Some(&Computed(12))
        );
        assert!(renamed.rewrite(&0).is_none());
        assert_eq!(renamed.constraints(&12), [Constraint::Subjectset(5, 11)]);
        assert_eq!(renamed.constraints(&10), []);
        assert_eq!(renamed.constraints(&0), []);
        Ok(())
    }

    #[test]
    fn a_rename_is_asked_once_per_name() -> TestResult {
        let namespace = Namespace::new(vec![
            (
                0,
                This,
                vec![Constraint::Resource("a"), Constraint::Subjectset("a", 0)],
            ),
            (1, Computed(0), vec![]),
        ])?;
        let (mut relations, mut namespaces) = (0, 0);
        let renamed = namespace.map(
            |_| {
                relations += 1;
                relations
            },
            |_| {
                namespaces += 1;
                namespaces
            },
        )?;
        assert_eq!((relations, namespaces), (2, 1));
        assert_eq!(
            renamed.rewrite(&2).map(|rewrite| &**rewrite),
            Some(&Computed(1))
        );
        assert_eq!(
            renamed.constraints(&1),
            [Constraint::Resource(1), Constraint::Subjectset(1, 1)]
        );
        Ok(())
    }

    #[test]
    fn renaming_two_relations_alike_is_refused() -> TestResult {
        let namespace = Namespace::new(vec![stored(0), stored(1)])?;
        assert_eq!(
            namespace
                .map(|_| 0, |namespace| *namespace)
                .err()
                .ok_or("renamed")?,
            NamespaceError::DuplicateRelation("0".to_owned())
        );
        Ok(())
    }

    #[test]
    fn a_failed_rename_stops_at_its_error() -> TestResult {
        let namespace = Namespace::new(vec![(0, This, vec![Constraint::Resource("a")])])?;
        let renamed = namespace.try_map(
            |relation| Ok(*relation),
            |_| Err::<i32, _>(NamespaceError::TooDeep(1)),
        );
        assert_eq!(renamed.err().ok_or("renamed")?, NamespaceError::TooDeep(1));
        Ok(())
    }
}
