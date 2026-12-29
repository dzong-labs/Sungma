//! Namespaces are checked whole when declared.

use sungma::{
    id::{NamespaceId, RelationId},
    name::quote,
    namespace::{Constraint, DEFAULT_REWRITE_DEPTH, Declared, Namespace, NamespaceError, Problem},
    nonempty,
    problems::Problems,
    rewrite::Rewrite::{self, Computed, Exclusion, This, Union},
};
use sungma_lang::tdl::{ErrorKind, Refusal, parse};
use sungma_names::resolve;
use sungma_names::store::Pool;
use sungma_node::testkit::World;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Parses and checks the document.
fn load(text: &str) -> Result<(), Refusal> {
    parse(text).map(|_| ())
}

/// The one namespace error a document is refused with.
fn refused(text: &str) -> TestResult<NamespaceError> {
    match parse(text).map_err(|Problems(errors)| <[_; 1]>::try_from(errors)) {
        Err(Ok([error])) => match error.kind {
            ErrorKind::Namespace(error) => Ok(error),
            other => Err(format!("expected a namespace error, got {other:?}").into()),
        },
        other => Err(format!("expected one error, got {other:?}").into()),
    }
}

/// Relation `relation` reading `this`, taking identities.
fn stored<R>(relation: R) -> Declared<R, &'static str> {
    (relation, This, vec![Constraint::Identity])
}

/// Relation `relation`, computed by `rewrite`.
fn computed<R>(relation: R, rewrite: Rewrite<R>) -> Declared<R, &'static str> {
    (relation, rewrite, vec![])
}

fn names(cycle: &[&str]) -> NamespaceError {
    NamespaceError::RewriteCycle {
        path: cycle.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[tokio::test]
async fn a_refused_document_stores_no_namespace() -> TestResult {
    let world = World::new();
    let documents = [
        "namespace: file\n  owner<@identity>\n",
        "namespace: folder\n  viewer: editor\n",
    ];
    let refused = world.load_namespaces(&documents).await;
    assert!(
        matches!(refused, Err(sungma_node::SeedError::Refused(_))),
        "{refused:?}"
    );
    let file = resolve::namespace(world.names(), &"file".parse()?).await;
    assert!(resolve::known(file)?.is_none());
    let file = NamespaceId(world.intern(Pool::Namespaces, "file").await?);
    assert!(world.latest(file).await?.is_none());
    Ok(())
}

#[test]
fn a_cycle_through_a_fact_is_left_to_evaluation() {
    let text = "namespace: folder
  parent<@identity>
  viewer<@identity>: this | (parent, viewer)
";
    assert!(load(text).is_ok());
}

#[test]
fn a_relation_declared_twice_is_refused() -> TestResult {
    let error = refused("namespace: file\n  owner<@identity>\n  owner<@identity>\n")?;
    assert_eq!(error, NamespaceError::DuplicateRelation("owner".to_owned()));
    assert_eq!(
        error.to_string(),
        "relation 'owner' is declared more than once"
    );
    Ok(())
}

#[test]
fn a_namespace_document_is_refused_as_a_whole() -> TestResult {
    let result = load("namespace: file\n  owner<@identity>\n  viewer: editor\n");
    let Err(error) = result else {
        return Err(format!("expected a refused document, got {result:?}").into());
    };
    assert_eq!(
        error.to_string(),
        "line 3, column 3: namespace 'file', relation 'viewer': \
         relation 'viewer' references 'editor', which the namespace doesn't declare"
    );
    Ok(())
}

#[test]
fn a_computed_subjectset_must_be_declared() -> TestResult {
    let error = refused("namespace: file\n  viewer: owner\n")?;
    assert_eq!(
        error.to_string(),
        "relation 'viewer' references 'owner', which the namespace doesn't declare"
    );
    Ok(())
}

#[test]
fn a_factset_must_be_declared() -> TestResult {
    assert_eq!(
        refused("namespace: file\n  viewer: (parent, viewer)\n")?,
        NamespaceError::DanglingReference {
            relation: "viewer".to_owned(),
            target: "parent".to_owned(),
        }
    );
    Ok(())
}

#[test]
fn a_relation_followed_in_another_namespace_is_left_to_the_write() {
    let text = "namespace: file\n  parent<folder, @identity>\n  viewer: (parent, anything)\n";
    assert!(load(text).is_ok());
}

#[test]
fn a_cycle_of_computed_subjectsets_is_refused() -> TestResult {
    let error = refused("namespace: file\n  editor: viewer\n  viewer<@identity>: this | editor\n")?;
    assert_eq!(error, names(&["editor", "viewer", "editor"]));
    assert_eq!(
        error.to_string(),
        "rewrite cycle: editor -> viewer -> editor"
    );
    Ok(())
}

#[test]
fn a_relation_excluding_itself_is_refused() -> TestResult {
    let text = "namespace: file\n  viewer<@identity>: this ! viewer\n";
    assert_eq!(refused(text)?, names(&["viewer", "viewer"]));
    Ok(())
}

#[test]
fn a_cycle_is_reported_from_where_it_closes() -> TestResult {
    let text = "namespace: file\n  a: b\n  b: c\n  c: b\n";
    assert_eq!(refused(text)?, names(&["b", "c", "b"]));
    Ok(())
}

#[test]
fn relations_sharing_a_target_are_no_cycle() {
    let text = "namespace: file\n  a: c\n  b: c | a\n  c<@identity>\n";
    assert!(load(text).is_ok());
}

/// A chain of single-operand unions, `levels` deep counting the leaf.
fn nested(levels: usize) -> Rewrite<&'static str> {
    nested_in(levels, |rewrite| Union(nonempty![rewrite]))
}

/// A chain of `wrap`s around `this`, `levels` deep counting the leaf.
fn nested_in(
    levels: usize,
    wrap: fn(Rewrite<&'static str>) -> Rewrite<&'static str>,
) -> Rewrite<&'static str> {
    (1..levels).fold(This, |rewrite, _| wrap(rewrite))
}

/// Checks a namespace declaring `deep` as `rewrite`, with its problems.
async fn declare(rewrite: Rewrite<&'static str>) -> Result<(), Vec<NamespaceError>> {
    Namespace::<_, &str>::new(vec![("deep", rewrite, vec![Constraint::Identity])])
        .map(|_| ())
        .map_err(|Problems(problems)| problems.into_iter().map(|problem| problem.error).collect())
}

#[tokio::test]
async fn a_rewrite_tree_may_be_as_deep_as_the_limit() {
    assert_eq!(declare(nested(DEFAULT_REWRITE_DEPTH)).await, Ok(()));
}

#[tokio::test]
async fn a_deeper_rewrite_tree_is_refused() {
    assert_eq!(
        declare(nested(DEFAULT_REWRITE_DEPTH + 1)).await,
        Err(vec![NamespaceError::TooDeep(DEFAULT_REWRITE_DEPTH)])
    );
    assert_eq!(
        NamespaceError::TooDeep(DEFAULT_REWRITE_DEPTH).to_string(),
        "a rewrite tree deeper than 100 levels is refused"
    );
}

#[tokio::test]
async fn a_deeper_exclusion_base_is_refused() {
    let base = nested_in(DEFAULT_REWRITE_DEPTH + 1, |rewrite| {
        Exclusion(Box::new(rewrite), Box::new(This))
    });
    assert_eq!(
        declare(base).await,
        Err(vec![NamespaceError::TooDeep(DEFAULT_REWRITE_DEPTH)])
    );
}

#[tokio::test]
async fn a_deeper_excluded_operand_is_refused() {
    let excluded = nested_in(DEFAULT_REWRITE_DEPTH + 1, |rewrite| {
        Exclusion(Box::new(This), Box::new(rewrite))
    });
    assert_eq!(
        declare(excluded).await,
        Err(vec![NamespaceError::TooDeep(DEFAULT_REWRITE_DEPTH)])
    );
}

#[tokio::test]
async fn redeclaring_a_relation_checks_the_whole_namespace_by_id() -> TestResult {
    let world = World::new();
    world.declare("file", "owner", This, &["@identity"]).await?;
    world
        .declare("file", "editor", Computed("owner"), &[])
        .await?;
    // Relations have their own pool, so owner is 0 and editor is 1. The
    // kept editor is checked before the redeclared owner, which now closes
    // a cycle through it.
    let error = world
        .try_declare("file", "owner", Computed("editor"), &[])
        .await?
        .err()
        .ok_or("declared")?;
    assert_eq!(error, names(&["1", "0", "1"]));
    Ok(())
}

#[test]
fn a_namespace_built_with_a_relation_twice_is_refused() {
    let result = Namespace::new(vec![stored(RelationId(0)), stored(RelationId(0))]);
    assert_eq!(
        result.err(),
        Some(Problems(vec![Problem {
            at: 1,
            error: NamespaceError::DuplicateRelation("0".to_owned()),
        }]))
    );
}

/// A namespace built in code bypasses the document limit, so its checks must
/// hold up at any size: a chain far longer than a document allows.
#[test]
fn a_long_chain_built_in_code_is_checked_without_a_crash() {
    let count = 100_000;
    let chain: Vec<_> = (0..count)
        .map(|i| {
            if i + 1 == count {
                stored(i)
            } else {
                computed(i, Computed(i + 1))
            }
        })
        .collect();
    assert!(Namespace::new(chain).is_ok());
}

#[test]
fn a_large_cycle_built_in_code_is_one_problem_naming_every_relation() -> TestResult {
    let count = 100_000;
    let ring: Vec<_> = (0..count)
        .map(|i| computed(i, Computed((i + 1) % count)))
        .collect();
    let Problems(problems) = Namespace::new(ring).err().ok_or("built")?;
    let [
        Problem {
            at: 0,
            error: NamespaceError::RewriteCycle { path },
        },
    ] = problems.as_slice()
    else {
        return Err(format!("expected one cycle, got {} problems", problems.len()).into());
    };
    let every: Vec<_> = (0..count).chain([0]).map(|i| i.to_string()).collect();
    assert_eq!(*path, every);
    Ok(())
}

#[test]
fn every_problem_is_returned_in_declaration_order() -> TestResult {
    let Problems(problems) = Namespace::new(vec![
        computed(0, Computed(9)),
        computed(1, Computed(8)),
        computed(2, Computed(3)),
        computed(3, Computed(2)),
        stored(0),
    ])
    .err()
    .ok_or("built")?;
    let found: Vec<_> = problems.iter().map(|problem| problem.at).collect();
    assert_eq!(found, [0, 1, 2, 4]);
    Ok(())
}

#[test]
fn a_refused_namespace_shows_one_problem_per_line() -> TestResult {
    let refused = Namespace::new(vec![computed(0, Computed(9)), stored(0)])
        .err()
        .ok_or("built")?;
    assert_eq!(
        refused.to_string(),
        "relation '0' references '9', which the namespace doesn't declare\n\
         relation '0' is declared more than once"
    );
    assert_eq!(
        refused.joined("; "),
        "relation '0' references '9', which the namespace doesn't declare; \
         relation '0' is declared more than once"
    );
    Ok(())
}

#[test]
fn a_cycle_error_names_its_whole_path() {
    let error = names(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "a"]);
    assert_eq!(
        error.to_string(),
        "rewrite cycle: a -> b -> c -> d -> e -> f -> g -> h -> i -> j -> a"
    );
}

#[test]
fn a_namespace_keeps_its_declaration_order() -> TestResult {
    let namespace = Namespace::new(vec![stored(2), computed(0, Computed(2)), stored(1)])?;
    let order: Vec<_> = namespace
        .relations()
        .map(|(relation, _)| *relation)
        .collect();
    assert_eq!(order, [2, 0, 1]);
    Ok(())
}

#[test]
fn a_cycle_path_stays_within_its_relations() -> TestResult {
    // a and b reach each other; b also leads out to c, which leads nowhere back.
    let Problems(problems) = Namespace::new(vec![
        computed(0, Computed(1)),
        computed(1, Union(nonempty![Computed(2), Computed(0)])),
        stored(2),
    ])
    .err()
    .ok_or("built")?;
    let [Problem { at: 0, error }] = problems.as_slice() else {
        return Err(format!("expected one cycle, got {problems:?}").into());
    };
    assert_eq!(*error, names(&["0", "1", "0"]));
    Ok(())
}

// Constraints: a relation that reads `this` declares the kinds of subject
// its facts may bind, and only such a relation declares them.

#[test]
fn a_relation_reading_this_without_constraints_is_refused() -> TestResult {
    let Problems(errors) = parse("namespace: file\n  owner: this\n  viewer: owner | this\n")
        .err()
        .ok_or("parsed")?;
    let [owner, viewer] = errors.as_slice() else {
        return Err(format!("expected two errors, got {errors:?}").into());
    };
    assert!(matches!(
        &owner.kind,
        ErrorKind::Namespace(NamespaceError::Unconstrained(owner)) if owner == "owner"
    ));
    assert_eq!(
        viewer.to_string(),
        "line 3, column 3: namespace 'file', relation 'viewer': \
         relation 'viewer' reads 'this' and declares no constraints"
    );
    Ok(())
}

#[test]
fn a_computed_relation_with_constraints_is_refused() -> TestResult {
    let error = refused("namespace: file\n  owner<@identity>\n  viewer<@identity>: owner\n")?;
    assert_eq!(
        error,
        NamespaceError::ConstrainedComputed("viewer".to_owned())
    );
    assert_eq!(
        error.to_string(),
        "relation 'viewer' declares constraints and doesn't read 'this'"
    );
    Ok(())
}

#[test]
fn a_rewrite_left_out_reads_this() -> TestResult {
    let document = parse("namespace: file\n  owner<@identity>\n")?
        .namespaces
        .into_iter()
        .next()
        .ok_or("no namespace")?;
    let owner = "owner".parse()?;
    assert_eq!(
        document.relations.rewrite(&owner).map(|rewrite| &**rewrite),
        Some(&This)
    );
    assert_eq!(
        document.relations.constraints(&owner),
        [Constraint::Identity]
    );
    Ok(())
}

#[test]
fn this_anywhere_in_a_rewrite_needs_constraints() -> TestResult {
    for rewrite in ["owner ! this", "owner & (this | owner)", "(this)"] {
        let text = format!("namespace: file\n  owner<@identity>\n  r: {rewrite}\n");
        assert_eq!(
            refused(&text)?,
            NamespaceError::Unconstrained("r".to_owned()),
            "{rewrite}"
        );
    }
    Ok(())
}

#[test]
fn a_constraint_written_twice_is_refused_once() -> TestResult {
    let text = "namespace: file\n  owner<@identity, folder, @identity, @identity, folder>\n";
    let Problems(errors) = parse(text).err().ok_or("parsed")?;
    let found: Vec<_> = errors.iter().map(|error| error.kind.to_string()).collect();
    assert_eq!(
        found,
        [
            "relation 'owner' declares constraint '@identity' more than once",
            "relation 'owner' declares constraint 'folder' more than once",
        ]
    );
    Ok(())
}

#[test]
fn a_constraint_naming_its_own_namespace_needs_the_relation_declared() -> TestResult {
    let error = refused("namespace: group\n  member<group#member, group#admin, @identity>\n")?;
    assert_eq!(
        error,
        NamespaceError::UndeclaredConstraint {
            relation: "member".to_owned(),
            constraint: "group#admin".to_owned(),
        }
    );
    assert_eq!(
        error.to_string(),
        "relation 'member' has constraint 'group#admin', whose namespace doesn't declare its relation"
    );
    Ok(())
}

#[test]
fn a_constraint_naming_another_namespace_is_left_to_the_write() {
    assert!(load("namespace: file\n  owner<group#member, folder>\n").is_ok());
}

#[test]
fn a_followed_relation_its_own_namespace_lacks_is_refused() -> TestResult {
    let text = "namespace: folder
  parent<folder, @identity, folder#parent>
  viewer: (parent, viewer) | (parent, missing) | (parent, missing)
";
    let error = refused(text)?;
    assert_eq!(
        error,
        NamespaceError::UndeclaredFollowed {
            relation: "viewer".to_owned(),
            namespace: "folder".to_owned(),
            followed: "missing".to_owned(),
        }
    );
    assert_eq!(
        error.to_string(),
        "relation 'viewer' follows 'missing', which namespace 'folder' doesn't declare"
    );
    Ok(())
}

#[test]
fn a_namespace_may_be_named_identity() {
    assert!(load("namespace: identity\n  owner<@identity, identity>\n").is_ok());
}

/// The checks that reach past a namespace answer for its own references,
/// and leave the rest to the caller's answer.
#[test]
fn references_ask_the_caller_about_other_namespaces() -> TestResult {
    let namespace = Namespace::new(vec![
        (
            "parent",
            This,
            vec![Constraint::Resource("folder"), Constraint::Resource("file")],
        ),
        (
            "member",
            This,
            vec![
                Constraint::Subjectset("group", "member"),
                Constraint::Identity,
            ],
        ),
        (
            "viewer",
            Rewrite::FactTo {
                factset: "parent",
                computed: "member",
            },
            vec![],
        ),
    ])?;
    let known = |namespace: &&str, relation: &&str| match *namespace {
        "group" => Some(*relation == "owner"),
        _ => None,
    };
    let problems = namespace.references(&"file", known, usize::MAX);
    let errors: Vec<_> = problems
        .iter()
        .map(|problem| (problem.at, &problem.error))
        .collect();
    assert_eq!(
        errors,
        [(
            1,
            &NamespaceError::UndeclaredConstraint {
                relation: "member".to_owned(),
                constraint: "group#member".to_owned(),
            }
        ),]
    );
    let none = |_: &&str, _: &&str| Some(false);
    let problems = namespace.references(&"file", none, usize::MAX);
    let errors: Vec<_> = problems
        .iter()
        .map(|problem| problem.error.to_string())
        .collect();
    assert_eq!(
        errors,
        [
            "relation 'member' has constraint 'group#member', whose namespace doesn't declare its relation",
            "relation 'viewer' follows 'member', which namespace 'folder' doesn't declare",
        ]
    );
    let first = namespace.references(&"file", none, 1);
    assert_eq!(first, problems.into_iter().take(1).collect::<Vec<_>>());
    let all = |_: &&str, _: &&str| Some(true);
    assert!(namespace.references(&"file", all, usize::MAX).is_empty());
    Ok(())
}

#[test]
fn own_references_are_those_left_when_no_other_namespace_is_known() -> TestResult {
    let followed = |factset, computed| Rewrite::FactTo { factset, computed };
    let namespace = Namespace::new(vec![
        (
            "parent",
            This,
            vec![
                Constraint::Resource("folder"),
                Constraint::Resource("file"),
                Constraint::Subjectset("file", "gone"),
                Constraint::Subjectset("group", "gone"),
            ],
        ),
        ("other", This, vec![Constraint::Resource("file")]),
        (
            "viewer",
            Rewrite::Union(nonempty![
                followed("parent", "missing"),
                followed("other", "missing"),
                followed("parent", "lost"),
                followed("parent", "missing"),
                followed("parent", "viewer"),
            ]),
            vec![],
        ),
        ("editor", followed("parent", "missing"), vec![]),
    ])?;
    let problems = namespace.own_references(&"file");
    assert_eq!(
        problems,
        namespace.references(&"file", |_, _| None, usize::MAX)
    );
    let found: Vec<_> = problems
        .iter()
        .map(|problem| problem.error.to_string())
        .collect();
    assert_eq!(
        found,
        [
            "relation 'parent' has constraint 'file#gone', whose namespace doesn't declare its relation",
            "relation 'viewer' follows 'missing', which namespace 'file' doesn't declare",
            "relation 'viewer' follows 'lost', which namespace 'file' doesn't declare",
            "relation 'editor' follows 'missing', which namespace 'file' doesn't declare",
        ]
    );
    Ok(())
}

#[test]
fn a_problem_quotes_the_names_it_carries() -> TestResult {
    let long = "n".repeat(1000);
    let cut = quote(&long);
    let name = long.as_str();
    let Problems(problems) =
        Namespace::<_, &str>::new(vec![(name, Computed("gone"), vec![]), (name, This, vec![])])
            .err()
            .ok_or("built")?;
    let errors: Vec<_> = problems.into_iter().map(|problem| problem.error).collect();
    assert_eq!(
        errors,
        [
            NamespaceError::DanglingReference {
                relation: cut.clone(),
                target: "gone".to_owned(),
            },
            NamespaceError::DuplicateRelation(cut.clone()),
            NamespaceError::Unconstrained(cut),
        ]
    );
    Ok(())
}

#[test]
fn a_rewrite_reads_this_and_lists_its_fact_tos_in_tree_order() {
    let followed = |factset| Rewrite::FactTo {
        factset,
        computed: "c",
    };
    let rewrite = Rewrite::Union(nonempty![
        Rewrite::Exclusion(Box::new(followed("a")), Box::new(followed("b"))),
        Rewrite::Intersection(nonempty![followed("d"), This]),
        followed("e"),
    ]);
    assert!(rewrite.reads_this());
    assert!(!followed("a").reads_this());
    let factsets: Vec<_> = rewrite.fact_tos().map(|(factset, _)| *factset).collect();
    assert_eq!(factsets, ["a", "b", "d", "e"]);
}

#[test]
fn a_namespace_lists_the_namespaces_its_constraints_name_once() -> TestResult {
    let namespace = Namespace::new(vec![
        (
            "a",
            This,
            vec![
                Constraint::Resource("folder"),
                Constraint::Identity,
                Constraint::Subjectset("group", "member"),
            ],
        ),
        ("b", This, vec![Constraint::Subjectset("folder", "owner")]),
    ])?;
    assert_eq!(namespace.namespaces(), [&"folder", &"group"]);
    assert_eq!(namespace.names(), [&"a", &"member", &"b", &"owner"]);
    Ok(())
}

/// The namespaces references judge: a constraint's `namespace#relation`,
/// and each a followed factset takes, but not one only a plain resource
/// constraint names.
#[test]
fn a_namespace_lists_the_namespaces_its_references_judge_once() -> TestResult {
    let namespace = Namespace::new(vec![
        (
            "parent",
            This,
            vec![Constraint::Resource("folder"), Constraint::Identity],
        ),
        ("owner", This, vec![Constraint::Resource("drive")]),
        (
            "member",
            This,
            vec![Constraint::Subjectset("group", "member")],
        ),
        (
            "viewer",
            Rewrite::Union(nonempty![
                Rewrite::FactTo {
                    factset: "parent",
                    computed: "viewer",
                },
                Rewrite::FactTo {
                    factset: "member",
                    computed: "viewer",
                },
            ]),
            vec![],
        ),
    ])?;
    assert_eq!(namespace.judged(), [&"group", &"folder"]);
    let plain = Namespace::new(vec![("owner", This, vec![Constraint::Resource("drive")])])?;
    assert!(plain.judged().is_empty());
    Ok(())
}

#[test]
fn a_constraint_admits_only_its_kind_of_subject() -> TestResult {
    use sungma::{
        graph::{Resource, Subject, Subjectset},
        name::ResourceId,
    };
    let id: ResourceId = "x".parse()?;
    let resource = |namespace| Resource {
        namespace: NamespaceId(namespace),
        id: id.clone(),
    };
    let identity = Subject::Identity("alice".parse()?);
    let member = Subject::ResourceMember(resource(1));
    let set = |namespace, relation| {
        Subject::Subjectset(Subjectset {
            resource: resource(namespace),
            relation: RelationId(relation),
        })
    };
    let subjects = [
        identity,
        member,
        set(1, 2),
        set(1, 3),
        set(2, 2),
        Subject::ResourceMember(resource(2)),
    ];
    for (constraint, admitted) in [
        (
            Constraint::Identity,
            [true, false, false, false, false, false],
        ),
        (
            Constraint::Resource(NamespaceId(1)),
            [false, true, false, false, false, false],
        ),
        (
            Constraint::Subjectset(NamespaceId(1), RelationId(2)),
            [false, false, true, false, false, false],
        ),
    ] {
        let found: Vec<_> = subjects
            .iter()
            .map(|subject| constraint.admits(subject))
            .collect();
        assert_eq!(found, admitted, "{constraint}");
    }
    Ok(())
}

/// A namespace built in code bypasses the document limit, so a relation
/// with a great many constraints is checked without a crash.
#[test]
fn many_constraints_built_in_code_are_checked() -> TestResult {
    let mut constraints: Vec<_> = (0..100_000).map(Constraint::Resource).collect();
    assert!(Namespace::new(vec![(0, This, constraints.clone())]).is_ok());
    constraints.push(Constraint::Resource(7));
    let Problems(problems) = Namespace::new(vec![(0, This, constraints)])
        .err()
        .ok_or("built")?;
    assert_eq!(
        problems,
        [Problem {
            at: 0,
            error: NamespaceError::DuplicateConstraint {
                relation: "0".to_owned(),
                constraint: "7".to_owned(),
            },
        }]
    );
    Ok(())
}

#[test]
fn a_depth_other_than_the_default_holds() -> TestResult {
    let deep = |levels| vec![("deep", nested(levels), vec![Constraint::Identity])];
    assert!(Namespace::<_, &str>::with_depth(deep(3), 3).is_ok());
    let Problems(problems) = Namespace::<_, &str>::with_depth(deep(4), 3)
        .err()
        .ok_or("built")?;
    let [problem, ..] = problems.as_slice() else {
        return Err("expected a problem".into());
    };
    assert_eq!(problem.error, NamespaceError::TooDeep(3));
    assert_eq!(
        problem.error.to_string(),
        "a rewrite tree deeper than 3 levels is refused"
    );
    let deeper = DEFAULT_REWRITE_DEPTH + 50;
    assert!(Namespace::<_, &str>::with_depth(deep(deeper), deeper).is_ok());
    Ok(())
}

#[test]
fn a_constraint_displays_as_a_document_writes_it() {
    let shown: Vec<_> = [
        Constraint::Identity,
        Constraint::Resource("folder"),
        Constraint::Subjectset("group", "member"),
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(shown, ["@identity", "folder", "group#member"]);
}
