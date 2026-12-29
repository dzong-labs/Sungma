//! Decisions, replay, and the audited Check service, against the namespaces
//! in [`common`].

mod world;

use std::time::SystemTime;

use sungma::name::SubjectName;
use sungma::{
    graph::{Fact, Subject},
    id::NamespaceId,
    non_empty::NonEmpty,
    revision::Revision,
    rewrite::Rewrite::This,
};
use sungma_check::{CheckRequest, CheckService, MemoryAuditLog, RequestContext, Verdict};
use sungma_check::{
    closure::Closure,
    decision::{Decision, Outcome, SEMANTICS, Semantics},
    replay::{Replay, replay},
};
use sungma_names::resolve;
use sungma_names::store::Pool;
use sungma_write::store::{NamespaceWrite::Retire, NamespaceWriter};
use world::{TestResult, World, head, identity, known, world};

/// `namespace:id#relation@subject`
async fn fact(world: &World, set: &str, subject: Subject) -> TestResult<Fact> {
    Ok(Fact {
        subjectset: known(world, set).await?,
        subject,
    })
}

/// `namespace:id#...`
async fn member(world: &World, text: &str) -> TestResult<Subject> {
    let resource = resolve::known(resolve::resource(world.names(), &text.parse()?).await)?
        .ok_or_else(|| format!("{text} names something never interned"))?;
    Ok(Subject::ResourceMember(resource))
}

async fn decide(world: &World, set: &str, who: &str, revision: Revision) -> TestResult<Decision> {
    let set = known(world, set).await?;
    let subject = identity(who)?;
    Ok(Closure::new(world.store(), world.store(), &set, revision)
        .decide(subject)
        .await?)
}

fn grounds(decision: &Decision) -> TestResult<&[Fact]> {
    match &decision.outcome {
        Outcome::Member { grounds } => Ok(grounds),
        Outcome::NotMember => Err("expected a member verdict".into()),
    }
}

#[tokio::test]
async fn grounds_cite_the_facts_along_the_granting_path() -> TestResult {
    let world = world().await?;
    let decision = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;

    let eng = known(&world, "group:eng#member").await?;
    let alice = identity("alice")?;
    let expected = [
        fact(
            &world,
            "file:design.md#parent",
            member(&world, "folder:specs").await?,
        )
        .await?,
        fact(
            &world,
            "folder:specs#parent",
            member(&world, "folder:root").await?,
        )
        .await?,
        fact(&world, "folder:root#viewer", Subject::Subjectset(eng)).await?,
        fact(&world, "group:eng#member", alice.clone()).await?,
    ];
    assert_eq!(grounds(&decision)?, expected);
    assert_eq!(decision.subject, alice);
    assert_eq!(decision.semantics, SEMANTICS);
    Ok(())
}

#[tokio::test]
async fn rewrite_steps_without_facts_leave_no_grounds() -> TestResult {
    let world = world().await?;
    let decision = decide(
        &world,
        "file:design.md#viewer",
        "carol",
        head(&world).await?,
    )
    .await?;
    let carol = identity("carol")?;
    // viewer → editor → owner: only the owner fact is stored.
    assert_eq!(
        grounds(&decision)?,
        [fact(&world, "file:design.md#owner", carol).await?]
    );
    Ok(())
}

#[tokio::test]
async fn intersection_cites_every_operand() -> TestResult {
    let world = world().await?;
    let decision = decide(
        &world,
        "file:design.md#auditor",
        "alice",
        head(&world).await?,
    )
    .await?;
    let alice = identity("alice")?;
    let cited = grounds(&decision)?;
    assert_eq!(
        cited.first(),
        Some(&fact(&world, "file:design.md#auditor", alice).await?)
    );
    assert_eq!(
        cited.len(),
        5,
        "the auditor fact plus the four viewer grounds"
    );
    Ok(())
}

#[tokio::test]
async fn not_member_cites_nothing() -> TestResult {
    let world = world().await?;
    let revision = head(&world).await?;
    let decision = decide(&world, "file:design.md#viewer", "bob", revision).await?;
    assert_eq!(decision.outcome, Outcome::NotMember);
    assert_eq!(decision.revision, revision);
    Ok(())
}

#[tokio::test]
async fn replay_at_the_recorded_revision_ignores_later_writes() -> TestResult {
    let world = world().await?;
    let decision = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;

    let ban = r#"[{ "namespace": "file", "resource": "design.md", "relation": "banned", "subject": { "identity": "alice" } }]"#;
    world.load_facts(ban).await?;

    let replayed = replay(&decision, world.store(), world.store()).await;
    assert_eq!(replayed?, Replay::Matches);
    let now = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;
    assert_eq!(now.outcome, Outcome::NotMember);
    Ok(())
}

#[tokio::test]
async fn replay_reads_the_namespace_versions_of_its_revision() -> TestResult {
    let world = world().await?;
    let decision = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;

    // A later version makes `viewer` only the facts stored under it.
    world
        .declare("file", "viewer", This, &["@identity"])
        .await?;

    let now = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;
    assert_eq!(now.outcome, Outcome::NotMember);
    let replayed = replay(&decision, world.store(), world.store()).await;
    assert_eq!(replayed?, Replay::Matches);
    Ok(())
}

#[tokio::test]
async fn replay_from_before_a_retirement_still_sees_its_facts() -> TestResult {
    let world = world().await?;
    let decision = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;

    let file = NamespaceId(world.intern(Pool::Namespaces, "file").await?);
    let based_on = world.latest(file).await?.ok_or("no version")?.revision();
    world
        .node()
        .writer()
        .write_namespace(file, Retire { based_on })
        .await?;

    let now = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;
    assert_eq!(now.outcome, Outcome::NotMember);
    let replayed = replay(&decision, world.store(), world.store()).await;
    assert_eq!(replayed?, Replay::Matches);
    Ok(())
}

#[tokio::test]
async fn replay_reports_the_same_verdict_on_other_grounds() -> TestResult {
    let world = world().await?;
    let healthy = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;
    // As if a failed read had sent the walk down another path.
    let mut decision = healthy.clone();
    decision.outcome = Outcome::Member {
        grounds: NonEmpty::new(grounds(&healthy)?.get(1..).ok_or("no grounds")?.to_vec())
            .ok_or("one ground")?,
    };
    let replayed = replay(&decision, world.store(), world.store()).await;
    assert_eq!(replayed?, Replay::Regrounded { now: healthy });
    Ok(())
}

#[tokio::test]
async fn replay_reports_a_semantics_change() -> TestResult {
    let world = world().await?;
    let mut decision = decide(
        &world,
        "file:design.md#viewer",
        "alice",
        head(&world).await?,
    )
    .await?;
    decision.semantics = Semantics(0);
    let replayed = replay(&decision, world.store(), world.store()).await;
    assert!(matches!(
        replayed?,
        Replay::SemanticsChanged {
            recorded: Semantics(0),
            ..
        }
    ));
    Ok(())
}

fn context(request_id: &str) -> RequestContext {
    RequestContext {
        request_id: request_id.to_owned(),
        caller: "docs-service".to_owned(),
        received_at: SystemTime::UNIX_EPOCH,
    }
}

fn request(resource: &str, relation: &str, subject: SubjectName) -> TestResult<CheckRequest> {
    Ok(CheckRequest {
        set: format!("{resource}#{relation}").parse()?,
        subject,
        zookie: None,
    })
}

fn person(name: &str) -> TestResult<SubjectName> {
    Ok(SubjectName::Identity(name.parse()?))
}

#[tokio::test]
async fn check_records_each_verdict_with_its_context() -> TestResult {
    let world = world().await?;
    let audit = MemoryAuditLog::default();
    let names = world.names();
    let service = CheckService::new(names, world.store(), world.store(), &audit);

    let viewer_request = request("file:design.md", "viewer", person("alice")?)?;
    let verdict = service.check(context("r1"), viewer_request.clone()).await?;
    let Verdict::Decided(decision) = &verdict else {
        return Err(format!("expected a decision, got {verdict:?}").into());
    };
    assert!(decision.outcome.is_member());
    assert_eq!(decision.revision, head(&world).await?);

    let records = audit.records();
    let [record] = records.as_slice() else {
        return Err(format!("expected one record, got {records:?}").into());
    };
    assert_eq!(record.context, context("r1"));
    assert_eq!(record.request, viewer_request);
    assert_eq!(record.verdict, verdict);
    Ok(())
}

#[tokio::test]
async fn check_records_unknown_names_and_failures() -> TestResult {
    let world = world().await?;
    let audit = MemoryAuditLog::default();
    let names = world.names();
    let service = CheckService::new(names, world.store(), world.store(), &audit);

    // Only namespace and relation names are interned, so an unknown one
    // ends the check before the fact store is read.
    let unknown = request("drive:design.md", "viewer", person("alice")?)?;
    let verdict = service.check(context("r1"), unknown).await?;
    assert_eq!(verdict, Verdict::Unknown);

    let undeclared = request("file:design.md", "reader", person("alice")?)?;
    let verdict = service.check(context("r1"), undeclared).await?;
    assert_eq!(verdict, Verdict::Unknown);

    // An identity or resource no fact names is judged, and not a member.
    for (resource, who) in [("file:design.md", "mallory"), ("file:nowhere.md", "alice")] {
        let request = request(resource, "viewer", person(who)?)?;
        let verdict = service.check(context("r1"), request).await?;
        assert!(
            matches!(&verdict, Verdict::Decided(decision) if !decision.outcome.is_member()),
            "{verdict:?}"
        );
    }

    let mut ahead = request("file:design.md", "viewer", person("alice")?)?;
    ahead.zookie = Some(Revision(head(&world).await?.0 + 1));
    let verdict = service.check(context("r2"), ahead).await?;
    assert!(matches!(verdict, Verdict::Failed(_)));

    let verdicts: Vec<_> = audit.records().into_iter().map(|r| r.verdict).collect();
    let [first, second, _, _, last] = verdicts.as_slice() else {
        return Err(format!("expected five verdicts, got {verdicts:?}").into());
    };
    assert_eq!([first, second], [&Verdict::Unknown, &Verdict::Unknown]);
    assert_eq!(last, &verdict);
    Ok(())
}

#[tokio::test]
async fn check_accepts_a_zookie_at_the_latest_revision() -> TestResult {
    let world = world().await?;
    let audit = MemoryAuditLog::default();
    let names = world.names();
    let service = CheckService::new(names, world.store(), world.store(), &audit);

    let mut current = request("file:design.md", "viewer", person("alice")?)?;
    current.zookie = Some(head(&world).await?);
    let verdict = service.check(context("r1"), current).await?;
    assert!(matches!(verdict, Verdict::Decided(d) if d.outcome.is_member()));
    Ok(())
}

#[tokio::test]
async fn check_accepts_a_subjectset_as_the_subject() -> TestResult {
    let world = world().await?;
    let audit = MemoryAuditLog::default();
    let names = world.names();
    let service = CheckService::new(names, world.store(), world.store(), &audit);

    let eng = SubjectName::Subjectset("group:eng#member".parse()?);
    let verdict = service
        .check(context("r1"), request("folder:root", "viewer", eng)?)
        .await?;
    assert!(matches!(verdict, Verdict::Decided(d) if d.outcome.is_member()));
    Ok(())
}
