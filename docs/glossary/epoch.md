---
title: epoch
type: definition
summary: "The revision of the namespace version that last introduced a relation, before which no fact that refers to the relation counts."
status: evolving
is-a: "[[revision]]"
---

The revision of the namespace version that last introduced a relation, before which no fact that refers to the relation counts.

## Examples

- `file` v1 at revision 3 declares `viewer`, so its epoch is 3, and `file:x#viewer@carol` is written at 5. Version v2 at 7 keeps `viewer`, so its epoch stays 3 and carol's fact counts.
- Version v3 at 10 retires `viewer`, and v4 at 12 introduces another `viewer` with epoch 12. In the snapshot at 13, carol's fact opened at 5, before 12, so it doesn't count again.

## Rationale

A snapshot picks a namespace version by revision, and the epochs then filter the facts. A fact counts when its [[span]] covers the snapshot's revision and opened at or after the epoch of every relation it refers to: the one it's stored under and, when its subject is a [[subjectset]], that subjectset's. Each namespace version records an epoch per relation, so a replay at an earlier revision reads the earlier epoch. [[why-relations-need-epochs]] explains why an interned id can't do this job.
