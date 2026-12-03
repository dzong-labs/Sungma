# Changelog

Each release lists what changed for people who run Sungma or write its namespace and fact documents. Security fixes are listed first in their release, with the advisory and CVE. Sungma follows [Semantic Versioning](https://semver.org); before 1.0, a minor release can break the documents or the API.

## 0.1.0

The first release, not yet tagged. A proof of concept.

### Added

- Check: whether a subject is in the subjectset `namespace:resource#relation` at a revision, answered with the facts that prove a yes, and decisions recorded with their grounds so they can be replayed.
- Read: facts by subjectset at one snapshot, and namespaces.
- Write: atomic writes of facts and namespaces, each stamped with one revision.
- Namespace documents: relations, their rewrites and their constraints, with a parser and a printer. Versioned namespaces.
- Fact documents, for seeding a store and for writes.
- The revision clock, with a development counter clock and a system clock bounded by NTS time servers.
- Storage on a memory table or on DynamoDB Local.
- Author, the web UI: sign-in through an OpenID Connect provider behind a backend-for-frontend, Home and sign-out.
- The binaries `sungma-check`, `sungma-read`, `sungma-write` and `sungma-author`, and a container image that holds all four.

### Security and testing

- A [threat model](docs/notes/threat-model.md) and an [assurance case](docs/notes/assurance-case.md).
- Production code that doesn't panic, `unsafe` denied outside two Linux system calls, and dependencies checked with cargo audit and cargo-deny.
- Property tests of names, documents, the closure, the clock and the stores.
- Fuzzing of the namespace, schema and fact document parsers and the NTP and NTS parsers.
- Signed releases with GitHub artifact attestations, and reproducible release binaries.
- An [OpenSSF Scorecard](https://scorecard.dev/viewer/?uri=github.com/dzong-labs/Sungma) score for the repository.

## Later releases

Release notes after 0.1.0 are published with each [GitHub release](https://github.com/dzong-labs/Sungma/releases), not in this file.
