# Sungma

[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/dzong-labs/Sungma/badge)](https://scorecard.dev/viewer/?uri=github.com/dzong-labs/Sungma)

Sungma: spirits bound by oath to protect the sacred teachings of the Dharma.

Sungma is a Zanzibar-style relationship-based access control (ReBAC) service. It answers one question: is subject S in the subjectset `namespace:resource#relation` at revision R? It answers with the facts that prove a yes, and can replay any recorded decision at its revision.

## Why revisions

Most authorization code checks a permission in one query and acts in another. That gap is a time-of-check to time-of-use (TOCTOU) bug: between the two, a grant can be revoked, a replica can lag or a cache can go stale. The action then goes ahead on a decision nobody can reconstruct.

Sungma answers every check at a revision, and the answer names it:

- A write returns the revision it was stamped with. A client that stores content alongside that revision, and passes it on later checks, is never judged against a snapshot older than the content. That is Zanzibar's answer to the new enemy problem, where a user removed from a folder sees a document added after the removal.
- A decision records its revision and the facts that proved it, so replay shows what was true when it was made, not what is true now.

A revision doesn't close the gap between a check and the action that follows it. It names the snapshot the action relied on, so a stale decision can be detected rather than silently trusted. Writes that overlap can still race; [the clock spec](docs/specs/clock.md#overlapping-writes) says how.

## Status

A proof of concept. The evaluator, decisions with grounds and replay, namespace documents, versioned namespaces, the revision clock and a DynamoDB table work. The HTTP API checks access and reads and writes facts and namespaces. [docs/roadmap.md](docs/roadmap.md) lists what comes next.

## Docs

- [Architecture](docs/architecture.md): Sungma, its neighbors, its services and its crates.
- [Roadmap](docs/roadmap.md): what comes next, and what Sungma won't do.
- [Sample](docs/sample.md): files, folders and groups, with a trace of one check.
- [Glossary](docs/glossary): the domain terms.
- [Specs](docs/specs): namespace documents, fact documents, namespace writes, the revision clock, one timeline and the table.
- [Notes](docs/notes): open work and the current thinking on it.
- [C4 diagrams](docs/c4): the services and their containers, in Excalidraw.

## Quick start

With a Rust toolchain, podman and a Git checkout, this runs the Write and Check services on DynamoDB Local, seeds them with the sample's files, folders and groups, and checks one subject:

```sh
git clone https://github.com/dzong-labs/Sungma && cd Sungma
scripts/dynamodb.sh
export SUNGMA_DYNAMODB_URL=http://localhost:8000
F=crates/sungma/tests/fixtures
# The Write service creates the table and seeds it.
# Each namespace after those it names.
cargo run -p sungma-write --features server -- $F/docs.facts.json \
  $F/namespaces/group.json $F/namespaces/folder.json $F/namespaces/file.json &
# Once it listens:
cargo run -p sungma-check --features server &

curl -d '{"set": "file:design.md#viewer", "identity": "alice"}'   -H 'content-type: application/json' localhost:8080/check
# {"request_id":"sungma-1","verdict":"allowed","zookie":{"revision":16}}
```

The subject is an `identity` or a `subjectset`; an optional
`"zookie": {"revision": n}` asks for a revision at least that fresh.
`SUNGMA_ADDR` sets the listen address.

Check, Read and Write don't authenticate their callers yet, so run them only where trusted clients alone can reach them; [SECURITY.md](SECURITY.md#scope) says more.

### Container

Releases publish a signed image, `ghcr.io/dzong-labs/sungma:<tag>`, and signed Linux binaries on the GitHub release; [SECURITY.md](SECURITY.md#verifying-a-release) says how to verify them. The [Containerfile](Containerfile) builds one image with all four binaries, run as an unprivileged user on Debian slim. A container runs `sungma-check` unless it names another binary, and listens on `0.0.0.0:8080`, or `0.0.0.0:8090` for Author:

```sh
podman build -t sungma:local -f Containerfile .
podman run --rm -p 8082:8080 -e SUNGMA_DYNAMODB_URL=http://host.containers.internal:8000 sungma:local sungma-write
```

## Upgrading

Before 1.0, a minor release can change the documents or the API; only the latest release gets fixes. Each release's notes on [GitHub Releases](https://github.com/dzong-labs/Sungma/releases) list what changed and how to move existing documents across. To upgrade:

1. Read the release notes for every release you skip.
2. Check your namespace and fact documents against the new release's [specs](docs/specs), and fix what changed.
3. Roll out the new binaries or image. The Write service creates the table only when it's missing, so an existing table is served as it is.

## Development

`cargo test --workspace` runs the tests. The `sungma-dynamodb` tests need DynamoDB Local, which `scripts/dynamodb.sh` starts. Each crate's own tests cover its code. Line coverage stays above 95%, measured with `cargo llvm-cov`. [CONTRIBUTING.md](CONTRIBUTING.md) says how to propose a change and what a pull request needs.

`rust-toolchain.toml` installs the stable toolchain with clippy, rustfmt and rust-analyzer. Enable the hooks once per clone. Before each commit they check formatting, lints, docs and tests; before each push, coverage, the dependency audit and `cargo deny`, as CI does. The push checks need `cargo-llvm-cov`, `cargo-audit` and `cargo-deny`. Mutation testing of a branch's changes runs in CI only.

`deny.toml` allows crates only from crates.io and under permissive licenses, and bans wildcard versions and OpenSSL. Failures are values, tests included: the workspace lints deny `unwrap`, `expect`, `panic!` and indexing in every workspace crate, and deny `unsafe` except for two Linux system calls in `sungma-clock`. CI checks that every crate inherits them.

```sh
git config core.hooksPath .githooks
```

`fuzz/` holds `cargo-fuzz` targets for the namespace, schema and fact document parsers and for the NTP and NTS parsers. Each pull request fuzzes every target for 30 seconds, and the weekly workflow fuzzes each for ten minutes, runs the property tests with 100,000 cases, checks that the release build is reproducible, and measures branch coverage. `scripts/reproducible.sh` builds the release binaries twice, from two copies of the tree, and compares them bit for bit. Locally, with a nightly toolchain and `cargo-fuzz`:

```sh
NIGHTLY=nightly-2026-10-01 scripts/fuzz.sh 60
```

[GOVERNANCE.md](GOVERNANCE.md) says how decisions are made, who holds which role, and how the project continues without its maintainer. [ACCESSIBILITY.md](ACCESSIBILITY.md) says what Sungma commits to for people using assistive technology, and how to report a barrier. Release notes are on [GitHub Releases](https://github.com/dzong-labs/Sungma/releases), and in [CHANGELOG.md](CHANGELOG.md) for 0.1.0.

## Security

Report a vulnerability privately, as [SECURITY.md](SECURITY.md) describes, never in a public issue.

The [threat model](docs/notes/threat-model.md) names what each input to Sungma may control, and the [assurance case](docs/notes/assurance-case.md) argues, with evidence, that Sungma's security requirements hold, and names the gaps still open.

