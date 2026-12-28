---
title: The latest revision waits for writes under way
type: note
summary: "Writes can be stored out of order, so a read at the newest stored revision can miss an earlier one that is still under way. Each write adds an entry to an in-flight table before it is stamped, and the latest revision stays below the oldest entry. A read at or below it misses nothing, and what it finds never changes."
status: evolving
cites:
  - "[[revision]]"
  - "[[revision-clock]]"
  - "[[revision-token]]"
  - "[[snapshot]]"
  - "[[writes-take-their-order-from-the-clock]]"
  - "[[writes-commit-through-a-write-id]]"
  - "[[check-store-of-integers]]"
---

# The latest revision waits for writes under way

A proposal. It changes how [Writes take their order from the clock](writes-take-their-order-from-the-clock.md) raises the latest revision, and keeps the rest of it.

## The problem

Two writes overlap. One is stamped 1 and the other 2, and 2 is stored first. If the latest [[revision]] becomes 2, a read at 2 misses the write at 1, and the same read a moment later finds it. The reader can't tell: a write that hasn't been stored looks the same as one nobody made.

Only the write side can know. So the latest revision has to stay below 1 until the write at 1 is stored, or never can be. Then it goes straight to 2.

A revision is **closed** once every write stamped at or before it is stored or never will be. The rule is that the latest revision is always closed. Check's readers assume it, and it is what makes a [[snapshot]] complete and fixed.

This doesn't put writes in order. They are stored in any order, and none waits for another to be stored. Only the latest revision waits, and the acknowledgements with it.

Elsewhere this is called a closed timestamp (CockroachDB), a safe time (Spanner) or a low watermark.

## The in-flight table

One entry for each write under way. An entry holds:

- **a bound**, the `earliest` of a clock reading taken before the entry was added. The write's revision is never before it.
- **an expiry**, after which another process may remove the entry.

### A write

1. Reads the clock, and adds its entry with that reading's `earliest` as the bound.
2. Takes its stamp: `stamped = now()`, and its revision is `stamped.latest`. It keeps that revision whatever happens next.
3. Stores its items at that revision, and removes its entry, in one transaction, on condition the entry is still there.
4. Waits, with `wait(stamped)`, and until the latest revision has reached its own. The two can run at the same time.
5. Acknowledges.

The entry comes before the stamp. A write stamped first could stall before anybody knew of it.

### Raising the latest revision

Any process can do it, and several at once do no harm:

1. Read the clock.
2. Read every entry in the in-flight table, with consistent reads.
3. Work out the newest closed revision: just below the lowest of the bounds and the `earliest` of the reading from step 1.
4. Raise the latest revision to that, if the stored one is lower.

A write whose entry step 2 finds has a revision at or after its bound. A write whose entry was gone by then is stored, or never will be. A write whose entry came later is stamped later still, so its revision is at or after the `earliest` from step 1. That is why the clock is read before the table.

With nothing under way, the latest revision follows the clock, whether or not anybody writes.

### A writer that dies

Its entry holds the latest revision back until it expires. A process that finds an expired entry removes it, on condition it is still there and still expired. It judges expiry by the `earliest` of its own clock.

The writer may only have been slow. Step 3 then finds no entry, and stores nothing. Either the entry is removed because the write was stored, or because it was given up on, and never both. The write fails, and trying again is a new write with a new stamp.

So no write is refused because another was stored first. One is refused only when it took longer than its entry lasts.

## An example

| What happens | Under way | Latest |
| --- | --- | --- |
| A adds its entry with bound 90, and is stamped 100 | A | 89 |
| B adds its entry with bound 95, and is stamped 105 | A, B | 89 |
| B is stored | A | 89 |
| A is stored | nothing | follows the clock |
| The clock's `earliest` passes 105 | nothing | 105 or more |

B is stored before A and has to wait for it to be acknowledged. A read between the two is at 89, and sees neither. No read ever sees B without A.

## What it gives

- **Reads never wait on writes.** What is at or below the latest revision doesn't change, so it takes no locks.
- **Check needn't read the latest revision from the store.** It can be sent to each Check process, which keeps it in memory. One that hasn't heard of the newest uses an older one, which is closed too.
- **An acknowledged write's [[revision-token]] is never ahead of the latest revision,** though a process may not have heard of it yet.
- **An answer at a revision can be kept for good,** since the same question at the same revision always has the same answer. A replay gives it again.

A copy of the data still has to have everything up to a revision before it answers there. An eventually consistent read doesn't show whether it does ([#331](https://github.com/dzong-labs/Sungma/issues/331)).

## What it costs

- **One more round trip for each write,** to add its entry before it is stamped. Removing it is part of the transaction that stores the items, and takes one of the 100 items that may hold.
- **One slow write holds up others.** No later write is acknowledged until it is stored or its entry expires. The expiry is the longest a dead writer can hold things up.
- **Reading the whole in-flight table, over and over.** It holds only writes under way, so it is small, but every write changes it.

## Other ways

| Option | For | Against |
| --- | --- | --- |
| Every write moves the head, on condition nobody moved it first | Simple, and the head is always closed. | It can't carry many writers, as [Writes take their order from the clock](writes-take-their-order-from-the-clock.md#the-current-behavior-is-broken) says. |
| A floor: one number, raised to a fixed time behind the clock, that each write's transaction checks its stamp is above | No entries. A dead writer holds nothing up. | Every write waits that time to be acknowledged, and one slower than it is refused. Every write checks the one item that raising the floor changes. |
| **An in-flight table** | An acknowledgement waits only for writes that are really under way. Writes share no item. | An entry for every write, and a dead writer holds things up until its entry expires. |
| Readers find the marks of writes under way | A read can be at the newest write. | A read that meets a mark has to wait, or find out what became of the write. Reads are what has to be fast. |
| Accept the race | Nothing to build. | A read can miss a write and find it a moment later, at the same revision. |

## What changes elsewhere

- **[Writes take their order from the clock](writes-take-their-order-from-the-clock.md):** a write takes its stamp after adding its entry, not on arrival. It no longer raises the latest revision to its own once stored, since an earlier write may be under way. The overlap that [Reads](writes-take-their-order-from-the-clock.md#reads) accepts goes away.
- **[Writes commit through a write id](writes-commit-through-a-write-id.md):** its status record already has most of what an entry needs. It is stored before anything else, it expires, and a commit is refused once it's aborted. A write that uses one would add its entry when it opens the record, and remove it in the commit or the abort. The open records can't be found through an index that lags, so the entries still need a place of their own.
- **[The clock](../specs/clock.md#overlapping-writes):** it accepts that two reads at one revision can differ, and turns down waiting for writes in flight because nothing can know that a write exists while it sits in a socket. An entry added before the stamp is how it can be known.

## Tests

1. Of two overlapping writes, the later-stamped is stored first. The latest revision stays below the earlier one until that is stored, and the later one isn't acknowledged before then.
2. Two reads at one revision, at or below the latest, give the same answer whatever is stored between them.
3. A writer dies after its stamp. The latest revision passes it once the entry expires.
4. A write whose entry expired and was removed stores nothing.
5. A write adds its entry while the latest revision is being raised, at every point in between. Its revision is above what the latest is raised to.
6. With no writes, the latest revision goes on rising.

## Open

1. **How long an entry lasts.** Too short refuses writes that were only slow. Too long lets a dead writer hold up acknowledgements.
2. **Who raises the latest revision, and how often.** Each writer after it stores, a process of its own, or both. It sets how long an acknowledgement takes.
3. **One entry for each process instead of each write.** Far fewer entries, since a process knows its own writes. But a process that loses its entry then has all its writes refused, and every write in it would check the same item.
4. **A development clock.** The argument rests on readings that bound actual time. `DevClock` is a counter, so it holds in one process only.
