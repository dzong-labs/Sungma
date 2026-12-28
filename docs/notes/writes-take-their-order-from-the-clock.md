---
title: Writes take their order from the clock
type: note
summary: "The write path is broken: every write must beat every other write to one item, so it can't carry many writers. The proposed one stamps a write from the clock when it arrives, stores it at that stamp, and waits once, for the latest revision to reach it. No fact write is refused because another landed first."
status: evolving
cites:
  - "[[revision]]"
  - "[[revision-clock]]"
  - "[[fact]]"
  - "[[span]]"
  - "[[epoch]]"
  - "[[snapshot]]"
  - "[[namespace]]"
  - "[[one-timeline]]"
  - "[[writes-commit-through-a-write-id]]"
  - "[[the-latest-revision-waits-for-writes-under-way]]"
---

# Writes take their order from the clock

A proposal. It replaces the way [Table](../specs/table.md#writes) says writes commit.

## The current behavior is broken

Every fact write and every namespace write does this:

1. Reads the head, the one item that holds the latest write's revision.
2. Reads the clock. If the clock isn't past the head, waits until it is, and starts again.
3. Commits everything in one transaction, on condition the head hasn't moved since step 1.
4. If the head moved, waits until the clock is past the new head, and starts again. After 16 tries, fails.
5. Waits out commit-wait, and acknowledges.

It is wrong in four ways:

- **It can't carry many writers.** Each round has one winner, and every other write in it loses, even when no two touch the same [[fact]]. Hundreds or thousands of writes arrive together, and nearly all of them retry until they fail. Inside one process a lock makes writes queue instead, one at a time, each holding the lock through its commit-wait.
- **It orders writes by when they reach the database.** The [[revision-clock]] is what orders writes. A write that loses a race throws away the stamp it was given when it arrived and takes a later one.
- **It waits more than once.** A write can wait for the head before each try, then wait again after it commits. Only the last wait is commit-wait.
- **It makes writes land in order, which nothing needs.** Only what a read can see has to be complete, and the latest revision can wait for that instead.

None of it is needed for order. Once a write is acknowledged, actual time is past its stamp, so any write that starts later gets a later stamp, on any machine. Two writes that overlap have no required order, and their stamps give them one.

## The new behavior

A write:

1. Takes its stamp from the clock when it arrives: `stamped = now()`, and its [[revision]] is `stamped.latest`. It keeps that revision whatever happens next.
2. Stores its items at that revision, in one transaction, on condition that its writer is still on the list of writers.
3. Waits once, until the latest revision has reached its own. That takes in commit-wait.
4. Acknowledges.

Writes don't queue, in a process or across processes, and a fact write is never refused because another write landed first.

### The latest revision

The head becomes the latest revision, and it only goes up. A write doesn't raise it to its own once it is stored, since one with an earlier stamp may still be under way. Each writer publishes the revision at or below which it has nothing left to store, and the latest revision is the lowest of those. [The latest revision waits for writes under way](the-latest-revision-waits-for-writes-under-way.md) says how, and what happens when a writer stops.

If 100 lands first and 95 second, the latest revision stays below 95 until 95 is stored. Then it passes both, and both are acknowledged.

An acknowledged write is therefore always at or below the latest revision, and so is every write with an earlier stamp.

No write touches the latest revision itself. The writers raise it every so often, once for all the writes it passes.

### Facts

Each add and each remove is a row of its own, at its write's revision:

| Partition | Sort key | Holds |
| --- | --- | --- |
| the fact's subjectset | the subject, the revision, add or remove | nothing more |

Rows are only ever added, so storing one needs no read, and no condition on the fact. The fact pointer goes, and so does closing a [[span]] in place.

At revision R, a fact's state is its newest row at or before R. The fact counts when that row is an add, and the add is at or after the [[epoch]] of each relation the fact refers to. That is the rule in [One timeline](../specs/one-timeline.md#epochs-and-orphaned-facts), read from rows instead of spans.

This is what makes the landing order not matter. Bob has been a member since 50. "Add Bob" is stamped 100 and "remove Bob" 95, and the add lands first:

| | Stored | Bob at 100 |
| --- | --- | --- |
| Today's spans, without the head | The add finds an open span and stores nothing. The remove closes the span at 95. | Not a member. The add is lost. |
| Rows | add 50, add 100, remove 95 | A member, whichever landed first. |

Two writes can have the same revision. If one adds a fact and the other removes it, the remove counts. When one write names a fact more than once, its last word is the row stored.

### Namespaces

A namespace write keeps one condition, on its own [[namespace]] only. It names the version it's based on, and is refused if that isn't the latest version. That's a real conflict between two authors, and it needs a condition because a new version takes its kept relations' epochs from the one before.

A new version must be stamped after the version it's based on. It always is once that version is acknowledged. If it isn't, the two writes overlap, and the new one is refused as a conflict.

A fact write still reads the namespaces its facts refer to, so it can refuse a fact whose relation isn't declared. It doesn't check them again when it commits. If a relation is retired meanwhile, the epoch rule already keeps the fact from counting.

### Reads

A read with no revision token reads at the latest revision. A write acknowledged before the read began is at or below it.

A read at or below the latest revision misses no write, and the same read later gives the same answer.

Reads must also see what is stored: [#331](https://github.com/dzong-labs/Sungma/issues/331) shows that eventually consistent reads can miss an acknowledged write, today and under this proposal.

## What it costs

- **More rows.** Adding a fact that's already there stores a row, where today it stores nothing. A read of a [[subjectset]] already pays for its whole history, and that history grows faster.
- **An acknowledgement waits for the other writers,** as [What it costs](the-latest-revision-waits-for-writes-under-way.md#what-it-costs) says there. In return, a [[snapshot]] never changes.

## What changes elsewhere

- **[Table](../specs/table.md):** the head, facts, writes, and the tests for races and the head.
- **[Write order](../specs/write-order.md):** the rule that a writer behind the head waits and tries again goes, and so does the overlap it accepts. A write is acknowledged once the latest revision has reached it. A development writer still starts its counter after the latest revision.
- **[One timeline](../specs/one-timeline.md):** spans are worked out from rows.
- **[Writes commit through a write id](writes-commit-through-a-write-id.md):** its commit moves the head on condition it hasn't moved, so it breaks the same way, and its claims make overlapping writes to one fact give up. Write ids are still needed for a write of more than 100 items, but the commit has to follow the rules here. Its reads treat an open write as absent and rely on the head to make that safe. The latest revision makes it safe instead, since a write is under way until its commit is settled.
- **[Sungma's own authorization](../specs/sungma-authorization.md#authorizing-a-write):** see below.

## Tests

1. Writes landing in any order leave the same state at every revision as the same writes in stamp order.
2. A write stamped 95 lands after 100. It is stored and acknowledged, and the latest revision stays below 95 until it is stored.
3. A thousand overlapping writes to different facts all succeed, each storing its items once.
4. A write waits once, and isn't acknowledged before its items are stored, the latest revision has reached its own, and its clock's `earliest` is past its stamp.
5. A writer that dies at any point holds up the acknowledgement of other writes for a set time at most, and never stops one from being stored.
6. Of two namespace versions based on one version, exactly one is stored.

## Open

1. **Authorizing a write.** The authorization spec has a write commit only while the head is unchanged, so a permission removed a moment earlier can't be used. Nothing can depend on that now. Proposed: authorize a write once, at the latest revision when it arrives. A removal acknowledged before the write arrived always counts, and one that overlaps the write may not.
2. **Rules across facts.** The same spec refuses a group nested inside itself by checking again on retry. Two overlapping writes can now each add half of a cycle. Either checks bound their walk and tolerate a cycle, or writes to group nesting get a condition of their own.
3. **Old rows.** Whether rows that no longer decide anything are ever removed, and how far back a read may go if they are.
