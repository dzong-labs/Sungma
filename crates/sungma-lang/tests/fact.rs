//! Fact documents: every part under its own key, and a subject read by
//! its keys.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use serde_json::{Value, json};
use sungma::{
    graph::Subject,
    name::{
        MAX_IDENTITY_BYTES, MAX_NAMESPACE_BYTES, MAX_RELATION_BYTES, MAX_RESOURCE_ID_BYTES,
        ResourceName, SubjectsetName,
    },
};
use sungma_check::store::FactReader;
use sungma_lang::fact;
use sungma_names::resolve;
use sungma_names::{store::Dictionary, store::Pool};
use sungma_node::testkit::World;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn fail(error: impl std::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

/// The message a fact JSON document is refused with.
fn refused(json: &str) -> TestResult<String> {
    match fact::parse(json) {
        Err(error) => Ok(error.to_string()),
        Ok(_) => Err(format!("accepted: {json}").into()),
    }
}

/// A one-fact document whose subject is `subject`.
fn with_subject(subject: &str) -> String {
    format!(
        r#"[{{ "namespace": "file", "resource": "a", "relation": "owner", "subject": {subject} }}]"#
    )
}

#[tokio::test]
async fn a_subject_is_read_by_its_keys() -> TestResult {
    let world = World::new();
    let json = r#"[
        { "namespace": "file", "resource": "a", "relation": "owner",
          "subject": { "identity": "anne@example.com" } },
        { "namespace": "file", "resource": "a", "relation": "parent",
          "subject": { "namespace": "folder", "resource": "root" } },
        { "namespace": "file", "resource": "a", "relation": "viewer",
          "subject": { "namespace": "group", "resource": "eng", "relation": "member" } }
    ]"#;
    let declared = declare_all(json, &world).await?;
    world.load_facts(json).await?;
    assert_eq!(world.head().await?.0, declared + 1);
    let folder = resolve::known(resolve::resource(world.names(), &"folder:root".parse()?).await);
    assert!(folder?.is_some());
    Ok(())
}

#[test]
fn a_subject_of_no_known_shape_is_refused() -> TestResult {
    for subject in [
        r#"{}"#,
        r#"{ "identity": "alice", "namespace": "folder", "resource": "root" }"#,
        r#"{ "namespace": "folder" }"#,
        r#"{ "resource": "root" }"#,
        r#"{ "namespace": "group", "relation": "member" }"#,
        r#"{ "identity": "alice", "relation": "member" }"#,
        r#"{ "relation": "member" }"#,
    ] {
        let error = refused(&with_subject(subject))?;
        assert!(
            error.contains("a subject is an identity"),
            "{subject}: {error}"
        );
    }
    Ok(())
}

#[test]
fn a_fact_needs_every_part() -> TestResult {
    for (json, missing) in [
        (
            r#"[{ "resource": "a", "relation": "owner", "subject": { "identity": "x" } }]"#,
            "namespace",
        ),
        (
            r#"[{ "namespace": "file", "relation": "owner", "subject": { "identity": "x" } }]"#,
            "resource",
        ),
        (
            r#"[{ "namespace": "file", "resource": "a", "subject": { "identity": "x" } }]"#,
            "relation",
        ),
        (
            r#"[{ "namespace": "file", "resource": "a", "relation": "owner" }]"#,
            "subject",
        ),
    ] {
        let error = refused(json)?;
        assert!(
            error.contains(&format!("missing field `{missing}`")),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn an_unknown_key_is_refused() -> TestResult {
    let error = refused(
        r#"[{ "namespace": "file", "resource": "a", "relation": "owner", "subject": { "identity": "x" }, "note": "x" }]"#,
    )?;
    assert!(error.contains("unknown field `note`"), "{error}");
    let error = refused(&with_subject(r#"{ "identity": "x", "subject": "y" }"#))?;
    assert!(error.contains("unknown field `subject`"), "{error}");
    Ok(())
}

#[test]
fn a_key_written_twice_is_refused() -> TestResult {
    let error = refused(
        r#"[{ "namespace": "file", "namespace": "file", "resource": "a", "relation": "owner", "subject": { "identity": "x" } }]"#,
    )?;
    assert!(error.contains("duplicate field `namespace`"), "{error}");
    let error = refused(&with_subject(r#"{ "identity": "x", "identity": "y" }"#))?;
    assert!(error.contains("duplicate field `identity`"), "{error}");
    let error = refused(
        r#"[{ "namespace": "file", "namespace": "fi le", "resource": "a", "relation": "owner", "subject": { "identity": "x" } }]"#,
    )?;
    assert!(error.contains("duplicate field `namespace`"), "{error}");
    for (key, value) in [
        ("resource", r#""a""#),
        ("relation", r#""owner""#),
        ("subject", r#"{ "identity": "x" }"#),
    ] {
        // The repeated key comes before every other, so no other key has
        // been read when it repeats.
        let error = refused(&format!(
            r#"[{{ "{key}": {value}, "{key}": {value}, "namespace": "file", "resource": "a", "relation": "owner", "subject": {{ "identity": "x" }} }}]"#
        ))?;
        assert!(
            error.contains(&format!("duplicate field `{key}`")),
            "{error}"
        );
    }
    for key in ["namespace", "resource", "relation"] {
        let error = refused(&with_subject(&format!(
            r#"{{ "{key}": "x", "{key}": "x", "namespace": "g", "resource": "e", "relation": "m" }}"#
        )))?;
        assert!(
            error.contains(&format!("duplicate field `{key}`")),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn a_name_outside_the_grammar_is_refused() -> TestResult {
    let error = refused(
        r#"[{ "namespace": "fi le", "resource": "a", "relation": "owner", "subject": { "identity": "x" } }]"#,
    )?;
    assert!(error.contains("is not a valid name"), "{error}");
    let error = refused(&with_subject(
        r#"{ "namespace": "group", "resource": "eng", "relation": "this" }"#,
    ))?;
    assert!(error.contains("is reserved"), "{error}");
    Ok(())
}

#[test]
fn whitespace_in_a_resource_or_identity_is_refused() -> TestResult {
    for json in [
        r#"[{ "namespace": "file", "resource": "a b", "relation": "owner", "subject": { "identity": "x" } }]"#.to_owned(),
        with_subject(r#"{ "identity": "al ice" }"#),
        with_subject(r#"{ "namespace": "folder", "resource": "r oot" }"#),
        with_subject(r#"{ "namespace": "group", "resource": "e ng", "relation": "member" }"#),
    ] {
        let error = refused(&json)?;
        assert!(error.contains("other than printable ASCII"), "{error}");
        assert!(error.contains("line 1 column"), "{error}");
    }
    Ok(())
}

#[test]
fn an_error_carries_the_line_and_column_of_the_bad_value() -> TestResult {
    let json = "[{ \"namespace\": \"file\",
  \"resource\": \"a b\",
  \"relation\": \"owner\",
  \"subject\": { \"identity\": \"x\" } }]";
    let error = refused(json)?;
    assert!(error.contains("line 2 column"), "{error}");
    Ok(())
}

#[test]
fn an_empty_resource_or_identity_is_refused() -> TestResult {
    let error = refused(&with_subject(r#"{ "identity": "" }"#))?;
    assert!(error.contains("an identity is empty"), "{error}");
    let error = refused(&with_subject(
        r#"{ "namespace": "folder", "resource": "" }"#,
    ))?;
    assert!(error.contains("a resource is empty"), "{error}");
    Ok(())
}

/// A name never interned, or a relation no latest version declares,
/// refuses the whole document, whether the fact or its subject names it.
#[tokio::test]
async fn a_fact_naming_what_no_namespace_declares_is_refused() -> TestResult {
    let declared =
        with_subject(r#"{ "namespace": "group", "resource": "eng", "relation": "member" }"#);
    let fact = |namespace: &str, relation: &str, subject: &str| {
        format!(
            r#"{{ "namespace": "{namespace}", "resource": "a", "relation": "{relation}", "subject": {subject} }}"#
        )
    };
    let alice = r#"{ "identity": "alice" }"#;
    for (refused, error) in [
        (
            fact("file", "owenr", alice),
            "relation 'owenr' was never declared",
        ),
        (
            fact("drive", "owner", alice),
            "namespace 'drive' was never declared",
        ),
        (fact("file", "member", alice), "doesn't declare"),
        (
            fact(
                "file",
                "owner",
                r#"{ "namespace": "group", "resource": "eng", "relation": "owner" }"#,
            ),
            "doesn't declare",
        ),
    ] {
        let world = World::new();
        let head = declare_all(&declared, &world).await?;
        let declared = declared.strip_suffix(']').ok_or("no closing bracket")?;
        let json = format!("{declared}, {refused}]");
        let message = world
            .load_facts(&json)
            .await
            .err()
            .ok_or_else(|| format!("accepted: {refused}"))?
            .to_string();
        assert!(message.contains(error), "{refused}: {message}");
        assert_eq!(world.head().await?.0, head);
        for (pool, name) in [(Pool::Namespaces, "drive"), (Pool::Relations, "owenr")] {
            assert_eq!(Dictionary::lookup(world.names(), pool, name).await?, None);
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_refused_document_declares_no_facts() -> TestResult {
    let world = World::new();
    let json = r#"[
        { "namespace": "file", "resource": "a", "relation": "owner",
          "subject": { "identity": "alice" } },
        { "namespace": "file", "resource": "a", "relation": "owner",
          "subject": { "identity": "bob", "namespace": "folder", "resource": "root" } }
    ]"#;
    assert!(world.load_facts(json).await.is_err());
    assert_eq!(world.head().await?.0, 0);
    let file = resolve::known(resolve::resource(world.names(), &"file:a".parse()?).await);
    assert_eq!(file?, None);
    Ok(())
}

#[test]
fn a_fact_and_a_subject_must_be_objects() -> TestResult {
    let error = refused(r#"["file:a#owner@alice"]"#)?;
    assert!(error.contains("expected a fact"), "{error}");
    let error = refused(&with_subject(r#""alice""#))?;
    assert!(error.contains("expected a subject"), "{error}");
    Ok(())
}

#[tokio::test]
async fn one_resource_id_names_a_resource_per_namespace() -> TestResult {
    let world = loaded(
        r#"[{ "namespace": "file", "resource": "a", "relation": "owner",
        "subject": { "identity": "alice" } }]"#,
    )
    .await?;
    world.intern(Pool::Namespaces, "folder").await?;
    let alice = identity("alice");
    assert!(holds(&world, ("file", "a", "owner"), &alice).await?);
    assert!(!holds(&world, ("folder", "a", "owner"), &alice).await?);
    Ok(())
}

/// The subject of a fact, as a test writes it.
#[derive(Clone, Debug)]
enum Who {
    Identity(String),
    Resource(String, String),
    Subjectset(String, String, String),
}

impl Who {
    fn json(&self) -> Value {
        match self {
            Self::Identity(identity) => json!({ "identity": identity }),
            Self::Resource(namespace, resource) => {
                json!({ "namespace": namespace, "resource": resource })
            }
            Self::Subjectset(namespace, resource, relation) => {
                json!({ "namespace": namespace, "resource": resource, "relation": relation })
            }
        }
    }
}

fn fact_json(namespace: &str, resource: &str, relation: &str, subject: &Who) -> Value {
    json!({ "namespace": namespace, "resource": resource, "relation": relation, "subject": subject.json() })
}

/// Declares every namespace a fact or subjectset subject in the document
/// names, with each relation named under it as `this`, constrained to the
/// kinds of subject the document's facts under it name, or to identities
/// when none do, so the document's facts are declared and admitted, and
/// interns the namespace of each resource member. A namespace is declared
/// after those its constraints name. Gives how many namespaces it declared,
/// each at its own revision.
async fn declare_all(json: &str, world: &World) -> TestResult<u64> {
    let Ok(Value::Array(facts)) = serde_json::from_str(json) else {
        return Ok(0);
    };
    let mut relations: BTreeMap<&str, BTreeMap<&str, BTreeSet<String>>> = BTreeMap::new();
    for fact in &facts {
        for part in [fact, &fact["subject"]] {
            let Some(namespace) = part["namespace"].as_str() else {
                continue;
            };
            let names = relations.entry(namespace).or_default();
            if let Some(relation) = part["relation"].as_str() {
                names.entry(relation).or_default();
            }
        }
        let (Some(namespace), Some(relation)) =
            (fact["namespace"].as_str(), fact["relation"].as_str())
        else {
            continue;
        };
        let subject = &fact["subject"];
        let kind = match (subject["namespace"].as_str(), subject["relation"].as_str()) {
            (Some(namespace), Some(relation)) => format!("{namespace}#{relation}"),
            (Some(namespace), None) => namespace.to_owned(),
            _ => "identity".to_owned(),
        };
        if let Some(constraints) = relations
            .get_mut(namespace)
            .and_then(|names| names.get_mut(relation))
        {
            constraints.insert(kind);
        }
    }
    // Each namespace after every other one its subjectset constraints name.
    let mut order: Vec<&str> = Vec::new();
    while order.len() < relations.len() {
        let before = order.len();
        for (namespace, names) in &relations {
            let ready = !order.contains(namespace)
                && names.values().flatten().all(|constraint| {
                    constraint
                        .split_once('#')
                        .is_none_or(|(other, _)| other == *namespace || order.contains(&other))
                });
            if ready {
                order.push(namespace);
            }
        }
        assert!(order.len() > before, "namespaces that name each other");
    }
    let mut documents = Vec::new();
    for namespace in order {
        let names = relations.get(namespace).ok_or("an unlisted namespace")?;
        // A namespace only resource members name needs only its name.
        if names.is_empty() {
            world.intern(Pool::Namespaces, namespace).await?;
            continue;
        }
        let rules: serde_json::Map<String, Value> = names
            .iter()
            .map(|(name, constraints)| {
                let constraints: Vec<_> = if constraints.is_empty() {
                    vec!["identity".to_owned()]
                } else {
                    constraints.iter().cloned().collect()
                };
                ((*name).to_owned(), json!({ "constraints": constraints }))
            })
            .collect();
        documents.push(json!({ namespace: rules }).to_string());
    }
    let documents: Vec<&str> = documents.iter().map(String::as_str).collect();
    world.load_namespaces(&documents).await?;
    Ok(documents.len() as u64)
}

/// The document loaded into a store that declares its namespaces.
async fn loaded(json: &str) -> TestResult<World> {
    let world = World::new();
    declare_all(json, &world).await?;
    world.load_facts(json).await?;
    Ok(world)
}

fn set_name(namespace: &str, resource: &str, relation: &str) -> TestResult<SubjectsetName> {
    let resource = ResourceName::new(namespace.parse()?, resource.parse()?);
    Ok(SubjectsetName::new(resource, relation.parse()?))
}

/// Whether the store holds the fact, found under the names it was written
/// with.
async fn holds(
    world: &World,
    (namespace, resource, relation): (&str, &str, &str),
    subject: &Who,
) -> TestResult<bool> {
    let set = set_name(namespace, resource, relation)?;
    let Some(set) = resolve::known(resolve::subjectset(world.names(), &set).await)? else {
        return Ok(false);
    };
    let subject = match subject {
        Who::Identity(identity) => Some(Subject::Identity(identity.parse()?)),
        Who::Resource(namespace, resource) => {
            let name = ResourceName::new(namespace.parse()?, resource.parse()?);
            resolve::known(resolve::resource(world.names(), &name).await)?
                .map(Subject::ResourceMember)
        }
        Who::Subjectset(namespace, resource, relation) => resolve::known(
            resolve::subjectset(world.names(), &set_name(namespace, resource, relation)?).await,
        )?
        .map(Subject::Subjectset),
    };
    let Some(subject) = subject else {
        return Ok(false);
    };
    let head = world.head().await?;
    Ok(world.store().written(&set, &subject, head).await?.is_some())
}

fn identity(text: &str) -> Who {
    Who::Identity(text.to_owned())
}

#[tokio::test]
async fn an_empty_document_holds_no_facts() -> TestResult {
    let world = loaded("[]").await?;
    assert_eq!(world.head().await?.0, 0);
    Ok(())
}

#[test]
fn a_document_must_be_an_array() -> TestResult {
    for json in ["{}", r#""facts""#, "null"] {
        let error = refused(json)?;
        assert!(error.contains("expected a sequence"), "{json}: {error}");
    }
    Ok(())
}

#[test]
fn a_name_must_be_a_string() -> TestResult {
    for json in [
        r#"[{ "namespace": 5, "resource": "a", "relation": "owner", "subject": { "identity": "x" } }]"#
            .to_owned(),
        r#"[{ "namespace": "file", "resource": null, "relation": "owner", "subject": { "identity": "x" } }]"#
            .to_owned(),
        with_subject(r#"{ "identity": ["x"] }"#),
        with_subject(r#"{ "namespace": "folder", "resource": {} }"#),
    ] {
        let error = refused(&json)?;
        assert!(error.contains("invalid type"), "{json}: {error}");
    }
    Ok(())
}

#[test]
fn this_is_reserved_in_any_casing() -> TestResult {
    for relation in ["this", "This", "THIS"] {
        let fact = fact_json("file", "a", relation, &identity("x"));
        let error = refused(&json!([fact]).to_string())?;
        assert!(error.contains("is reserved"), "{relation}: {error}");
        let subject = Who::Subjectset("group".into(), "eng".into(), relation.into());
        let fact = fact_json("file", "a", "viewer", &subject);
        let error = refused(&json!([fact]).to_string())?;
        assert!(error.contains("is reserved"), "{relation}: {error}");
    }
    Ok(())
}

#[tokio::test]
async fn opaque_text_is_kept_as_written() -> TestResult {
    let texts = [
        "a:b#c@d",
        "this/is/a/path/resource-id",
        "file://myfile.md",
        r"C:\docs\a.md",
        "a+b=c>d",
        "anne@example.com",
        "!~",
    ];
    let mut documents = Vec::new();
    for text in texts {
        documents.push(fact_json("file", text, "owner", &identity(text)));
        documents.push(fact_json(
            "file",
            "a",
            "parent",
            &Who::Resource("folder".into(), text.into()),
        ));
    }
    let world = loaded(&json!(documents).to_string()).await?;
    for text in texts {
        assert!(
            holds(&world, ("file", text, "owner"), &identity(text)).await?,
            "{text}"
        );
        let folder = Who::Resource("folder".into(), text.into());
        assert!(
            holds(&world, ("file", "a", "parent"), &folder).await?,
            "{text}"
        );
    }
    Ok(())
}

#[test]
fn whitespace_of_every_kind_is_refused() -> TestResult {
    for space in [" ", "\t", "\n", "\r", "\u{a0}", "\u{2003}", "\u{3000}"] {
        let text = format!("a{space}b");
        let fact = fact_json("file", &text, "owner", &identity("x"));
        let error = refused(&json!([fact]).to_string())?;
        assert!(
            error.contains("other than printable ASCII"),
            "{text:?}: {error}"
        );
        let fact = fact_json("file", "a", "owner", &identity(&text));
        let error = refused(&json!([fact]).to_string())?;
        assert!(
            error.contains("other than printable ASCII"),
            "{text:?}: {error}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn case_is_kept() -> TestResult {
    let documents = json!([
        fact_json("file", "a", "owner", &identity("Anne")),
        fact_json("file", "a", "owner", &identity("anne")),
    ]);
    let world = loaded(&documents.to_string()).await?;
    // One revision declares `file`, and one writes both facts.
    assert_eq!(world.head().await?.0, 2);
    let owner = ("file", "a", "owner");
    assert!(holds(&world, owner, &identity("Anne")).await?);
    assert!(holds(&world, owner, &identity("anne")).await?);
    assert!(!holds(&world, owner, &identity("ANNE")).await?);
    Ok(())
}

#[tokio::test]
async fn a_resource_id_is_at_most_max_resource_id_bytes() -> TestResult {
    let resource = |len: usize| "x".repeat(len);
    let fact = fact_json(
        "file",
        &resource(MAX_RESOURCE_ID_BYTES),
        "owner",
        &identity("x"),
    );
    loaded(&json!([fact]).to_string()).await?;
    let too_long = format!("longer than {MAX_RESOURCE_ID_BYTES} bytes");
    let fact = fact_json(
        "file",
        &resource(MAX_RESOURCE_ID_BYTES + 1),
        "owner",
        &identity("x"),
    );
    let error = refused(&json!([fact]).to_string())?;
    assert!(error.contains(&too_long), "{error}");
    let subject = Who::Resource("file".into(), resource(MAX_RESOURCE_ID_BYTES + 1));
    let error = refused(&json!([fact_json("file", "a", "parent", &subject)]).to_string())?;
    assert!(error.contains(&too_long), "{error}");
    Ok(())
}

#[tokio::test]
async fn an_identity_is_at_most_max_identity_bytes() -> TestResult {
    let fact = fact_json(
        "file",
        "a",
        "owner",
        &identity(&"x".repeat(MAX_IDENTITY_BYTES)),
    );
    loaded(&json!([fact]).to_string()).await?;
    let fact = fact_json(
        "file",
        "a",
        "owner",
        &identity(&"x".repeat(MAX_IDENTITY_BYTES + 1)),
    );
    let error = refused(&json!([fact]).to_string())?;
    assert!(
        error.contains(&format!("longer than {MAX_IDENTITY_BYTES} bytes")),
        "{error}"
    );
    Ok(())
}

#[tokio::test]
async fn a_name_is_at_most_its_limit() -> TestResult {
    let name = |bytes: usize| "n".repeat(bytes);
    let (namespace, relation) = (name(MAX_NAMESPACE_BYTES), name(MAX_RELATION_BYTES));
    loaded(&json!([fact_json(&namespace, "a", &relation, &identity("x"))]).to_string()).await?;
    for (fact, max) in [
        (
            fact_json(&name(MAX_NAMESPACE_BYTES + 1), "a", "owner", &identity("x")),
            MAX_NAMESPACE_BYTES,
        ),
        (
            fact_json("file", "a", &name(MAX_RELATION_BYTES + 1), &identity("x")),
            MAX_RELATION_BYTES,
        ),
    ] {
        let error = refused(&json!([fact]).to_string())?;
        assert!(
            error.contains(&format!("longer than {max} bytes")),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn an_error_quotes_a_bounded_and_escaped_cut_of_the_text() -> TestResult {
    let long = format!("{} x", "x".repeat(100));
    let fact = fact_json("file", "a", "owner", &identity(&long));
    let error = refused(&json!([fact]).to_string())?;
    assert!(
        error.contains(&format!("'{}...'", "x".repeat(61))),
        "{error}"
    );
    let hidden = "a\u{202e}\u{200b} b";
    let fact = fact_json("file", hidden, "owner", &identity("x"));
    let error = refused(&json!([fact]).to_string())?;
    assert!(error.contains(r"a\u{202e}\u{200b} b"), "{error}");
    Ok(())
}

#[test]
fn a_deeply_nested_value_is_refused_without_a_crash() -> TestResult {
    let deep =
        |open: &str, close: &str| format!("{}{}", open.repeat(100_000), close.repeat(100_000));
    for json in [
        with_subject(&deep("[", "]")),
        with_subject(&format!(r#"{{ "identity": {} }}"#, deep("[", "]"))),
        with_subject(&deep(r#"{ "identity": "#, "}")),
        format!(r#"[{{ "namespace": {} }}]"#, deep(r#"{"a":"#, "}")),
        deep("[", "]"),
    ] {
        refused(&json)?;
    }
    Ok(())
}

#[tokio::test]
async fn a_large_document_loads_whole() -> TestResult {
    let documents: Vec<Value> = (0..100_000)
        .map(|i| {
            fact_json(
                "file",
                &format!("f{i}"),
                "owner",
                &identity(&format!("p{}", i % 97)),
            )
        })
        .collect();
    let json = json!(documents).to_string();
    let facts = fact::parse(&json)?;
    assert_eq!(facts.len(), documents.len());
    Ok(())
}

#[tokio::test]
async fn a_json_escape_is_decoded_before_the_rules_apply() -> TestResult {
    let error = refused(&with_subject(r#"{ "identity": "a\u0020b" }"#))?;
    assert!(error.contains("other than printable ASCII"), "{error}");
    let world = loaded(&with_subject(r#"{ "identity": "C:\\docs" }"#)).await?;
    assert!(holds(&world, ("file", "a", "owner"), &identity(r"C:\docs")).await?);
    let error = refused(&with_subject(r#"{ "identity": "a\u0000b" }"#))?;
    assert!(error.contains("other than printable ASCII"), "{error}");
    Ok(())
}

#[test]
fn a_raw_nul_and_a_byte_order_mark_are_refused() -> TestResult {
    refused(&with_subject("{ \"identity\": \"a\0b\" }"))?;
    refused(&format!(
        "\u{feff}{}",
        with_subject(r#"{ "identity": "x" }"#)
    ))?;
    Ok(())
}

fn name() -> impl Strategy<Value = String> {
    "[a-z_][a-z0-9_]{0,8}".prop_filter("not this", |name| !name.eq_ignore_ascii_case("this"))
}

/// An opaque resource id or identity: printable ASCII.
fn opaque() -> impl Strategy<Value = String> {
    r"[!-~]{1,20}"
}

fn who() -> impl Strategy<Value = Who> {
    prop_oneof![
        opaque().prop_map(Who::Identity),
        (name(), opaque()).prop_map(|(namespace, resource)| Who::Resource(namespace, resource)),
        (name(), opaque(), name()).prop_map(|(namespace, resource, relation)| Who::Subjectset(
            namespace, resource, relation
        )),
    ]
}

/// A fact, its subjectset subject's namespace never sorting before the
/// fact's own. The namespaces a document's subjectsets name then never name
/// each other in a cycle, so each can be written after those it names.
fn ordered_fact() -> impl Strategy<Value = (String, String, String, Who)> {
    (name(), opaque(), name(), who()).prop_map(|(namespace, resource, relation, subject)| {
        match subject {
            Who::Subjectset(other, id, set) if other < namespace => (
                other,
                resource,
                relation,
                Who::Subjectset(namespace, id, set),
            ),
            subject => (namespace, resource, relation, subject),
        }
    })
}

proptest! {
    /// Generated documents load, and each fact is found under its names.
    #[test]
    fn a_generated_document_loads_and_each_fact_is_found(
        facts in proptest::collection::vec(ordered_fact(), 1..10),
    ) {
        let documents: Vec<Value> = facts
            .iter()
            .map(|(namespace, resource, relation, subject)| fact_json(namespace, resource, relation, subject))
            .collect();
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let world = runtime.block_on(loaded(&json!(documents).to_string())).map_err(fail)?;
        for (namespace, resource, relation, subject) in &facts {
            let found = runtime
                .block_on(holds(&world, (namespace, resource, relation), subject))
                .map_err(fail)?;
            prop_assert!(found, "{namespace}:{resource}#{relation} {subject:?}");
        }
    }

    /// Arbitrary text never panics the parser, and a refused document
    /// declares no facts.
    #[test]
    fn arbitrary_text_never_panics(
        text in prop_oneof![
            any::<String>(),
            r#"[\[\]{}":, a-z0-9#@\\]{0,64}"#,
            r#"\[\{ "(namespace|resource|relation|subject|identity)": ("[a-z :]{0,4}"|\{\}|[0-9])[,}\]]{0,3}"#,
        ],
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let world = World::new();
        if runtime.block_on(world.load_facts(&text)).is_err() {
            prop_assert_eq!(runtime.block_on(world.head()).map_err(fail)?.0, 0);
        }
    }
}

#[test]
fn a_document_parses_to_named_facts_and_prints_back() -> TestResult {
    let json = json!([
        { "namespace": "file", "resource": "readme", "relation": "owner",
          "subject": { "identity": "alice" } },
        { "namespace": "folder", "resource": "root", "relation": "viewer",
          "subject": { "namespace": "group", "resource": "eng", "relation": "member" } },
        { "namespace": "file", "resource": "readme", "relation": "parent",
          "subject": { "namespace": "folder", "resource": "root" } }
    ]);
    let facts = fact::parse(&json.to_string())?;
    assert_eq!(facts.len(), 3);
    assert_eq!(
        facts.first().map(ToString::to_string).as_deref(),
        Some("file:readme#owner@alice")
    );
    assert_eq!(fact::document(&facts), json);
    Ok(())
}

#[test]
fn a_write_request_holds_add_retire_or_both() -> TestResult {
    let alice = json!({ "namespace": "file", "resource": "readme", "relation": "owner",
                        "subject": { "identity": "alice" } });
    for (body, adds, retires) in [
        (json!({ "add": [alice] }), 1, 0),
        (json!({ "retire": [alice] }), 0, 1),
        (json!({ "add": [alice], "retire": [alice, alice] }), 1, 2),
        (json!({ "add": [alice], "retire": [] }), 1, 0),
    ] {
        let request = fact::parse_write(&body.to_string())?;
        assert_eq!(
            (request.add.len(), request.retire.len()),
            (adds, retires),
            "{body}"
        );
    }
    for body in [
        json!({}),
        json!({ "add": null }),
        json!({ "add": [] }),
        json!({ "add": [], "retire": [] }),
        json!({ "add": [], "remove": [] }),
        json!({ "add": [{ "namespace": "file" }] }),
        json!([]),
    ] {
        assert!(fact::parse_write(&body.to_string()).is_err(), "{body}");
    }
    let twice = r#"{ "add": [], "add": [] }"#;
    let error = fact::parse_write(twice)
        .err()
        .ok_or("a key written twice is accepted")?;
    assert!(error.to_string().contains("duplicate"), "{error}");
    Ok(())
}

#[test]
fn a_subject_reads_in_a_fact_document_form() -> TestResult {
    #[derive(serde::Deserialize)]
    struct Holder {
        #[serde(deserialize_with = "fact::subject")]
        subject: sungma::name::SubjectName,
    }
    let held: Holder = serde_json::from_str(r#"{ "subject": { "identity": "alice" } }"#)?;
    assert_eq!(held.subject.to_string(), "alice");
    let refused = serde_json::from_str::<Holder>(r#"{ "subject": { "relation": "owner" } }"#);
    assert!(refused.is_err());
    Ok(())
}
