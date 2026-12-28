---
title: Write order
type: specification
summary: "Sungma stamps each write with the latest time of a bounded-clock reading, and acknowledges it once the clock's earliest time has passed the stamp."
status: evolving
cites:
  - "[[revision]]"
  - "[[revision-clock]]"
  - "[[revision-token]]"
  - "[[snapshot]]"
---

# Write order

A writer reads the [[revision-clock]] through the `Clock` port of [bounded-clock](https://github.com/dzong-labs/bounded-clock), a crate of its own, which Sungma takes as a Git dependency pinned to a release tag in `Cargo.toml`. bounded-clock's [clock spec](https://github.com/dzong-labs/bounded-clock/blob/main/docs/specs/clock.md) specifies the port, its faults and its clocks, and its tests check them. This spec says how Sungma orders writes with it. [[one-timeline]] orders facts and namespaces on the revisions it gives.

## Revisions

A write takes its [[revision]] from a bounded-clock reading: the reading's `latest`, in nanoseconds since the Unix epoch. `sungma::revision::Revision` holds those nanoseconds unchanged.

A write:

1. Takes `stamped = now()`.
2. Writes at `stamped.latest`.
3. Waits with `wait(stamped)`, which resolves once the clock's `earliest` is past the stamp.
4. Acknowledges, returning the [[revision-token]] for the stamp.

Actual time is not yet past the stamp when it is taken, and is past it once the wait resolves. A write that starts after the acknowledgement therefore stamps a later revision, on any node. Writes that overlap are ordered by their revisions, but a read can run before an earlier-stamped write is stored; see [Overlapping writes](#overlapping-writes).

Revisions need not be unique. Two writes stamped with the same revision are concurrent, and a [[snapshot]] at that revision holds both.

The clock knows nothing of writes. The writer ports call it inside a commit, and the domain never does.

## Writers

- A writer whose reading is at or behind the table's head waits until its clock is past the head, and tries again. It does the same when another writer moved the head first.
- A clock fault fails the write with the fault. While stamping, that refuses the write; while waiting out the stamp, after the commit, the write is stored but not acknowledged. The node stamps nothing until its clock recovers.
- The binaries stamp with bounded-clock's `DevClock`, a counter, started after the head the table holds, so a restarted writer doesn't reuse a revision already committed.

## Overlapping writes

The wait orders writes in sequence: a write that starts after another is acknowledged stamps a later revision. Writes that overlap are ordered by their revisions too, since the revision is the canonical order. But a write is stamped on the writer node before it travels to the store, and the trip can take longer than another write's whole wait. So a read can run before a write stamped earlier than the read's revision is stored.

For example:

1. Write A removes Bob from a folder. It is stamped revision 5, and its store write stalls on a slow socket.
2. Write B adds a document to the folder. It is stamped revision 7, is stored, and is acknowledged once its wait resolves.
3. A check at 7 runs before A is stored. Bob was removed before the document was added, but the check reports him a member.
4. A is stored. A second check at 7 reports Bob not a member.

Sungma accepts this race. Reads at a revision are eventually consistent for writes that overlap: once every write stamped at or before R is stored, every read at R gives the same answer. For writes in sequence, the new enemy problem stays solved, since the first write is stored before it is acknowledged. For writes that overlap, a check inside the race window can miss an earlier-stamped write, and a replay of a decision made then can report `Differs` or `Regrounded`.

A stamp taken before the write reaches the store is closer to arrival order than Zanzibar's commit timestamp, and the race needs a write to stall longer than another's whole wait. The alternatives were weighed and not taken:

- **Stamp where the data is stored.** A write then has no timestamp until it arrives, and a read at R can wait until no write at or before R can still arrive. It needs a store that assigns timestamps in its commit, which off-the-shelf stores don't offer. A sequencer or a counter in the store would be a hot spot.
- **Wait for writes in flight.** A read can't, since nothing can know a write exists while it sits in a socket.
- **A write deadline.** Each write would get a deadline D after its stamp, reads at R would wait until R + D, and a write landing late would be refused. Every read would lag by D.

## Required tests

The clock's own properties are bounded-clock's to test. Sungma's tests cover its use of the clock:

1. A writer whose clock is behind the head lands its write after every earlier one, and a writer opened on a table starts after its head.
2. A write through a clock that faults fails, and Write answers it with a bad gateway.
3. A write is acknowledged only once the clock's `earliest` is past its stamp. A fault during that wait fails the write but leaves it stored.
