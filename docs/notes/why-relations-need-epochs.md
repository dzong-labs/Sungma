---
title: Why relations need epochs
type: note
summary: "A relation's name keeps one interned id forever, because a rewrite can't know which namespace it will be evaluated in. So the id can't tell a retired relation from a later one of the same name. The epoch does, and it has to be tested for every relation a fact refers to."
status: evolving
cites:
  - "[[epoch]]"
  - "[[fact]]"
  - "[[relation]]"
  - "[[rewrite]]"
  - "[[orphaned-fact]]"
  - "[[one-timeline]]"
  - "[[reusing-a-resource-id]]"
  - "[[interner]]"
---

# Why relations need epochs

Epochs exist for one purpose: a [[fact]] about a retired [[relation]] must not count for a later relation of the same name. [One timeline](../specs/one-timeline.md#epochs-and-orphaned-facts) has the rule. This note has the reasons, which took a bug to work out: [#168](https://github.com/dzong-labs/Sungma/issues/168).

## A later relation of the same name is a new relation

`team` introduces `member` at revision 10, retires it at 20, and introduces `member` again at 30. Those are two relations that share a name. A fact written at 12 refers to the first one. It never refers to the second.

A name works like a variable in code. In Rust, a second `let member` makes a new variable, and a closure written before it still sees the first one. A fact keeps the meaning its names had when it was written.

## The interned id can't tell them apart

`member` is [interned](../interner.md) once and keeps its id forever, in every namespace. It has to, because of [[rewrite]]s such as `(parent, viewer)`. That rewrite means `viewer` in whichever namespace the parent is in, and nothing says which namespace that is until a check follows the parent fact. The stored rewrite can hold only one id for `viewer`, so that id has to mean `viewer` everywhere, in every version.

An id that never changes can't say which of two relations is meant. What differs between them is time, so the [[epoch]] tells them apart. A name and an epoch together identify one relation in a namespace.

## The revision a fact was written at is enough

A fact doesn't need to store the epochs of the relations it refers to. Write refuses a fact that refers to a relation the latest version doesn't declare, so no fact is written between one relation's retirement and the next one's introduction. A fact written at or after the current relation's epoch refers to the current relation, and one written before it refers to an earlier relation.

Retiring a relation closes nothing. It makes the relation unreachable, and the next relation's epoch separates the old facts from the new ones.

This relies on epochs only moving forward. [Restoring](a-retired-namespace-can-be-restored.md#open) a relation would bring an old epoch back, which that note leaves open.

## Every relation a fact refers to has to pass

| Fact | Relations it refers to |
| --- | --- |
| `file:x#viewer@alice` | `viewer` of `file` |
| `file:x#parent@folder:y#...` | `parent` of `file` |
| `file:x#viewer@team:eng#member` | `viewer` of `file`, and `member` of `team` |

The bug was a rule that covered only the relation a fact is stored under. In the last row it tested `viewer` and never `member`, so an old fact pointed at the new `member`, and whoever joined it became a viewer of `file:x`:

| Revision | Write | mallory in `file:x#viewer` |
| --- | --- | --- |
| 10 | `team` introduces `member` | |
| 12 | `file:x#viewer@team:eng#member` | not a member |
| 20 | `team` retires `member` | not a member |
| 30 | `team` introduces a new `member` | not a member |
| 31 | `team:eng#member@mallory` | not a member, since 12 is before 30. The bug said member. |
| 36 | `file:x#viewer@team:eng#member` written again | a member, since 36 is after 30 |

On the excluded side of an exclusion the same bug worked the other way, and removed members it shouldn't have.

## A resource isn't a relation

The second row refers to the resource `folder:y`, not to any relation of `folder`. So a parent fact still counts after `folder` is retired and created again, and leads to whichever `viewer` `folder` has now. A namespace is only part of a resource's name, and Sungma doesn't know when the thing behind that name is replaced. [[reusing-a-resource-id]] says what to do about that.

## What was considered instead

- **A new id each time a relation is introduced.** An old fact would hold an id that no current version has. But a rewrite still needs an id that means `viewer` in every namespace, so each version would have to map that id to the relation's own. It already maps it to the relation's epoch, which does the same job.
- **The epoch stored in each fact.** It identifies the relation, but the revision the fact was written at already does.
- **Closing orphaned facts when a relation is retired.** Every namespace write would cost as much as there are orphans.
