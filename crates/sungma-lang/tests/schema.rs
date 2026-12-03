//! Sungma schema language: parsed, checked whole, and printed back. The
//! grammar cases the namespace document tests hold are the oracle: every
//! form reads each of them the same way.

mod grammar;

use proptest::{collection::vec, prelude::*};
use sungma::{
    name::{NameError, NamespaceName, RelationName},
    namespace::{Constraint, MAX_REWRITE_DEPTH, Namespace, NamespaceError},
    nonempty,
    problems::Problems,
    rewrite::Rewrite::{self, This, Union},
};
use sungma_lang::{
    namespace::{
        self, ErrorKind, MAX_DOCUMENT_BYTES, MAX_ERRORS, MAX_EXPRESSION_BYTES, MAX_NAMESPACE_BYTES,
        MAX_RELATIONS, NamespaceDocument, Place, PrintError,
    },
    schema::{self, SchemaError},
};

use grammar::DECLARED;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn fail(error: impl std::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

fn nth<T>(items: &[T], index: usize) -> TestResult<&T> {
    items
        .get(index)
        .ok_or_else(|| format!("no item {index} of {}", items.len()).into())
}

fn parsed(text: &str) -> TestResult<Vec<NamespaceDocument>> {
    schema::parse(text).map_err(|errors| format!("refused {text:?}: {errors:?}").into())
}

fn refused(text: &str) -> TestResult<Vec<SchemaError>> {
    match schema::parse(text) {
        Err(Problems(errors)) => Ok(errors),
        Ok(documents) => Err(format!("accepted {text:?}: {documents:?}").into()),
    }
}

/// The one error a document is refused with.
fn only(text: &str) -> TestResult<SchemaError> {
    match <[SchemaError; 1]>::try_from(refused(text)?) {
        Ok([error]) => Ok(error),
        Err(errors) => Err(format!("{text:?}: expected one error, got {errors:?}").into()),
    }
}

/// The one namespace a document declares.
fn one(text: &str) -> TestResult<NamespaceDocument> {
    match <[NamespaceDocument; 1]>::try_from(parsed(text)?) {
        Ok([document]) => Ok(document),
        Err(documents) => {
            Err(format!("{text:?}: expected one namespace, got {}", documents.len()).into())
        }
    }
}

fn relation(name: &str) -> RelationName {
    RelationName::new_unchecked(name)
}

fn namespace_name(name: &str) -> NamespaceName {
    NamespaceName::new_unchecked(name)
}

/// A namespace's relations, sorted by name, so namespaces from any form
/// compare by what they declare.
fn sorted(
    relations: &Namespace<RelationName, NamespaceName>,
) -> Vec<(RelationName, Rewrite<RelationName>)> {
    let mut relations: Vec<_> = relations
        .relations()
        .map(|(name, rewrite)| (name.clone(), rewrite.clone()))
        .collect();
    relations.sort_by(|(one, _), (other, _)| one.cmp(other));
    relations
}

/// The rewrite of relation `name` in a namespace.
fn rewrite_of(document: &NamespaceDocument, name: &str) -> TestResult<Rewrite<RelationName>> {
    document
        .relations
        .relations()
        .find(|(relation, _)| relation.as_str() == name)
        .map(|(_, rewrite)| rewrite.clone())
        .ok_or_else(|| format!("relation {name} isn't declared").into())
}

fn print(theory: Option<&str>, documents: &[NamespaceDocument]) -> Result<String, PrintError> {
    let theory = theory.map(namespace_name);
    let namespaces: Vec<_> = documents
        .iter()
        .map(|document| (&document.namespace, &document.relations))
        .collect();
    schema::print(theory.as_ref(), &namespaces)
}

/// The line relation `r` is on in a [`grammar_case`].
const LINE: usize = DECLARED.len() + 2;

/// A relation's value in a namespace document for `expression`: the
/// constraints form, taking identities, when it reads `this`.
fn value(expression: &str) -> String {
    if mentions_this(expression) {
        format!(r#"{{ "rewrite": "{expression}", "constraints": ["identity"] }}"#)
    } else {
        format!(r#""{expression}""#)
    }
}

/// Whether an expression's text holds the keyword `this`.
fn mentions_this(expression: &str) -> bool {
    expression
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| word == "this")
}

/// Relation `r`'s signature for `expression`: taking identities when it
/// reads `this`.
fn signature(expression: &str) -> &'static str {
    if mentions_this(expression) {
        "  r: identity = "
    } else {
        "  r = "
    }
}

/// A document whose namespace `t` declares every relation in [`DECLARED`]
/// as `this`, then relation `r` with `expression`, last and on line
/// [`LINE`], with nothing after it.
fn grammar_case(expression: &str) -> String {
    let declared: String = DECLARED
        .iter()
        .map(|name| format!("  {name}: identity\n"))
        .collect();
    format!(
        "namespace: t\n{declared}{}{expression}",
        signature(expression)
    )
}

// The oracle: the grammar cases every form shares.

#[test]
fn every_valid_form_parses_to_its_tree_and_prints_canonically() -> TestResult {
    for (expression, tree, canonical) in grammar::valid() {
        let document = one(&grammar_case(expression))?;
        assert_eq!(rewrite_of(&document, "r")?, tree, "{expression}");
        let text = print(None, &[document])?;
        let line = text
            .lines()
            .find(|line| line.starts_with("  r =") || line.starts_with("  r:"))
            .ok_or("relation r isn't printed")?;
        let printed = match line {
            "  r: identity" => "this",
            _ => line
                .get(signature(canonical).len()..)
                .ok_or("relation r's line is short")?,
        };
        assert_eq!(printed, canonical, "{expression}");
        let again = one(&grammar_case(canonical))?;
        assert_eq!(
            rewrite_of(&again, "r")?,
            tree,
            "{expression} as {canonical}"
        );
    }
    Ok(())
}

#[test]
fn every_invalid_form_is_refused_where_it_goes_wrong() -> TestResult {
    for (expression, column, found, expected) in grammar::invalid() {
        // A name then `:` is the next relation's signature here, so the
        // rule ends before it, and is missing.
        let (column, found, expected) = match expression {
            "a:b" => (1, "the end", grammar::TERM),
            _ => (column, found, expected),
        };
        // `a:b` is two mistakes here, the missing rewrite reported first.
        let error = match expression {
            "a:b" => refused(&grammar_case(expression))?
                .into_iter()
                .next()
                .ok_or("no error")?,
            _ => only(&grammar_case(expression))?,
        };
        assert_eq!(error.namespace.as_deref(), Some("t"), "{expression}");
        assert_eq!(error.relation.as_deref(), Some("r"), "{expression}");
        let place = Place {
            line: LINE,
            column: column + signature(expression).len(),
        };
        assert_eq!(error.place, Some(place), "{expression}");
        assert_eq!(
            error.kind.to_string(),
            format!("expected {expected}, found {found}"),
            "{expression}"
        );
    }
    Ok(())
}

#[test]
fn a_reserved_or_overlong_name_is_refused_where_it_appears() -> TestResult {
    for (expression, column) in grammar::reserved() {
        let error = only(&grammar_case(&expression))?;
        let place = Place {
            line: LINE,
            column: column + signature(&expression).len(),
        };
        assert_eq!(error.place, Some(place), "{expression}");
        assert!(
            matches!(
                error.kind,
                ErrorKind::Name(NameError::Reserved(_) | NameError::TooLong(..))
            ),
            "{expression}: {error}"
        );
    }
    Ok(())
}

// Documents.

/// The `file` and `folder` namespaces of the namespace document fixtures.
const DRIVE: &str = "theory: drive

// Files sit in folders, and a file's viewers include its folder's.
namespace: file
  owner: identity = this
  parent: identity = this
  editor: identity = this | owner
  viewer: identity = (this | editor | (parent, viewer)) ! banned
  auditor: identity = this & viewer
  banned: identity = this

namespace: folder
  owner: identity = this
  parent: identity = this
  viewer: identity = (this | (parent, viewer)) ! banned
  banned: identity = this
";

fn fixture(name: &str) -> TestResult<NamespaceDocument> {
    let json = match name {
        "file" => include_str!("../../sungma/tests/fixtures/namespaces/file.json"),
        _ => include_str!("../../sungma/tests/fixtures/namespaces/folder.json"),
    };
    Ok(namespace::parse(json)?)
}

#[test]
fn a_refused_document_shows_one_error_per_line() -> TestResult {
    let refusal = schema::parse("namespace: t\n  a = x\n  b = y\n")
        .err()
        .ok_or("parsed")?;
    assert_eq!(
        refusal.to_string(),
        "line 2, column 3: namespace 't', relation 'a': relation 'a' references 'x', \
         which the namespace doesn't declare\n\
         line 3, column 3: namespace 't', relation 'b': relation 'b' references 'y', \
         which the namespace doesn't declare"
    );
    Ok(())
}

#[test]
fn a_theory_parses_to_its_namespaces_under_their_full_names() -> TestResult {
    let documents = parsed(DRIVE)?;
    let names: Vec<_> = documents.iter().map(|d| d.namespace.as_str()).collect();
    assert_eq!(names, ["drive.file", "drive.folder"]);
    for (document, fixture) in documents.iter().zip([fixture("file")?, fixture("folder")?]) {
        assert_eq!(sorted(&document.relations), sorted(&fixture.relations));
    }
    Ok(())
}

#[test]
fn without_a_theory_names_are_full() -> TestResult {
    let documents = parsed("namespace: drive.file\n  owner: identity = this\nnamespace: folder\n")?;
    let names: Vec<_> = documents.iter().map(|d| d.namespace.as_str()).collect();
    assert_eq!(names, ["drive.file", "folder"]);
    Ok(())
}

#[test]
fn one_namespace_without_a_theory_is_a_namespace_document() -> TestResult {
    let file = fixture("file")?;
    let text = print(None, std::slice::from_ref(&file))?;
    let document = one(&text)?;
    assert_eq!(document.namespace, file.namespace);
    assert_eq!(sorted(&document.relations), sorted(&file.relations));
    Ok(())
}

#[test]
fn the_theory_prefixes_every_header() -> TestResult {
    let documents = parsed("theory: a.b\nnamespace: c.d\nnamespace: e\n")?;
    let names: Vec<_> = documents.iter().map(|d| d.namespace.as_str()).collect();
    assert_eq!(names, ["a.b.c.d", "a.b.e"]);
    Ok(())
}

#[test]
fn a_namespace_without_relations_is_empty() -> TestResult {
    let document = one("namespace: user")?;
    assert_eq!(document.relations.relations().count(), 0);
    Ok(())
}

#[test]
fn a_rewrite_can_start_on_the_next_line_and_wrap() -> TestResult {
    let one_line = one("namespace: t\n  a: identity = this\n  r: identity = this | a ! a\n")?;
    let cases = [
        "namespace: t\n  a: identity = this\n  r: identity\n    = this | a ! a\n",
        "namespace: t\n  a: identity = this\n  r: identity =\n    this\n    | a\n    ! a\n",
        "namespace: t a: identity = this r: identity = this | a ! a",
        "namespace:t\r\n\ta: identity=this\r\n\tr: identity=this|a!a",
    ];
    for text in cases {
        assert_eq!(
            sorted(&one(text)?.relations),
            sorted(&one_line.relations),
            "{text:?}"
        );
    }
    Ok(())
}

#[test]
fn comments_change_nothing() -> TestResult {
    let plain = parsed(DRIVE)?;
    let commented = DRIVE
        .replace(
            "\nnamespace: folder",
            "// folders\nnamespace: folder // and more\n",
        )
        .replace(
            "banned: identity = this\n",
            "banned: identity = this // é \u{202e} //\n",
        )
        .replace(
            "editor: identity = this | owner",
            "editor: identity = this // first\n    | owner",
        );
    let commented = parsed(&format!("// top\n{commented}// last"))?;
    for (one, other) in plain.iter().zip(&commented) {
        assert_eq!(one.namespace, other.namespace);
        assert_eq!(sorted(&one.relations), sorted(&other.relations));
    }
    Ok(())
}

#[test]
fn namespace_and_theory_are_refused_as_relation_names() -> TestResult {
    for (text, name) in [
        ("namespace: t\n  a: identity\n  theory = a\n", "theory"),
        (
            "namespace: t\n  a: identity\n  Namespace = a\n",
            "Namespace",
        ),
        ("namespace: t\n  THEORY: identity\n", "THEORY"),
        ("namespace: t\n  a: identity\n  r = a | theory\n", "theory"),
    ] {
        let error = only(text)?;
        assert!(
            matches!(error.kind, ErrorKind::Name(NameError::Reserved(_))),
            "{text}: {error}"
        );
        assert!(error.to_string().contains(name), "{error}");
    }
    Ok(())
}

#[test]
fn namespace_and_theory_stay_namespace_names_and_constraints() -> TestResult {
    let documents = parsed(
        "theory: sungma\nnamespace: namespace\n  parent: theory, namespace#parent\nnamespace: theory\n",
    )?;
    let names: Vec<_> = documents.iter().map(|d| d.namespace.as_str()).collect();
    assert_eq!(names, ["sungma.namespace", "sungma.theory"]);
    let parent = relation("parent");
    let constraints: Vec<_> = nth(&documents, 0)?
        .relations
        .constraints(&parent)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(constraints, ["sungma.theory", "sungma.namespace#parent"]);
    Ok(())
}

/// A relation can't be named `namespace`, so `namespace:` always opens a
/// namespace, even where a constraint list could go on.
#[test]
fn namespace_colon_is_always_a_header() -> TestResult {
    let documents = parsed("namespace: doc\n  owner: identity\n  namespace: user\n")?;
    let names: Vec<_> = documents.iter().map(|d| d.namespace.as_str()).collect();
    assert_eq!(names, ["doc", "user"]);
    let error = only("namespace: doc\n  owner:\n  namespace: user\n")?;
    assert_eq!(error.relation.as_deref(), Some("owner"));
    assert_eq!(error.place, Some(Place { line: 3, column: 3 }));
    assert_eq!(
        error.kind.to_string(),
        "expected a constraint, found 'namespace'"
    );
    Ok(())
}

#[test]
fn what_isnt_in_the_grammar_is_refused() -> TestResult {
    let cases = [
        ("namespace: t\n  r = \"this\"", 2, 7, "'\"'"),
        ("namespace: t\n  r = 'this'", 2, 7, "'''"),
        ("namespace: t\n  r = 1", 2, 7, "'1'"),
        ("namespace: t\n  r: identity = this # comment", 2, 22, "'#'"),
        ("namespace: t\n  r: identity = this / comment", 2, 22, "'/'"),
        ("namespace: t\n  r: identity / comment", 2, 15, "'/'"),
        ("namespace: t\n  r = é", 2, 7, "'é'"),
        ("namespace: t\n  r = \0", 2, 7, "'\\u{0000}'"),
    ];
    for (text, line, column, found) in cases {
        let error = only(text)?;
        assert_eq!(error.place, Some(Place { line, column }), "{text:?}");
        assert!(
            error.kind.to_string().ends_with(&format!("found {found}")),
            "{text:?}: {error}"
        );
    }
    Ok(())
}

#[test]
fn a_byte_order_mark_is_refused() -> TestResult {
    let error = only("\u{feff}namespace: t\n")?;
    assert!(matches!(error.kind, ErrorKind::ByteOrderMark), "{error}");
    assert_eq!(error.place, None);
    Ok(())
}

#[test]
fn a_document_declares_at_least_one_namespace() -> TestResult {
    for text in ["", "  \n", "// only a comment", "theory: t\n"] {
        let error = only(text)?;
        assert!(matches!(error.kind, ErrorKind::NoNamespace), "{text:?}");
    }
    Ok(())
}

#[test]
fn relations_belong_to_a_namespace() -> TestResult {
    let error = only("theory: t\n  r: identity = this\nnamespace: n\n")?;
    assert_eq!(error.namespace, None);
    assert_eq!(error.place, Some(Place { line: 2, column: 3 }));
    assert_eq!(
        error.kind.to_string(),
        "expected 'namespace:' or the end, found 'r'"
    );
    Ok(())
}

#[test]
fn the_theory_comes_first() -> TestResult {
    let error = only("namespace: n\n  r: identity = this\ntheory: t\n")?;
    assert_eq!(error.relation.as_deref(), Some("theory"));
    assert_eq!(error.kind.to_string(), "'theory' is reserved");
    Ok(())
}

#[test]
fn a_namespace_name_is_written_without_spaces() -> TestResult {
    let cases = [
        (
            "namespace: a .b",
            1,
            14,
            "expected a relation, 'namespace:' or the end, found '.'",
        ),
        ("namespace: a. b", 1, 12, "is not a valid name"),
        ("namespace: .a", 1, 12, "is not a valid name"),
        ("namespace: a..b", 1, 12, "is not a valid name"),
        ("namespace: 1a", 1, 12, "'1a' is not a valid name"),
        (
            "namespace:",
            1,
            11,
            "expected a namespace name, found the end",
        ),
        (
            "theory: a b",
            1,
            11,
            "expected 'namespace:' or the end, found 'b'",
        ),
    ];
    for (text, line, column, message) in cases {
        let error = refused(text)?.into_iter().next().ok_or("no error")?;
        assert_eq!(
            error.place,
            Some(Place { line, column }),
            "{text:?}: {error}"
        );
        assert!(error.to_string().contains(message), "{text:?}: {error}");
    }
    Ok(())
}

#[test]
fn identity_is_reserved_as_a_namespace_name_as_in_json() -> TestResult {
    let error = only("namespace: identity\n  owner: identity\n")?;
    assert_eq!(
        error.place,
        Some(Place {
            line: 1,
            column: 12
        })
    );
    let Problems(json) =
        namespace::parse(r#"{ "identity": { "owner": { "constraints": ["identity"] } } }"#)
            .err()
            .ok_or("identity isn't reserved")?;
    let [json] = json.as_slice() else {
        return Err(format!("expected one error, got {json:?}").into());
    };
    assert_eq!(error.kind.to_string(), json.kind.to_string());
    assert!(
        matches!(error.kind, ErrorKind::Name(NameError::Reserved(_))),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_namespace_declared_twice_is_refused() -> TestResult {
    let cases = [
        "namespace: a\nnamespace: b\nnamespace: a\n",
        "theory: t\nnamespace: a\nnamespace: a\n",
    ];
    for text in cases {
        let error = only(text)?;
        assert_eq!(error.place.map(|place| place.line), Some(3), "{text:?}");
        assert!(
            matches!(error.kind, ErrorKind::DuplicateNamespace(_)),
            "{text:?}: {error}"
        );
    }
    Ok(())
}

#[test]
fn one_bad_namespace_refuses_the_document() -> TestResult {
    let text = format!("{DRIVE}\nnamespace: other\n  r = undeclared\n");
    let error = only(&text)?;
    assert_eq!(error.namespace.as_deref(), Some("drive.other"));
    assert_eq!(error.relation.as_deref(), Some("r"));
    assert_eq!(
        error.place,
        Some(Place {
            line: 19,
            column: 3
        })
    );
    assert!(
        matches!(
            error.kind,
            ErrorKind::Namespace(NamespaceError::DanglingReference { .. })
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn namespace_checks_apply_to_each_namespace() -> TestResult {
    let errors = refused(
        "namespace: a\n  r = s\n  s = r\nnamespace: b\n  r: identity = this\n  r: identity = this\n",
    )?;
    let [a, b] = errors.as_slice() else {
        let kinds: Vec<_> = errors.iter().map(|error| error.kind.to_string()).collect();
        return Err(format!("expected two errors, got {kinds:?}").into());
    };
    assert_eq!(a.namespace.as_deref(), Some("a"));
    assert!(matches!(
        a.kind,
        ErrorKind::Namespace(NamespaceError::RewriteCycle { .. })
    ));
    assert_eq!(b.namespace.as_deref(), Some("b"));
    assert_eq!(b.place, Some(Place { line: 6, column: 3 }));
    assert!(matches!(
        b.kind,
        ErrorKind::Namespace(NamespaceError::DuplicateRelation(_))
    ));
    Ok(())
}

// Errors.

#[test]
fn every_problem_is_reported_in_document_order_once() -> TestResult {
    let text = "namespace: t
  a: identity = this |
  b: identity = this
  c: identity = this )
  d = undeclared
  e: identity = (this
  f: identity = this
";
    let errors = refused(text)?;
    let places: Vec<_> = errors
        .iter()
        .map(|error| (error.relation.clone(), error.place.map(|place| place.line)))
        .collect();
    assert_eq!(
        places,
        [
            (Some("a".to_owned()), Some(3)),
            (Some("c".to_owned()), Some(4)),
            (Some("d".to_owned()), Some(5)),
            (Some("e".to_owned()), Some(7)),
        ],
        "{errors:?}"
    );
    Ok(())
}

#[test]
fn a_relation_whose_rewrite_fails_is_still_declared() -> TestResult {
    let error = only("namespace: t\n  a: identity = this (\n  b = a\n")?;
    assert_eq!(error.relation.as_deref(), Some("a"));
    Ok(())
}

#[test]
fn errors_stop_at_the_cap() -> TestResult {
    let relations: String = (0..MAX_ERRORS + 5)
        .map(|i| format!("  r{i} = undeclared\n"))
        .collect();
    let errors = refused(&format!("namespace: t\n{relations}"))?;
    assert_eq!(errors.len(), MAX_ERRORS + 1);
    let [.., penultimate, last] = errors.as_slice() else {
        return Err("fewer than two errors".into());
    };
    assert!(matches!(last.kind, ErrorKind::TooManyErrors));
    assert_eq!(penultimate.relation.as_deref(), Some("r49"));
    Ok(())
}

#[test]
fn errors_at_the_cap_are_all_reported() -> TestResult {
    let relations: String = (0..MAX_ERRORS)
        .map(|i| format!("  r{i} = undeclared\n"))
        .collect();
    let errors = refused(&format!("namespace: t\n{relations}"))?;
    assert_eq!(errors.len(), MAX_ERRORS);
    assert!(
        errors
            .iter()
            .all(|error| !matches!(error.kind, ErrorKind::TooManyErrors))
    );
    Ok(())
}

#[test]
fn errors_name_their_place() -> TestResult {
    let error = only("namespace: t\n  // é\n  r = é")?;
    assert_eq!(
        error.to_string(),
        "line 3, column 7: namespace 't', relation 'r': \
         expected 'this', a relation name or '(', found 'é'"
    );
    let error = only("namespace: t\n  r: identity = this\n  r: identity = this")?;
    assert_eq!(
        error.to_string(),
        "line 3, column 3: namespace 't', relation 'r': relation 'r' is declared more than once"
    );
    let error = only("theory: t\nnamespace: a\nnamespace: a")?;
    assert_eq!(
        error.to_string(),
        "line 3, column 1: namespace 't.a': namespace 't.a' is declared twice"
    );
    let error = only("\u{feff}")?;
    assert_eq!(
        error.to_string(),
        "a document doesn't start with a byte-order mark"
    );
    Ok(())
}

#[test]
fn columns_count_characters_on_their_line() -> TestResult {
    let error = only("namespace: t\n  a: identity = this // ü ü\n  r: identity = this | ü")?;
    assert_eq!(
        error.place,
        Some(Place {
            line: 3,
            column: 24
        })
    );
    let error = only("namespace: t\n  é: identity")?;
    assert_eq!(error.place, Some(Place { line: 2, column: 3 }));
    let places: Vec<_> = refused("namespace: t\n  r: é, ü")?
        .iter()
        .map(|error| error.place)
        .collect();
    assert_eq!(
        places,
        [
            Some(Place { line: 2, column: 6 }),
            Some(Place { line: 2, column: 9 })
        ]
    );
    let error = only("namespace: t\n  r: identity = this\n    | this\n    ! ü")?;
    assert_eq!(error.place, Some(Place { line: 4, column: 7 }));
    Ok(())
}

#[test]
fn an_error_quotes_a_bounded_and_escaped_cut() -> TestResult {
    let long = "n".repeat(300);
    let error = only(&format!("namespace: t\n  r = {long}"))?;
    assert!(error.to_string().len() < 200, "{error}");
    let error = only("namespace: t\n  r = \u{202e}")?;
    assert!(error.to_string().contains("u{202e}"), "{error}");
    Ok(())
}

// Limits.

#[test]
fn each_limit_holds_at_its_value_and_breaks_one_past_it() -> TestResult {
    let relations = |count: usize| -> String {
        let relations: String = (0..count)
            .map(|i| format!("  r{i}: identity = this\n"))
            .collect();
        format!("namespace: t\n{relations}")
    };
    one(&relations(MAX_RELATIONS))?;
    let error = only(&relations(MAX_RELATIONS + 1))?;
    assert!(
        matches!(error.kind, ErrorKind::TooManyRelations(count) if count == MAX_RELATIONS + 1),
        "{error}"
    );
    assert_eq!(error.place, Some(Place { line: 1, column: 1 }));

    // A rule of exactly `bytes`: `this`, runs of ` | this`, and a last
    // relation whose name makes up the rest. Each text declares that
    // relation and the rule.
    let rule = |bytes: usize| {
        let runs = (bytes - 4 - 3 - 1) / 7;
        let last = "n".repeat(bytes - 4 - 3 - 7 * runs);
        let rule = format!("this{} | {last}", " | this".repeat(runs));
        assert_eq!(rule.len(), bytes);
        (
            format!("namespace: t\n  {last}: identity = this\n  r: identity = "),
            rule,
        )
    };
    for bytes in [MAX_EXPRESSION_BYTES - 1, MAX_EXPRESSION_BYTES] {
        let (head, rule) = rule(bytes);
        one(&format!("{head}{rule}\n  // a comment after the rule\n"))?;
    }
    // The rule is measured from its first token to its last, so a comment
    // inside it counts.
    let (head, full) = rule(MAX_EXPRESSION_BYTES);
    let commented = full.replacen(" | ", " // c\n | ", 1);
    assert!(matches!(
        only(&format!("{head}{commented}"))?.kind,
        ErrorKind::ExpressionTooLong
    ));
    let (head, rule) = rule(MAX_EXPRESSION_BYTES + 1);
    let error = only(&format!("{head}{rule}"))?;
    assert!(
        matches!(error.kind, ErrorKind::ExpressionTooLong),
        "{error}"
    );
    assert_eq!(
        error.place,
        Some(Place {
            line: 3,
            column: 17
        })
    );

    let name = "n".repeat(MAX_NAMESPACE_BYTES - 2);
    one(&format!("theory: t\nnamespace: {name}"))?;
    let error = only(&format!("theory: tt\nnamespace: {name}"))?;
    assert!(
        matches!(error.kind, ErrorKind::Name(NameError::TooLong(..))),
        "{error}"
    );

    let filler = "// .\n".repeat(MAX_DOCUMENT_BYTES / 5);
    let text = format!("{filler}namespace: t\n");
    assert!(text.len() > MAX_DOCUMENT_BYTES);
    assert!(matches!(only(&text)?.kind, ErrorKind::TooLarge));
    let text = format!("{}namespace: t", " ".repeat(MAX_DOCUMENT_BYTES - 12));
    assert_eq!(text.len(), MAX_DOCUMENT_BYTES);
    one(&text)?;
    Ok(())
}

#[test]
fn parentheses_nest_at_most_max_depth() -> TestResult {
    let nested = |depth: usize| format!("{}this{}", "(".repeat(depth), ")".repeat(depth));
    one(&format!(
        "namespace: t\n  r: identity = {}",
        nested(MAX_REWRITE_DEPTH)
    ))?;
    let error = only(&format!(
        "namespace: t\n  r: identity = {}",
        nested(MAX_REWRITE_DEPTH + 1)
    ))?;
    assert!(
        matches!(error.kind, ErrorKind::TooManyParentheses),
        "{error}"
    );
    let column = "  r: identity = ".len() + MAX_REWRITE_DEPTH + 1;
    assert_eq!(error.place, Some(Place { line: 2, column }));
    Ok(())
}

// Hostile input.

#[test]
fn far_more_relations_than_the_limit_are_refused() -> TestResult {
    let relations: String = (0..20 * MAX_RELATIONS)
        .map(|i| format!("r{i}=r{} ", i + 1))
        .collect();
    let error = only(&format!("namespace: t {relations}"))?;
    assert!(
        matches!(error.kind, ErrorKind::TooManyRelations(_)),
        "{error}"
    );
    Ok(())
}

#[test]
fn the_longest_chain_of_relations_is_checked() -> TestResult {
    let relations: String = (0..MAX_RELATIONS)
        .map(|i| {
            if i + 1 == MAX_RELATIONS {
                format!("  r{i}: identity = this\n")
            } else {
                format!("  r{i} = r{}\n", i + 1)
            }
        })
        .collect();
    one(&format!("namespace: t\n{relations}"))?;
    Ok(())
}

// Printing.

#[test]
fn the_printer_writes_the_canonical_form() -> TestResult {
    let documents = parsed(DRIVE)?;
    let mut reversed = parsed(DRIVE)?;
    reversed.reverse();
    let expected = "theory: drive

namespace: file
  auditor: identity = this & viewer
  banned: identity
  editor: identity = this | owner
  owner: identity
  parent: identity
  viewer: identity = (this | editor | (parent, viewer)) ! banned

namespace: folder
  banned: identity
  owner: identity
  parent: identity
  viewer: identity = (this | (parent, viewer)) ! banned
";
    assert_eq!(print(Some("drive"), &documents), Ok(expected.to_owned()));
    assert_eq!(print(Some("drive"), &reversed), Ok(expected.to_owned()));
    let full = print(None, &documents)?;
    assert!(full.starts_with("namespace: drive.file\n"), "{full}");
    assert!(full.contains("\n\nnamespace: drive.folder\n"), "{full}");
    let empty = parsed("namespace: user")?;
    assert_eq!(print(None, &empty), Ok("namespace: user\n".to_owned()));
    Ok(())
}

#[test]
fn the_printer_refuses_caller_defects() -> TestResult {
    let documents = parsed(DRIVE)?;
    assert_eq!(print(None, &[]), Err(PrintError::NoNamespace));
    assert_eq!(
        print(Some("drives"), &documents),
        Err(PrintError::OutsideTheory("drive.file".to_owned()))
    );
    assert_eq!(
        print(Some("driv"), &documents),
        Err(PrintError::OutsideTheory("drive.file".to_owned()))
    );
    assert!(matches!(
        print(Some("bad name"), &documents),
        Err(PrintError::Name(_))
    ));
    let mut twice = parsed(DRIVE)?;
    twice.extend(parsed(DRIVE)?);
    assert_eq!(
        print(Some("drive"), &twice),
        Err(PrintError::DuplicateNamespace("drive.file".to_owned()))
    );
    let one_operand = NamespaceDocument {
        namespace: namespace_name("t"),
        relations: Namespace::new(vec![(
            relation("r"),
            Union(nonempty![This]),
            vec![Constraint::Identity],
        )])?,
    };
    assert_eq!(print(None, &[one_operand]), Err(PrintError::OneOperand));
    let bad_namespace = NamespaceDocument {
        namespace: namespace_name("a..b"),
        relations: Namespace::new(vec![])?,
    };
    assert!(matches!(
        print(None, &[bad_namespace]),
        Err(PrintError::Name(_))
    ));
    Ok(())
}

// Round trips, and the oracle on generated expressions.

const TOKENS: [&str; 12] = [
    "this", "r0", "r1", "r2", "(", ")", ",", "|", "&", "!", " ", "\n",
];

proptest! {
    /// Expression text built from the grammar's tokens is accepted by the
    /// schema language exactly when the JSON form accepts it, as the same
    /// tree, and an accepted one prints and parses back equal.
    #[test]
    fn the_schema_language_reads_expressions_as_json_does(
        tokens in vec(proptest::sample::select(TOKENS.to_vec()), 1..40),
    ) {
        let expression = tokens.concat();
        let json = format!(
            r#"{{ "t": {{ "r": {}, "r0": {{ "constraints": ["identity"] }}, "r1": {{ "constraints": ["identity"] }}, "r2": {{ "constraints": ["identity"] }} }} }}"#,
            value(&expression.replace('\n', " "))
        );
        let text = format!(
            "namespace: t\n  r0: identity\n  r1: identity\n  r2: identity\n{}{expression}",
            signature(&expression)
        );
        match (namespace::parse(&json), schema::parse(&text)) {
            (Ok(json), Ok(documents)) => {
                let document = documents.into_iter().next().ok_or_else(|| fail("no namespace"))?;
                prop_assert_eq!(sorted(&document.relations), sorted(&json.relations));
                let printed = print(None, std::slice::from_ref(&document))?;
                let again = one(&printed).map_err(fail)?;
                prop_assert_eq!(sorted(&again.relations), sorted(&document.relations));
                prop_assert_eq!(print(None, &[again]), Ok(printed));
            }
            (Err(_), Err(_)) => {}
            (json, schema) => {
                return Err(TestCaseError::fail(format!("{expression:?}: {json:?} {schema:?}")));
            }
        }
    }

    /// The parser never panics, whatever text it is given.
    #[test]
    fn any_text_is_parsed_or_refused(text in any::<String>()) {
        let _ = schema::parse(&text);
    }

    /// The parser never panics on near-schema text.
    #[test]
    fn any_near_schema_text_is_parsed_or_refused(
        text in r"(theory|namespace|this|[:=.,()|&!/ \n#rt0-9])*",
    ) {
        if let Ok(documents) = schema::parse(&text) {
            let printed = print(None, &documents)?;
            let again = parsed(&printed).map_err(fail)?;
            prop_assert_eq!(print(None, &again), Ok(printed));
        }
    }
}

// Review findings, each pinned before its fix.

#[test]
fn a_long_chain_of_exclusions_is_refused_without_a_crash() -> TestResult {
    let chain = vec!["b"; 300_000].join("!");
    let error = only(&format!(
        "namespace: t\n  b: identity = this\n  a = {chain}"
    ))?;
    assert!(
        matches!(error.kind, ErrorKind::ExpressionTooLong),
        "{error}"
    );
    Ok(())
}

#[test]
fn the_printer_refuses_a_document_past_the_size_limit() -> TestResult {
    // Each rewrite prints at the expression limit, at twice the bytes it's
    // written in.
    let dense = vec!["b"; 1024].join("|");
    let relations: String = (0..400).map(|i| format!("r{i}={dense}\n")).collect();
    let namespace = |name: &str| format!("namespace: {name}\nb: identity=this\n{relations}");
    let text = format!("{}{}{}", namespace("s"), namespace("t"), namespace("u"));
    assert!(text.len() < MAX_DOCUMENT_BYTES);
    let documents = parsed(&text)?;
    assert_eq!(print(None, &documents), Err(PrintError::TooLarge));
    Ok(())
}

#[test]
fn a_namespace_writes_at_most_max_relations_declarations() -> TestResult {
    let text = format!("namespace: t\n{}", "  a = !\n".repeat(MAX_RELATIONS + 1));
    let error = only(&text)?;
    assert!(
        matches!(error.kind, ErrorKind::TooManyRelations(count) if count == MAX_RELATIONS + 1),
        "{error}"
    );
    Ok(())
}

#[test]
fn the_end_after_a_trailing_comment_is_at_the_end_of_its_line() -> TestResult {
    let error = only("namespace: t\n  r = // note")?;
    assert_eq!(
        error.place,
        Some(Place {
            line: 2,
            column: 14
        })
    );
    Ok(())
}

#[test]
fn a_rewrite_left_open_doesnt_swallow_what_comes_next() -> TestResult {
    for text in [
        "namespace: a\n  r: identity = this |\nnamespace: b\n  r: identity = this",
        "namespace: a\n  r: identity = this |\n  b: identity = this\n  c = b",
        "namespace: a\n  r: identity = this !\n  s: identity = this",
    ] {
        let error = only(text)?;
        assert_eq!(error.place.map(|place| place.line), Some(3), "{text:?}");
        assert_eq!(error.relation.as_deref(), Some("r"), "{text:?}");
    }
    Ok(())
}

#[test]
fn a_bad_theory_name_is_reported_once() -> TestResult {
    let error = only("theory: a..b\nnamespace: c\nnamespace: d\n")?;
    assert_eq!(error.place, Some(Place { line: 1, column: 9 }));
    Ok(())
}

#[test]
fn a_namespace_named_in_full_under_its_theory_is_the_same_namespace() -> TestResult {
    let error = only("theory: t\nnamespace: a\nnamespace: t.a\n")?;
    assert!(
        matches!(error.kind, ErrorKind::DuplicateNamespace(_)),
        "{error}"
    );
    let documents = parsed("theory: t\nnamespace: t.b\n")?;
    assert_eq!(nth(&documents, 0)?.namespace.as_str(), "t.b");
    Ok(())
}

#[test]
fn an_unclosed_parenthesis_doesnt_swallow_the_next_relation() -> TestResult {
    for text in [
        "namespace: x\n  b: identity = this\n  r = (b\n  a: identity = this\n  c = a\n",
        "namespace: x\n  b: identity = this\n  r = (b,\n  a: identity = this\n  c = a\n",
    ] {
        let error = only(text)?;
        assert_eq!(error.relation.as_deref(), Some("r"), "{text:?}");
    }
    Ok(())
}

#[test]
fn namespaces_missing_their_names_arent_duplicates() -> TestResult {
    let errors = refused("namespace: =\nnamespace: =\n")?;
    assert!(
        errors
            .iter()
            .all(|error| !matches!(error.kind, ErrorKind::DuplicateNamespace(_))),
        "{errors:?}"
    );
    Ok(())
}

#[test]
fn a_missing_name_doesnt_take_the_next_lines_keyword() -> TestResult {
    for (text, found) in [
        (
            "theory:\nnamespace: x\n  a: identity = this\n",
            "'namespace'",
        ),
        ("namespace:\n  owner: identity = this\n", "'owner'"),
    ] {
        let error = only(text)?;
        assert_eq!(
            error.kind.to_string(),
            format!("expected a namespace name, found {found}"),
            "{text:?}"
        );
    }
    Ok(())
}

#[test]
fn the_printer_refuses_a_rule_that_prints_past_the_limit() -> TestResult {
    let dense = vec!["b"; 2048].join("|");
    let documents = parsed(&format!(
        "namespace: t\n  b: identity = this\n  r = {dense}"
    ))?;
    assert_eq!(print(None, &documents), Err(PrintError::ExpressionTooLong));
    Ok(())
}

#[test]
fn a_malformed_namespace_name_is_one_name_error() -> TestResult {
    for (text, written) in [
        ("namespace: 1abc\n  owner: identity = this\n", "1abc"),
        ("namespace: my-ns\n  r: identity = this\n", "my-ns"),
    ] {
        let error = only(text)?;
        assert_eq!(
            error.place,
            Some(Place {
                line: 1,
                column: 12
            }),
            "{text:?}"
        );
        assert!(
            matches!(&error.kind, ErrorKind::Name(_) if error.to_string().contains(written)),
            "{text:?}: {error}"
        );
    }
    Ok(())
}

// The final mutation run's survivors, each pinned.

/// A rule that prints as exactly `bytes`: `this`, runs of ` | this`, and a
/// last relation whose name makes up the rest, with that relation declared.
fn rule_of(bytes: usize) -> (String, String) {
    let runs = (bytes - 4 - 3 - 1) / 7;
    let last = "n".repeat(bytes - 4 - 3 - 7 * runs);
    let rule = format!("this{} | {last}", " | this".repeat(runs));
    assert_eq!(rule.len(), bytes);
    (format!("  {last}: identity\n"), rule)
}

#[test]
fn errors_from_a_later_namespace_count_toward_the_cap() -> TestResult {
    let first: String = (0..MAX_ERRORS)
        .map(|i| format!("  r{i} = undeclared\n"))
        .collect();
    let text = format!("namespace: a\n{first}namespace: b\n  r = undeclared\n");
    let errors = refused(&text)?;
    assert_eq!(errors.len(), MAX_ERRORS + 1);
    assert!(matches!(
        nth(&errors, MAX_ERRORS)?.kind,
        ErrorKind::TooManyErrors
    ));
    Ok(())
}

#[test]
fn a_name_still_starting_with_the_theory_prints_in_full() -> TestResult {
    let documents = parsed("theory: t\nnamespace: t.t.a\n")?;
    assert_eq!(nth(&documents, 0)?.namespace.as_str(), "t.t.a");
    let printed = print(Some("t"), &documents)?;
    assert_eq!(nth(&parsed(&printed)?, 0)?.namespace.as_str(), "t.t.a");
    Ok(())
}

#[test]
fn the_printer_writes_a_rule_exactly_at_the_limit() -> TestResult {
    let (declared, rule) = rule_of(MAX_EXPRESSION_BYTES);
    let documents = parsed(&format!("namespace: t\n{declared}  r: identity = {rule}"))?;
    print(None, &documents)?;
    Ok(())
}

#[test]
fn the_printer_writes_a_document_exactly_at_the_limit() -> TestResult {
    // Namespaces of one long rule each, then a last one whose rule makes
    // up the rest of the limit. Written as the printer writes them, so the
    // document is its own printed form. The last namespace declares every
    // name `rule_of` may end on, so its size doesn't depend on which.
    let (declared, rule) = rule_of(3000);
    let namespace = |name: &str, declared: &str, rule: &str| {
        format!("namespace: {name}\n{declared}  r: identity = {rule}\n")
    };
    let each = namespace("n0000", &declared, &rule).len() + 1;
    // Leaves the last rule between 100 bytes and one namespace more,
    // within the rule limit.
    let count = (MAX_DOCUMENT_BYTES - 200) / each;
    let body: Vec<_> = (0..count)
        .map(|i| namespace(&format!("n{i:04}"), &declared, &rule))
        .collect();
    let body = body.join("\n");
    let every: String = (1..=7)
        .map(|n| format!("  {}: identity\n", "n".repeat(n)))
        .collect();
    let room = MAX_DOCUMENT_BYTES - body.len() - 1 - namespace("z", &every, "").len();
    let (_, last_rule) = rule_of(room);
    let text = format!("{body}\n{}", namespace("z", &every, &last_rule));
    assert_eq!(text.len(), MAX_DOCUMENT_BYTES);
    let printed = print(None, &parsed(&text)?)?;
    assert_eq!(printed, text);
    Ok(())
}

// Constraints.

/// Each relation's constraints, as written with names, sorted.
fn constraints_of(document: &NamespaceDocument, name: &str) -> Vec<String> {
    let mut constraints: Vec<_> = document
        .relations
        .constraints(&relation(name))
        .iter()
        .map(ToString::to_string)
        .collect();
    constraints.sort();
    constraints
}

/// Sungma's own model, as `docs/specs/theory-documents.md` writes it.
const SUNGMA: &str = "theory: sungma

// The deployment, one resource: sungma.root:sungma
namespace: root
  owner: identity
  admin: identity = this | owner
  namespace_creator: identity, group#member = this | admin
  group_creator: identity, group#member = this | admin
  operator: identity, group#member = this | admin
  auditor: identity, group#member = this | admin
  reader: identity, group#member = this | auditor
  writer: identity, group#member = this | admin
  fact_writer: identity, group#member = this | admin
  fact_reader: identity, group#member
    = this | fact_writer | auditor
  directory_reader: identity, group#member
    = this | auditor
  access_reader = auditor

namespace: namespace
  parent: root
  protected: root
  owner: identity, group#member = this | (parent, owner) ! (protected, owner)
  admin: identity, group#member = this | owner | (parent, admin) ! (protected, admin)
  writer: identity, group#member = this | admin | (parent, writer) ! (protected, writer)
  reader: identity, group#member = this | writer | fact_reader | auditor | (parent, reader)
  fact_writer: identity, group#member
    = this | admin | (parent, fact_writer) ! (protected, fact_writer)
  fact_reader: identity, group#member
    = this | fact_writer | auditor | (parent, fact_reader)
  auditor: identity, group#member
    = this | (parent, auditor)
  access_reader = admin | auditor

namespace: relation
  parent: namespace
  writer: identity, group#member = this | (parent, fact_writer)
  reader: identity, group#member = this | writer | (parent, fact_reader)

namespace: group
  parent: root
  owner: identity, group#member = this | (parent, admin)
  member: identity, group#member
  access_reader = owner | (parent, auditor)
";

#[test]
fn sungma_s_own_model_parses_to_its_four_namespaces() -> TestResult {
    let documents = parsed(SUNGMA)?;
    let names: Vec<_> = documents.iter().map(|d| d.namespace.as_str()).collect();
    assert_eq!(
        names,
        [
            "sungma.root",
            "sungma.namespace",
            "sungma.relation",
            "sungma.group"
        ]
    );
    assert_eq!(constraints_of(nth(&documents, 0)?, "owner"), ["identity"]);
    assert_eq!(
        constraints_of(nth(&documents, 0)?, "reader"),
        ["identity", "sungma.group#member"]
    );
    assert_eq!(rewrite_of(nth(&documents, 0)?, "owner")?, This);
    assert_eq!(
        constraints_of(nth(&documents, 0)?, "access_reader"),
        [""; 0]
    );
    assert_eq!(
        constraints_of(nth(&documents, 1)?, "parent"),
        ["sungma.root"]
    );
    assert_eq!(
        constraints_of(nth(&documents, 2)?, "parent"),
        ["sungma.namespace"]
    );
    // Printed and read back, it's the same model.
    let printed = print(Some("sungma"), &documents)?;
    let again = parsed(&printed)?;
    let mut documents = documents;
    documents.sort_by(|one, other| one.namespace.cmp(&other.namespace));
    for (one, other) in documents.iter().zip(&again) {
        assert_eq!(one.namespace, other.namespace);
        assert_eq!(sorted(&one.relations), sorted(&other.relations));
        for (name, _) in one.relations.relations() {
            assert_eq!(
                constraints_of(one, name.as_str()),
                constraints_of(other, name.as_str())
            );
        }
    }
    assert_eq!(print(Some("sungma"), &again), Ok(printed));
    Ok(())
}

#[test]
fn the_theory_prefixes_constraints_but_never_identity_or_a_rewrite() -> TestResult {
    let document = one(
        "theory: t\nnamespace: a\n  r: identity, b, b#s, t.c, t.c#s\n    = this | s\n  s: identity\n",
    )?;
    assert_eq!(document.namespace.as_str(), "t.a");
    assert_eq!(
        constraints_of(&document, "r"),
        ["identity", "t.b", "t.b#s", "t.c", "t.c#s"]
    );
    assert_eq!(
        rewrite_of(&document, "r")?,
        Union(nonempty![This, Rewrite::Computed(relation("s"))])
    );
    Ok(())
}

#[test]
fn a_relation_with_constraints_and_no_rewrite_reads_this() -> TestResult {
    let document = one("namespace: t\n  owner: identity\n  viewer = owner\n")?;
    assert_eq!(rewrite_of(&document, "owner")?, This);
    assert_eq!(constraints_of(&document, "owner"), ["identity"]);
    assert_eq!(constraints_of(&document, "viewer"), [""; 0]);
    let error = only("namespace: t\n  owner = this\n")?;
    assert!(
        matches!(
            error.kind,
            ErrorKind::Namespace(NamespaceError::Unconstrained(_))
        ),
        "{error}"
    );
    let error = only("namespace: t\n  a: identity\n  owner: identity = a\n")?;
    assert!(
        matches!(
            error.kind,
            ErrorKind::Namespace(NamespaceError::ConstrainedComputed(_))
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_constraint_list_can_wrap_and_holds_no_entry_twice() -> TestResult {
    let wrapped = one("namespace: t\n  owner: identity,\n    group#member,\n    folder\n")?;
    assert_eq!(
        constraints_of(&wrapped, "owner"),
        ["folder", "group#member", "identity"]
    );
    let error = only("namespace: t\n  owner: identity, identity\n")?;
    assert!(
        matches!(
            error.kind,
            ErrorKind::Namespace(NamespaceError::DuplicateConstraint { .. })
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_malformed_constraint_list_is_refused_where_it_goes_wrong() -> TestResult {
    let error = only("namespace: t\n  owner: identity,\n")?;
    assert_eq!(error.place, Some(Place { line: 3, column: 1 }));
    assert_eq!(
        error.kind.to_string(),
        "expected a constraint, found the end"
    );
    for (text, column, kind) in [
        (
            "namespace: t\n  owner: , identity\n",
            10,
            "expected a constraint, found ','",
        ),
        (
            "namespace: t\n  owner: = this\n",
            10,
            "expected a constraint, found '='",
        ),
        (
            "namespace: t\n  owner: identity, = this\n",
            20,
            "expected a constraint, found '='",
        ),
        (
            "namespace: t\n  owner: (a)\n",
            10,
            "expected a constraint, found '('",
        ),
        (
            "namespace: t\n  owner: a b\n",
            12,
            "expected ',', '=', a relation, 'namespace:' or the end, found 'b'",
        ),
        (
            "namespace: t\n  owner: a#\n",
            10,
            "'a#' is not a valid name",
        ),
        (
            "namespace: t\n  owner: identity#member\n",
            10,
            "'identity' is reserved",
        ),
        ("namespace: t\n  owner: a#this\n", 10, "'this' is reserved"),
        (
            "namespace: t\n  owner: a..b\n",
            10,
            "'a..b' is not a valid name",
        ),
    ] {
        let error = only(text)?;
        assert_eq!(error.relation.as_deref(), Some("owner"), "{text:?}");
        assert_eq!(error.place, Some(Place { line: 2, column }), "{text:?}");
        assert!(error.kind.to_string().ends_with(kind), "{text:?}: {error}");
    }
    Ok(())
}

#[test]
fn a_bad_constraint_before_a_subjectset_constraint_is_one_error() -> TestResult {
    let errors =
        refused("namespace: group\n  member: identity\n  editor: !, group#member = this\n")?;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(nth(&errors, 0)?.relation.as_deref(), Some("editor"));
    assert_eq!(
        nth(&errors, 0)?.place,
        Some(Place {
            line: 3,
            column: 11
        })
    );
    Ok(())
}

#[test]
fn a_bad_constraint_before_a_constraint_with_its_rewrite_is_one_error() -> TestResult {
    let errors = refused(
        "namespace: t
  editor: !, member = this
",
    )?;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(nth(&errors, 0)?.relation.as_deref(), Some("editor"));
    Ok(())
}

#[test]
fn a_bad_constraint_list_ends_at_the_next_signature() -> TestResult {
    for text in [
        "namespace: t
  editor: !
  viewer: !
",
        "namespace: t
  editor: !,
  viewer: !
",
    ] {
        let errors = refused(text)?;
        let relations: Vec<_> = errors
            .iter()
            .map(|error| error.relation.as_deref())
            .collect();
        assert_eq!(relations, [Some("editor"), Some("viewer")], "{text:?}");
    }
    Ok(())
}

#[test]
fn a_constraint_signature_doesnt_take_the_next_relation() -> TestResult {
    let errors = refused("namespace: t\n  owner:\n  viewer: identity\n")?;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(nth(&errors, 0)?.relation.as_deref(), Some("owner"));
    let document = one("namespace: t\n  owner: identity\n  viewer: identity\n")?;
    assert_eq!(constraints_of(&document, "viewer"), ["identity"]);
    Ok(())
}

#[test]
fn a_reference_between_namespaces_is_checked_against_the_document() -> TestResult {
    // Either order, by constraint or by a fact-to-subjectset.
    for text in [
        "namespace: a\n  r: b#m\nnamespace: b\n  m: identity\n",
        "namespace: b\n  m: identity\nnamespace: a\n  r: b#m\n",
        "namespace: a\n  p: b\n  v = (p, m)\nnamespace: b\n  m: identity\n",
    ] {
        parsed(text)?;
    }
    let error = only("namespace: a\n  r: b#x\nnamespace: b\n  m: identity\n")?;
    assert_eq!(error.namespace.as_deref(), Some("a"));
    assert_eq!(error.place, Some(Place { line: 2, column: 3 }));
    assert_eq!(
        error.kind.to_string(),
        "relation 'r' has constraint 'b#x', whose namespace doesn't declare its relation"
    );
    let error =
        only("namespace: b\n  m: identity\nnamespace: a\n  p: b, identity\n  v = (p, x)\n")?;
    assert_eq!(error.relation.as_deref(), Some("v"));
    assert_eq!(
        error.kind.to_string(),
        "relation 'v' follows 'x', which namespace 'b' doesn't declare"
    );
    // A namespace outside the document is left to the namespace write.
    parsed("namespace: a\n  r: elsewhere#x\n  p: elsewhere\n  v = (p, x)\n")?;
    Ok(())
}

#[test]
fn the_printer_writes_constraints_sorted_under_the_theory() -> TestResult {
    let documents = parsed(
        "theory: t\nnamespace: a\n  r: t.t.b, identity, c#s, t.identity = this | s\n  s: identity\n",
    )?;
    assert_eq!(
        constraints_of(nth(&documents, 0)?, "r"),
        ["identity", "t.c#s", "t.identity", "t.t.b"]
    );
    let printed = print(Some("t"), &documents)?;
    assert_eq!(
        printed,
        "theory: t\n\nnamespace: a\n  r: c#s, identity, t.identity, t.t.b = this | s\n  s: identity\n"
    );
    let again = parsed(&printed)?;
    assert_eq!(
        constraints_of(nth(&again, 0)?, "r"),
        constraints_of(nth(&documents, 0)?, "r")
    );
    // Without a theory, names print in full.
    let printed = print(None, &documents)?;
    assert!(
        printed.contains("  r: identity, t.c#s, t.identity, t.t.b = this | s\n"),
        "{printed}"
    );
    Ok(())
}

#[test]
fn the_printer_refuses_a_constraint_outside_the_theory() -> TestResult {
    let documents = parsed("namespace: t.a\n  r: elsewhere\n")?;
    assert_eq!(
        print(Some("t"), &documents),
        Err(PrintError::OutsideTheory("elsewhere".to_owned()))
    );
    let bad = NamespaceDocument {
        namespace: namespace_name("t"),
        relations: Namespace::new(vec![(
            relation("r"),
            This,
            vec![Constraint::Subjectset(
                namespace_name("a"),
                relation("this"),
            )],
        )])?,
    };
    assert!(matches!(print(None, &[bad]), Err(PrintError::Name(_))));
    Ok(())
}
