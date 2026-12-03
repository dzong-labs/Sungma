---
title: Sungma meets its security requirements because each is designed in and checked by tests and CI
type: note
summary: Sungma's security requirements, the threat model and trust boundaries they rest on, and the secure design and countermeasures to common weaknesses that make each hold, with the evidence for each, and the gaps still open.
status: evolving
created: 2026-12-02
cites:
  - "[[threat-model]]"
---

# Sungma meets its security requirements because each is designed in and checked by tests and CI

Sungma's assurance case sets out what Sungma guarantees, the threats it guards against, and the evidence that each guarantee holds. Sungma is a proof of concept, and the [gaps](#gaps) section names what it doesn't guarantee yet.

## Security requirements

1. A check answers `allowed` only when the facts and namespaces at its revision put the subject in the subjectset, and the answer carries the facts that prove it.
2. A check is answered at a revision at least as fresh as the one the client asks for, and a decision can be replayed at the revision it recorded.
3. A write commits whole or not at all, at one revision, and a namespace or fact document that fails validation is never stored.
4. Malformed or oversized input is refused, never a crash, and no request can make a service work without bound.
5. Author holds the identity provider's tokens on the server, signs in only users the configured provider authenticates, and refuses requests that change state from another site.
6. Secrets and tokens are never written to errors or logs.

## Threat model and trust boundaries

The [threat model](threat-model.md) names the six sources of input, how far each is trusted, and what each may control: browsers and time servers are untrusted, the identity provider is trusted only to sign users in, and client applications, the table and the host are trusted. The trust boundaries are Author's listener, which faces browsers; the Check, Read and Write listeners, which face client applications; the outbound connections to the identity provider, the time servers and the table; and the environment, which belongs to the host.

## Secure design

The design applies Saltzer and Schroeder's principles, and the requirements follow from them:

- **Fail-safe defaults** (requirements 1, 3): a subject is outside a subjectset unless a fact puts it there, a namespace that names an undeclared relation or forms a cycle is refused, a check that passes its depth limit fails rather than answering, and the services listen only on `127.0.0.1` unless told otherwise.
- **Complete mediation** (1, 2): every check evaluates the namespace and the facts at its revision; no verdict is cached across revisions.
- **Economy of mechanism** (1, 3): one evaluator, one table layout that every context reads, and one write path that stamps each write with one revision.
- **Open design** (5, 6): security rests on the identity provider's keys and Author's client secret, never on secrecy of the code. The client secret comes from the environment, never from a file in the repository.
- **Separation of privilege** (5): signing in to Author needs the provider's signed ID token, a matching `state`, the PKCE verifier and the `nonce`. Defeating one isn't enough.
- **Least privilege** (5): the browser holds only a session cookie, never a token. The container runs as an unprivileged user, and CI workflow tokens are read-only by default.
- **Least common mechanism**: Check, Read and Write are separate binaries, so a deployment exposes only the services it needs.
- **Psychological acceptability** (4): errors name the input and what was expected, so a refused document is fixed rather than worked around.
- **Allowlists for input** (4, 5): request bodies refuse unknown fields, names are checked against their grammar and length, and Author accepts only the asymmetric signing algorithms its provider advertises.

## Common weaknesses and their countermeasures

| Weakness | Countermeasure | Evidence |
| --- | --- | --- |
| Incorrect authorization (CWE-863) | One evaluator, at a revision, with the grounds for each `allowed` | Closure and decision tests, and the Kleene-logic property: `crates/sungma-check/tests/closure.rs`, `decision.rs` |
| Uncontrolled resource consumption (CWE-400, CWE-674) | Limits on body size, names, documents, expression length, rewrite nesting, subjectsets per check and rows per write; an explicit stack, not recursion, for cycle search | Limit tests in `crates/sungma/tests/namespace.rs`, `crates/sungma-lang/tests/namespace.rs` and `crates/sungma-write/tests/facts.rs` |
| Crashes on malformed input (CWE-20, CWE-248) | Production code denies `unwrap`, `expect`, `panic!` and indexing by lint, each exception marked with its reason | Seven fuzz targets with AddressSanitizer, debug assertions and overflow checks: `fuzz/`; "never panics" properties for every document parser |
| Memory corruption (CWE-787, CWE-416) | Safe Rust: the workspace denies `unsafe`, with two marked exceptions, the `adjtimex` and `clock_gettime` system calls | The workspace lints, and a CI check that every crate inherits them |
| Cross-site request forgery (CWE-352) | State changes need `HX-Request: true`; the session cookie is `SameSite=Lax` | `crates/sungma-bff/tests/bff.rs` |
| Session fixation (CWE-384) | The session id changes at sign-in | `crates/sungma-bff/tests/bff.rs` |
| Broken ID token validation (CWE-347) | Signature, issuer, audience, expiry and nonce checked; symmetric algorithms refused; same subject on refresh | `crates/sungma-bff/tests/bff.rs`, including a token signed with HS256 |
| Injection into logs and responses (CWE-117) | Quoted input capped at 64 bytes with control and bidirectional characters escaped | `crates/sungma/tests/name.rs`, `crates/sungma-lang/tests/fact.rs` |
| Hostile time servers | A majority of servers must share a range; NTS replies authenticated with AES-SIV | Clock properties in `crates/sungma-clock/src/wall.rs` and `ntp.rs`; NTS tests in `crates/sungma-clock/tests/nts.rs` |
| Vulnerable or untrusted dependencies (CWE-1104) | cargo audit on both lockfiles, cargo-deny, Dependabot, actions pinned by SHA | CI's `audit` and `deny` jobs |

## Gaps

- Check, Read and Write don't authenticate their callers. [Roadmap](../roadmap.md) item 19 adds it; until then they must be reachable only from trusted clients.
- The model can grant more than its author meant: [#249](https://github.com/dzong-labs/Sungma/issues/249), [#250](https://github.com/dzong-labs/Sungma/issues/250) and [#252](https://github.com/dzong-labs/Sungma/issues/252).
- Author sets no Content-Security-Policy or framing headers.
- The binaries reach only DynamoDB Local, and stamp revisions with the development clock.

## Evidence that this stays true

Every change reaches `main` through a pull request whose required checks run formatting, clippy with restriction lints, the tests in two profiles against DynamoDB Local, 95% line coverage, mutation testing of the changed lines, cargo audit, cargo-deny, a fuzz run of every target, and CodeQL. A weekly workflow fuzzes each target for ten minutes, runs the property tests with 100,000 cases each, checks that the release build is reproducible and measures branch coverage. OpenSSF Scorecard checks the repository's practices weekly.
