---
title: orphaned-fact
type: definition
summary: "A fact that refers to a retired relation."
status: evolving
is-a: "[[fact]]"
---

A fact that refers to a retired relation.

## Examples

- `file:x#viewer@carol`, once `file` retires `viewer`
- `file:x#viewer@team:eng#member`, once `file` retires `viewer` or `team` retires `member`

## Rationale

Orphaning is relative to a namespace version: the same fact is not orphaned at revisions whose namespace versions still declare the relations it refers to. A later relation of the same name is another relation, so introducing one doesn't end the orphaning.
