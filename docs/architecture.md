# Architecture

Sungma is a Zanzibar-style authorization service. It answers one question: is subject S in the subjectset `namespace:resource#relation` at revision R? This page is the high-level view, the first two levels of C4. The code and the [specs](specs) hold the detail.

## Context

- **Client applications** ask Sungma who may do what, and tell it who may: they check access and write facts and namespaces.
- **NTS time servers** are public time servers, authenticated with NTS. They give the revision clock the bounds every revision is stamped within.
- **A DynamoDB table** holds facts, namespace versions and names. The adapter is built against DynamoDB Local.

## Containers

Sungma is a set of Rust services over one table. [c4-containers.excalidraw](c4/c4-containers.excalidraw) draws them.

- **Check**: is this subject in this subjectset at a revision? It answers with the facts that prove a membership, and records the decision.
- **Read**: facts by key, resource or subjectset, at one snapshot.
- **Write**: atomic writes of facts and namespaces, each stamped with one revision.
- **Expand**: the subject tree of a subjectset at a revision.
- **Watch**: change events from the changelog and decision events from Check, with heartbeat zookies. Watch signs each event and encrypts it for its audience, the event's namespace. The pub-sub broker that carries them isn't chosen.
- **Audit**: listens for Watch events; the audit log, replay and a UI.
- **Table**: facts, namespace versions and names, by key.

Check, Read and Write exist today, as the services `sungma-check`, `sungma-read` and `sungma-write`, over HTTP. Read reads by subjectset only. The [roadmap](roadmap.md) lists the rest.

## Inside a service

Each service is a set of bounded contexts over the table: names, write, Check and read. Each context has its own readers, writers and shapes, and shares only a small kernel of names, ids, the fact graph, rewrites and the epoch rule. The table knows nothing of what its items mean. It gets an item by key, queries a run of a partition, and commits a unit of work whole or not at all. One shared layout says where each kind of row lives, so every context reads the rows the others write. In tests, a table in memory stands in for DynamoDB.

## Author

Author is Sungma's web UI, served by `sungma-author`. It runs behind `sungma-bff`, an OAuth backend-for-frontend: the browser signs in at the deployment's identity provider, and the BFF keeps the provider's tokens on the server and gives the browser only a session cookie. Pages are HTML rendered on the server, with htmx for the requests a page makes. [Author needs an OAuth BFF crate](notes/author-needs-an-oauth-bff-crate.md) explains the choice.

## Crates and their dependencies

Dependencies point one way, from the services down to the kernel:

- `sungma`: the shared kernel of names, ids, revisions, the fact graph, namespaces and their rewrites. It depends on no other Sungma crate.
- `sungma-table`: the key-value table, with a memory table for tests. `sungma-dynamodb` implements it on DynamoDB.
- `sungma-schema`: where each kind of row lives on the table, shared by the contexts that write and read it.
- `sungma-names`: names and the ids interned for them.
- `sungma-lang`: namespace documents and fact JSON, parsed into the kernel's model and printed back.
- `sungma-http`: what the HTTP services share.
- `bounded-clock`, a Git dependency rather than a workspace crate: the revision clock. [Write order](specs/write-order.md) says how writes use it.
- `sungma-check`, `sungma-read` and `sungma-write`: the services, each a library with its binary behind the `server` feature.
- `sungma-node`: one node's contexts wired over one table, for tests and development.
- `sungma-bff` and `sungma-author`: the BFF and Author.

## Design decisions

- **Every answer names a revision.** A check is answered at a revision, and a decision records it with the facts that proved it, so it can be replayed.
- **Fail closed.** A subject is outside a subjectset unless a fact puts it there, and a namespace that names an undeclared relation or forms a cycle is refused.
- **Bounded work.** Every input has a limit: request bodies, names, documents, rewrite nesting, subjectsets per check and rows per write.
- **Failures are values.** Lints deny `unwrap`, `expect`, `panic!` and indexing, in tests as well as production code. `unsafe` is forbidden.
- **Injected time.** Revisions come from a `Clock`, and time from a `TimeSource`, so tests control both.
- **The table knows nothing of meaning.** Each context owns its keys and shapes, and the store can change without the contexts changing.
- **Tokens stay on the server.** Author's browser holds a session cookie, never a token.

The [threat model](notes/threat-model.md) says what each input may control.

## Where to look

- [Sample](sample.md): files, folders and groups, with a trace of one check.
- [Glossary](glossary): the domain terms.
- [Specs](specs): namespace documents, fact documents, namespace writes, write order, one timeline and the table.
- [Notes](notes): open work and the current thinking on it.
