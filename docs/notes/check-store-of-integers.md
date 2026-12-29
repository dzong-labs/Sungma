---
title: A store of integers for Check
type: note
summary: "A proposed store for Check alone, held in memory: each relation's rewrite as bytecode with its epoch, and each fact as a row of integers sorted by subjectset. A check then runs on integers from start to end, with no strings and no network."
status: evolving
cites:
  - "[[fact]]"
  - "[[subjectset]]"
  - "[[subject]]"
  - "[[relation]]"
  - "[[rewrite]]"
  - "[[epoch]]"
  - "[[revision]]"
  - "[[one-timeline]]"
  - "[[why-relations-need-epochs]]"
  - "[[compiling-rewrites-pays-only-in-fewer-reads]]"
  - "[[interner]]"
---

# A store of integers for Check

A proposal, not a decision. [#313](https://github.com/dzong-labs/Sungma/issues/313) tracks choosing the stores.

## Why Check needs its own store

Check asks one question over and over as it walks the graph: what is under this [[subjectset]]? Read wants history, joins and large scans. A store that suits one is poor for the other, and Check has to stay fast and available whatever Read is doing. So Check reads from a store of its own, built from the register, which holds every [[fact]] and namespace version with its [[span]].

Everything in it is an integer. Strings are looked up once, when a request arrives, and again only if an answer names what it found.

## Sizes

| Part | Bits | Why |
| --- | --- | --- |
| Namespace | 32 | Interned today |
| Relation | 32 | Interned today; one id for a name in every namespace |
| Identity | 32 | Four billion is more than one deployment holds |
| Resource | 64 | Resources can be very fine-grained, and grow with the facts |
| Revision, epoch | 64 | Nanoseconds |
| Fact type | 8 | Three types need 2 bits, and a byte is simpler |

[[interner]] interns only namespaces and relations, and rejects interning resources and identities because their dictionary would grow with the facts. This design needs ids for both, so that would be decided again. The dictionary needn't be in memory, since a walk never uses it.

## Two tables

| Table | Key | Value |
| --- | --- | --- |
| Rules | namespace, relation | epoch, bytecode |
| Facts | namespace, relation, resource, type, subject, written | when it was retired, if it was |

The facts key starts with the rules key, so a check moves from one to the other without converting anything.

## Rules

A rule is keyed by namespace and relation, not by resource: every `file` shares one `viewer`. This is `file#viewer`, with `file` 1, `viewer` 2, `editor` 5 and `parent` 7, and the rewrite `this | editor | (parent, viewer)`. Sizes are in bytes.

```
key    | namespace 4 | relation 4 |
       |      1      |     2      |

value  | epoch 8 | bytecode, 4 each           |
       |   13    | 4, 3,  1,  2, 5,  3, 7, 2  |
```

The [[epoch]] sits beside the bytecode because a check needs both at once. No entry means the relation is retired or was never introduced, and nothing is a member.

When `viewer` is retired, its entry goes. When another `viewer` is introduced, an entry with a new epoch takes the same key. The relation id can't change with it, because other namespaces' bytecode holds the 2. [[why-relations-need-epochs]] explains this.

### Bytecode

A [[rewrite]] becomes operators and their operands, all integers, with each operator before its operands:

| Operator | Integer | Followed by |
| --- | --- | --- |
| `THIS` | 1 | nothing |
| `COMPUTED` | 2 | a relation |
| `FACT_TO` | 3 | the factset relation, then the computed relation |
| `UNION` | 4 | the number of operands, then each operand |
| `INTERSECTION` | 5 | the number of operands, then each operand |
| `EXCLUSION` | 6 | the base, then the excluded side |

Each operator says how much follows it, so an array has only one reading from its start:

| Integers | Read as |
| --- | --- |
| `4, 3` | a union of three operands |
| `1` | the first: `this` |
| `2, 5` | the second: `editor` |
| `3, 7, 2` | the third: `viewer` through `parent` |

The `2` appears as an operator and as a relation, and its position says which. Reading from the wrong place could give a wrong but valid-looking rewrite, so each rule is checked once when it's loaded: every operator is known, every operand is there, and nothing is left over.

This is Polish notation. The operator comes first so that a check can stop early: it knows it's in a union before it reads the operands, so the first one that holds is enough.

The register keeps the namespace document as text. Bytecode is compiled from it when the store is built, so its format can change by building the store again.

## Facts

```
key    | namespace 4 | relation 4 | resource 8 | type 1 | subject 4, 12 or 16 | written 8 |
```

The first three parts are the subjectset the fact is stored under. The type says how to read the [[subject]]:

| Type | Subject | Subject bytes | Key bytes |
| --- | --- | --- | --- |
| 1 | identity | 4 | 29 |
| 2 | resource: namespace, resource | 12 | 37 |
| 3 | subjectset: namespace, relation, resource | 16 | 41 |

- **Sorted by subjectset,** so everything under one is a single run.
- **Then by type,** so in a run the identities come first, then the resources, then the subjectsets. A check looks for the identity, and if it isn't there, goes straight to the subjectsets to follow.
- **`written` is in every key,** because the epoch rule needs it.
- **Integers in a key are stored most significant byte first,** so comparing bytes gives the same order as comparing numbers.

A billion facts are roughly 29 to 41 GB before compression. Storing each subjectset once for its run would take 16 bytes off every row.

## A check

Is bob in `file:x#viewer`? Take `team` 2, `member` 4, `x` 10, `eng` 20 and `bob` 101. `team#member` has epoch 8 and the rewrite `this`.

| Key | Fact |
| --- | --- |
| `1, 2, 10, 1, 100, 15` | `file:x#viewer@alice`, written at 15 |
| `1, 2, 10, 3, 2, 4, 20, 16` | `file:x#viewer@team:eng#member`, written at 16 |
| `2, 4, 20, 1, 101, 9` | `team:eng#member@bob`, written at 9 |

1. Look up rule `1, 2`: epoch 13, and a union that starts with `this`.
2. In facts `1, 2, 10`, look for identity `101`. It isn't there.
3. In the same run, the subjectsets start at type 3. There is one: `2, 4, 20`, written at 16.
4. Look up rule `2, 4`: epoch 8, and `this`. The fact refers to both relations, and 16 is at or after 13 and 8, so it counts.
5. In facts `2, 4, 20`, look for identity `101`. It's there, written at 9, which is at or after 8. Bob is a member, and the rest of the union isn't read.

## Checks at a past revision

To answer at a past [[revision]], the store keeps what it would otherwise remove:

- **Rules** add the revision each version starts at to the key: `namespace 4 | relation 4 | from 8`. A check at R takes the newest entry at or before R. Retiring a relation adds an entry with no bytecode. `from` isn't the epoch: changing `viewer`'s rewrite adds an entry and keeps its epoch, because it's still the same relation.
- **Facts** keep their row, with the revision they were retired at as its value. A fact covers R when it was written at or before R and wasn't retired by then.

## Where it's kept

The data is only added to, which suits a log-structured merge tree: new entries collect in a sorted table in memory, are written out as sorted files that never change, and are merged into larger files in the background. The files are memory-mapped.

Prototype on RocksDB, which does all of that already, and takes the keys above as they are. Write a format of our own only if measurements show it's worth it. Fixed-width rows, or a table for each fact type, may then search faster.

## The same shape in the register

If the register is a relational database, a fact is one table with the same parts as columns:

```sql
create table fact (
  namespace_id          int      not null references namespace,
  relation_id           int      not null references relation,
  resource_id           bigint   not null references resource,

  fact_type             smallint not null references fact_type,
  subject_identity_id   int      references identity,
  subject_namespace_id  int      references namespace,
  subject_relation_id   int      references relation,
  subject_resource_id   bigint   references resource,

  written               bigint   not null,
  retired               bigint
);
```

The type says which subject columns are filled, and a check constraint holds that. Read in key order, its rows are the check store's facts.

## What it changes about compiling rewrites

[[compiling-rewrites-pays-only-in-fewer-reads]] found that compiling a rewrite saves little, because a check's time goes to reading facts over a network. Here facts are in memory, so that no longer holds. The bytecode is the plan of plain data that note prefers, run by one walk. Its other point stands: this is a second evaluator, and it has to judge exactly as the first does.

## Open

1. How the store is fed from the register and kept current, and what a check does when the caller's revision token is ahead of it.
2. Whether each operand carries its length, so a check can skip the ones it doesn't need without reading them.
3. How resources and identities get their ids.
4. Whether Check has to answer at past revisions from this store, or only at the latest, with replays read from the register.
5. How large a store fits in one node's memory, and what happens past that.
