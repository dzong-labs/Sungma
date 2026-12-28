---
title: Writes take their order from the clock
type: note
summary: "The write path is broken: every write must beat every other write to one item, so it can't carry many writers. The proposed one stamps a write from the clock when it arrives, stores it at that stamp, raises the latest revision only if it's lower, and waits once. No write is refused because another landed first."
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
- **It contradicts the write order spec.** [Write order](../specs/write-order.md#overlapping-writes) says overlapping writes can land out of order and that Sungma accepts it. The head's condition exists to stop that.

None of it is needed for order. Once a write is acknowledged, actual time is past its stamp, so any write that starts later gets a later stamp, on any machine. Two writes that overlap have no required order, and their stamps give them one.

## The new behavior

A write:

1. Takes its stamp from the clock when it arrives: `stamped = now()`, and its [[revision]] is `stamped.latest`. It keeps that revision whatever happens next.
2. Stores its items at that revision, in one transaction.
3. Raises the latest revision to its own, if the stored one is lower.
4. Waits once, with `wait(stamped)`.
5. Acknowledges, when 3 and 4 are both done. They can run at the same time.

Writes don't queue, in a process or across processes, and a fact write is never refused because another write landed first.

### The latest revision

The head becomes the latest revision, and it only goes up. Raising it is one conditional write, with no read before it: set it to mine if it's lower than mine.

If 100 lands first and 95 second, 95's raise changes nothing, and that isn't a failure. The write at 95 is stored at 95 and is acknowledged.

The raise is separate from the transaction that stores the items. DynamoDB cancels a whole transaction when one condition fails, so together, 95's facts would be lost.

It comes after the items are stored, so an acknowledged write is always at or below the latest revision. If a writer dies between the two, the write was never acknowledged, and the next write to raise the latest revision makes it readable.

It's still one item that every write touches, and a DynamoDB partition takes about 1,000 small writes a second. A process with many writes in flight raises it once for all of them, to the highest of their revisions, after their items are stored.

### Facts

Each add and each remove is a row of its own, at its write's revision:

| Partition | Sort key | Holds |
| --- | --- | --- |
| the fact's subjectset | the subject, the revision, add or remove | nothing more |

Rows are only ever added, so storing one needs no read and no condition. The fact pointer goes, and so does closing a [[span]] in place.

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

A read at 100 can run before an overlapping write stamped 95 is stored, and a later read at 100 then gives a different answer. [Write order](../specs/write-order.md#overlapping-writes) already accepts this, along with a replay that differs because of it. It can happen only with writes that weren't acknowledged when 100 was read.

Reads must also see what is stored: [#331](https://github.com/dzong-labs/Sungma/issues/331) shows that eventually consistent reads can miss an acknowledged write, today and under this proposal.

## What it costs

- **More rows.** Adding a fact that's already there stores a row, where today it stores nothing. A read of a [[subjectset]] already pays for its whole history, and that history grows faster.
- **A [[snapshot]] can change for a moment,** as above. The head prevents that today, at the price of one commit at a time.

## What changes elsewhere

- **[Table](../specs/table.md):** the head, facts, writes, and the tests for races and the head.
- **[Write order](../specs/write-order.md):** the rule that a writer behind the head waits and tries again goes. A development writer still starts its counter after the latest revision.
- **[One timeline](../specs/one-timeline.md):** spans are worked out from rows.
- **[Writes commit through a write id](writes-commit-through-a-write-id.md):** its commit moves the head on condition it hasn't moved, so it breaks the same way, and its claims make overlapping writes to one fact give up. Write ids are still needed for a write of more than 100 items, but the commit has to follow the rules here. Its reads treat an open write as absent and rely on the head to make that safe. That becomes the overlap [Reads](#reads) describes.
- **[Sungma's own authorization](../specs/sungma-authorization.md#authorizing-a-write):** see below.

## Tests

1. Writes landing in any order leave the same state at every revision as the same writes in stamp order.
2. A write stamped 95 that lands after 100 is stored and acknowledged, and the latest revision stays 100.
3. A thousand overlapping writes to different facts all succeed, each storing its items once.
4. A write waits once, and isn't acknowledged before its items are stored, the latest revision is at or past its own, and the wait is over.
5. A writer that dies before raising the latest revision leaves nothing that blocks another write.
6. Of two namespace versions based on one version, exactly one is stored.

## Open

1. **Authorizing a write.** The authorization spec has a write commit only while the head is unchanged, so a permission removed a moment earlier can't be used. Nothing can depend on that now. Proposed: authorize a write once, at the latest revision when it arrives. A removal acknowledged before the write arrived always counts, and one that overlaps the write may not.
2. **Rules across facts.** The same spec refuses a group nested inside itself by checking again on retry. Two overlapping writes can now each add half of a cycle. Either checks bound their walk and tolerate a cycle, or writes to group nesting get a condition of their own.
3. **Old rows.** Whether rows that no longer decide anything are ever removed, and how far back a read may go if they are.
