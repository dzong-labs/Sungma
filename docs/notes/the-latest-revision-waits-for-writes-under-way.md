---
title: The latest revision waits for writes under way
type: note
summary: "Writes can be stored out of order, so a read at the newest stored revision can miss an earlier one that is still under way. Each writer knows its own writes under way, and publishes one number: the revision at or below which it has nothing left to store. The latest revision is the lowest of those numbers. A writer whose number falls too far behind is removed, so none can hold the others up for longer than a set time. A read at or below it misses nothing, and what it finds never changes."
status: evolving
cites:
  - "[[revision]]"
  - "[[revision-clock]]"
  - "[[revision-token]]"
  - "[[snapshot]]"
  - "[[subjectset]]"
  - "[[writes-take-their-order-from-the-clock]]"
  - "[[writes-commit-through-a-write-id]]"
---

# The latest revision waits for writes under way

A proposal. It changes how [Writes take their order from the clock](writes-take-their-order-from-the-clock.md) raises the latest revision, and what follows from that. [What changes elsewhere](#what-changes-elsewhere) lists it.

## The problem

Two writes overlap. One is stamped 1 and the other 2, and 2 is stored first. If the latest [[revision]] becomes 2, a read at 2 misses the write at 1, and the same read a moment later finds it. The reader can't tell: a write that hasn't been stored looks the same as one nobody made.

Only the writer that stamped it knows. So the latest revision has to stay below 1 until the write at 1 is stored, or never can be. Then it goes straight to 2.

A revision is **closed** when no write will be stored at or before it from then on, whether it is already under way or not yet made. The rule is that the latest revision is always closed. Check's readers assume it, and it is what makes a [[snapshot]] complete and fixed.

This doesn't put writes in order. They are stored in any order, and none waits for another to be stored, except that the versions of one namespace are stored in the order of their revisions. Only the latest revision waits, and the acknowledgements with it.

## How it works

A **writer** is a process that stamps writes. Each keeps a list, in memory, of its own writes under way, and publishes its **closed number**: it has nothing left to store at or before that revision, and never will. The latest revision is the lowest closed number of all the writers.

**No writer can halt the others.** One that dies, hangs or can't get a write stored is removed once its number is further behind the clock than a set time, the **limit**. That holds from the moment it joins, and for any cause.

### Three writers

A, B and C are idle at first. Then A stamps a write 110, and B stamps one 115. B's is stored first. C writes nothing.

| The clocks' `earliest` | What has happened | A | B | C | Latest |
| --- | --- | --- | --- | --- | --- |
| 101 | All idle | 100 | 100 | 100 | 100 |
| 121 | A's 110 and B's 115 are under way | 109 | 114 | 120 | 109 |
| 125 | B's 115 is stored | 109 | 124 | 124 | 109 |
| 130 | A's 110 is stored | 129 | 129 | 129 | 129 |

- A writer with a write under way publishes just below it. An idle one publishes just below its clock, so C holds nobody back.
- At 125, B's write is stored and not yet acknowledged, because A might still store something earlier. B can't know that. The lowest number says so.
- At 130 both are acknowledged. The latest revision went from 109 to 129, so no read ever finds 115 without 110.

If A had died at 125, its 109 would hold the latest revision there until it is further behind than the limit, and A is taken off the list of writers. The lowest of B's and C's would count from then on, and A's write would be refused if it still arrived.

### A write

1. The writer takes the stamp when the write arrives, `stamped = now()`, and puts the write on its list under way. The two are one step, so that no closed number is worked out between them. The write's revision is `stamped.latest`. It keeps that, and the id its writer had then, whatever happens next.
2. It stores the items at that revision, in one transaction, on condition that the id it was stamped under is still on the list of writers.
3. Once the store says the items are stored, it takes the write off its list under way. Without a clear answer, the write [stays on the list](#a-write-with-no-answer).
4. It acknowledges once the latest revision has reached the write's own. The writer's own number gets there only when its clock's `earliest` is past the stamp, so this takes in commit-wait, and there is one wait.

### A write with no answer

A request times out. The write may be stored, may have been turned away, or may still be stuck in a socket. A read that finds it settles the matter. One that doesn't find it settles nothing by itself, since the write can be stored a moment later, and the writer is still on the list, so its condition would pass.

So the writer keeps the write on its list and sends the same transaction again, until the matter is settled. Storing the same rows twice changes nothing. It is settled when:

- **The store says the items are stored,** or a consistent read finds them.
- **The store refuses a try, and every try before it was answered too,** those a client library made on its own included. A write that the store can never accept, such as one that is too large, ends here at its first try.
- **A try is refused for a reason that never changes back.** The writer isn't on the list of writers any more, the namespace version the write is based on isn't the newest any more, or the write's id was aborted. No try can be stored after that. An earlier one may have been, and may itself be what replaced that version, so the writer looks with a consistent read, and what it finds is final.

The writer gives up before its number reaches the limit. It can't just forget the write. It removes its own place on the list of writers, which keeps out every try still under way, and joins again under a new id. If it doesn't do so itself, another process removes it.

### The closed number

It is just below the lower of two revisions: the lowest one on the writer's list under way, and the `earliest` of its clock. Any write it stamps later is at or after that `earliest`. The number only goes up.

The clock is read first, and the list after it. The other way round, a write could be stamped 110 between the two, after the list was found empty, and a clock then read at 115 would give 114.

A writer publishes it every so often, well within the limit, whether or not it has anything to write. Any means of sharing it between services will do, the database included. A number that arrives late or gets lost never makes the latest revision too high: an older one is only lower.

The writer also keeps its number in the database, written as often, apart from its place on the list. When that copy is newer than the number a process has heard, the process uses the copy. So a writer that the others can't hear holds nobody up while it can reach the database. The copy is also what a removal goes by, so a process that has stopped hearing the others can't remove writers that are well.

A number is taken only from the writer it belongs to. [Who may publish](#who-may-publish) says how.

### The list of writers

The lowest number means nothing if a writer is missing. So each writer has a place on a list, under an id made when it joins. Joining stores the place and the writer's first number together. That number is just below the `earliest` of a clock reading taken before joining, so a writer that joins and dies at once falls behind like any other. The place changes only when the writer joins or is removed, so publishing doesn't disturb the transactions that check it.

The list has to be in the same database as the facts. A writer that checked it somewhere else could stall after the check, be removed, and then store its write below the latest revision. Only a condition in the transaction that stores the write rules that out.

A writer joins before it stamps anything. One that leaves waits until nothing is under way, then removes its place. One that was removed joins again under a new id, so that a write it stamped or sent under the old one can't pass the check.

**Removing is for good.** The id is marked as removed and the mark is kept, and joining is stored only for an id that was never on the list. Without that, a request to join that was sent twice and arrived late could put a removed writer back, and a write it had stalled would then be stored below the latest revision.

### Raising the latest revision

Every writer does it, so that it never depends on one process, and several at once do no harm. Only writers do it, since it rests on a clock that bounds actual time, and theirs have to:

1. Read the clock.
2. Read the list of writers, with a consistent read, and then the newest closed number of each. For one that is further behind than the limit, or that it hasn't heard from, it reads the copy in the database.
3. Take the lowest number, or just below the `earliest` from step 1 if that is lower.
4. Raise the latest revision to it, if the stored one is lower.

A writer that joins while step 2 runs may be missed. It stamps after it joins, so its revisions are at or after the `earliest` from step 1. That is why the clock is read first.

### A writer that falls behind

Its number stops, and holds the latest revision back. Another writer that finds it further behind the `earliest` of its own clock than the limit reads the copy in the database, with a consistent read. If that is newer, it goes by the copy. If the copy is too far behind as well, it removes the writer's place, on condition that the copy is still the one it read. If the writer was alive after all, it finds out when its next write fails, and joins again.

It doesn't matter why the number is behind. The writer may be dead, may have died before it published anything, may be cut off or hung, or may be alive with a write it can't settle. Every writer looks for this whenever it raises the latest revision, so it takes only one that works.

Nothing halts meanwhile. Reads go on at the latest revision, and the other writers go on storing. Acknowledgements wait for the limit at most, and for the removal and the next raise after it.

The writer may only have been slow, or one of its writes may be stuck in a socket. The condition in step 2 of [a write](#a-write) then fails, and nothing is stored. This is called fencing: the writer doesn't know it was removed, so its own transaction has to stop it. All its writes that aren't stored by then fail with it, and trying again is a new write with a new stamp. Those already stored stay, and can still be acknowledged once the latest revision reaches them.

A writer whose clock has a fault can't raise its number. It stamps nothing more, raises and removes nothing, waits until nothing is under way, and leaves. If that takes too long, it is removed.

So no fact write is refused because another was stored first. Once it is stamped, it is refused only when its writer left or was removed, or when the store can't accept it. A namespace write is refused as well when the version it is based on isn't the newest.

## Who may publish

A closed number that is too high lets the latest revision pass a write under way, and nothing catches it. So publishing one is guarded like everything else in Sungma, by a [[subjectset]]: the publishers, `sungma.root:sungma#publisher`.

- **To join,** a process proves who it is with a token of its own, and has to be in that subjectset. Its place on the list holds its identity.
- **A number names the id of a writer,** and counts only when it comes from the identity in that writer's place. Whatever takes the number in checks this. One that fails is ignored, and recorded as an event. Replicas of one service may share an identity, and this doesn't tell those apart.
- **Only writers raise the latest revision and remove a writer,** so both take a publisher too. A reader takes the latest revision only from the store or from a publisher.
- **The right is evaluated at the latest revision,** which can always be read at, so a halt in raising it can't keep a new writer from joining. It is evaluated again every so often. A writer found not to be a member is removed. When there is no answer, a new one can't join. When that is because the replica itself is broken, one already on the list fails its readiness check, so that whatever runs the replicas takes it out of service. It takes no new writes, settles those under way, and leaves the list. It can join again once the right can be evaluated.
- **Only setup adds and retires publishers,** and it never leaves none. If an admin could, one who retired the last would stop every write for good, since writing the fact back takes a publisher.
- **Setup joins the list like any writer, each time it runs.** Its right to do so comes from the host it runs on, not from the subjectset, so it works when there are no publishers or their facts can't be read. It raises the latest revision to its own facts before it leaves, so the first writer to join finds itself a publisher.

A process that can change the database directly passes all of this by, so the database's own accounts have to be as narrow: only publishers and setup can change the list, the numbers and the latest revision. When a publisher is retired, its database account goes too.

Publishers trust one another. These checks keep everybody else out, and don't stop a publisher that is taken over: it can change another's number in the database, or set the latest revision too high. That is worse than a false fact, which can be retired, because the latest revision never goes down again.

## What it needs from the store

- **A conditional transaction.** The writer's transaction stores its items only if the writer is still on the list, though they are kept in different places. A removal at the same moment comes wholly before the transaction or wholly after it. Without this, a removed writer can still store a late write.
- **Current reads** of the list of writers and their numbers, of the latest revision, and of a write that had no answer. An old list can lack a writer that has joined, and an old read of a write can miss that it was stored.

DynamoDB, PostgreSQL, TiKV and SQLite can do both, though not all by default. In PostgreSQL the transaction has to lock the writer's row as it checks it. Running it as serializable isn't enough: PostgreSQL may put the write before a removal that was committed first, and store it. A store whose conditions reach only one partition, such as Cassandra, needs another way to keep a late write out.

## What it gives

- **Reads never wait on writes.** What is at or below the latest revision doesn't change, so a read takes no locks.
- **Most checks needn't read the latest revision from the store.** Each Check process can keep the newest it has heard of in memory. A check whose caller gives a revision at or below that runs at the newest one the process has heard of. One with no revision, or a later one, asks the store first, and so does a process that last asked too long ago. A message it was sent since doesn't count as asking, because one that was held up can look new.
- **An acknowledged write's [[revision-token]] is never ahead of the latest revision,** though a process may not have heard of it yet.
- **An answer at a revision can be kept for good,** since the same question at the same revision always has the same answer. A replay gives it again.

A copy of the data still has to have everything up to a revision before it answers there. An eventually consistent read doesn't show whether it does ([#331](https://github.com/dzong-labs/Sungma/issues/331)). A copy fed by one ordered stream can know, if the latest revision is sent down the same stream, after the writes it covers.

## What it costs

- **Every acknowledgement waits for every writer to publish.** The latest revision reaches a write only after each other writer has published a number at or past it. How often they publish sets how long that takes.
- **One slow write holds up the acknowledgement of later ones,** on every writer, until it is settled or its writer is removed. The limit is the longest that can take, apart from the removal itself.
- **A removed writer loses every write it hasn't stored yet,** not only the slow one.
- **Every transaction checks one more item,** out of the 100 it may hold. All of a writer's transactions check the same one.

## Other ways

| Option | For | Against |
| --- | --- | --- |
| Every write moves the head, on condition nobody moved it first | Simple, and the head is always closed. | It can't carry many writers, as [Writes take their order from the clock](writes-take-their-order-from-the-clock.md#the-current-behavior-is-broken) says. |
| One leader commits everybody's writes in batches, each on condition that the head hasn't moved | The head is always closed. No list of writers, and nothing to publish. A leader that was replaced finds the head moved, and stores nothing. | Batches commit one at a time, through one process, so that process sets the most that can be written. Writers wait while a new leader is chosen. |
| An in-flight table in the store, with an entry for each write | A dead writer's writes expire one by one. No idle writer has to publish. | Every write adds an entry before it is stamped, a round trip more, and the whole table is read over and over. |
| A floor: one number, raised to a fixed time behind the clock, that each write's transaction checks its stamp is above | No list of writers. A dead writer holds nothing up. | Every write waits that time to be acknowledged, and one slower than it is refused. Every write checks the one item that raising the floor changes. |
| **Each writer publishes its closed number** | A write is stamped on arrival, and costs no extra round trip. | A list of writers to keep, and every writer has to publish. Acknowledgements wait for the slowest writer, up to the limit, and a removed writer loses what it hasn't stored. |
| Acknowledge once stored, and let a read whose token is ahead wait | Acknowledgements don't wait for other writers. | Reads wait, and reads are what has to be fast. |
| Accept the race | Nothing to build. | A read can miss a write and find it a moment later, at the same revision. |

## What changes elsewhere

- **[Writes take their order from the clock](writes-take-their-order-from-the-clock.md):** a write no longer raises the latest revision to its own once stored, since an earlier write may be under way. The overlap that [Reads](writes-take-their-order-from-the-clock.md#reads) accepts goes away. Storing a fact's rows gets one condition, that the writer is on the list. The wait for the latest revision takes the place of `wait(stamped)`. In its tests, a write at 95 stored after one at 100 now keeps the latest revision below 95 until then, and a dead writer delays the acknowledgements of others, up to the limit.
- **[Writes commit through a write id](writes-commit-through-a-write-id.md):** such a write takes its revision at its commit, and is under way from then until the commit is settled, not while its items are being stored. The commit checks the list of writers.
- **[Write order](../specs/write-order.md#overlapping-writes):** it accepts that two reads at one revision can differ, and turns down waiting for writes in flight because nothing can know that a write exists while it sits in a socket. The writer that sent it knows. A write is acknowledged once the latest revision has reached it, not after `wait(stamped)` alone.

- **[Sungma's own authorization](../specs/sungma-authorization.md):** `sungma.root` gets a relation `publisher`, which admits only identities. The base facts name the first ones. No endpoint writes it, only setup, so it is an exception among the relations of the root. Setup run again joins the list of writers.

## Prior art

- **Lamport, [Time, Clocks, and the Ordering of Events in a Distributed System](https://lamport.azurewebsites.net/pubs/time-clocks.pdf) (1978).** A process can execute a command stamped T once it has learned of every command from every other process stamped at or before T. The paper assumes a fixed set of processes and messages that arrive in the order they were sent, and says that one failed process halts the system. The list of writers, the limit and the check in each transaction are for what those assumptions leave out.
- **Null messages, in simulations spread over many processes (Chandy and Misra, 1979, and Bryant independently).** A process with nothing to say sends a message that only promises nothing earlier will come. An idle writer's closed number is the same promise.
- **[Spanner](https://www.usenix.org/system/files/conference/osdi12/osdi12-final-16.pdf) (2012).** A replica answers reads up to its *safe time*, which stays below every transaction that is prepared and not committed. An idle group's leader promises a time that later writes will be after. Within a group, writes are applied in the order of their timestamps, which ours aren't.
- **[CockroachDB](https://github.com/cockroachdb/cockroach/blob/master/docs/RFCS/20180603_follower_reads.md).** Each node keeps track of its own writes under way and publishes a *closed timestamp*. A write that comes too late is moved to a later timestamp, where ours is refused.

## Tests

1. Of two overlapping writes on two writers, the later-stamped is stored first. The latest revision stays below the earlier one until that is stored, and the later one isn't acknowledged before then.
2. Two reads at one revision, at or below the latest, give the same answer whatever is stored between them.
3. A writer dies with a write under way. The latest revision passes that write once the writer is removed, and the write is refused if it arrives after.
4. A removed writer joins again. A write it sent before it was removed is still refused.
5. A writer joins and stamps while the latest revision is being raised, at every point in between. Its revision is above what the latest is raised to.
6. A closed number arrives late, or is lost. The latest revision stays where it is or rises less, and never passes a write under way.
7. The store never answers a write. The writer's closed number stays below it until the writer finds out what became of it.
8. A write times out, a read doesn't find it, and it is stored after that. The latest revision hasn't passed it.
9. A writer stamps a write between the two reads that make its closed number, at every point. The number stays below the write.
10. With no writes, the latest revision goes on rising.
11. A writer stops at every point from joining to leaving, before its first number included. The others' writes are acknowledged again within the limit and the time a removal takes.
12. A writer goes on publishing with a write it can never settle. The others' writes are acknowledged again within the same time.
13. A process stops hearing the others' numbers. It removes no writer that is well, and the latest revision goes on rising by the copies in the database.
14. The store refuses a write every time. The write ends at the first refusal, and holds nothing up.
15. A caller that isn't a publisher can't join, publish a number, or change the latest revision. A number from another identity than the one in the writer's place is ignored. Each try has an event.
16. A writer that is no longer a publisher is removed, and what it sends after that is refused.
17. One broken replica can't have its right to publish evaluated, and the others can. Its readiness check fails, it stamps nothing more, and it leaves the list once nothing is under way. The others go on.
18. A request to join is sent twice, and the second arrives after the writer was removed. The writer stays removed, and a write it stamped before is refused.
19. A write is stamped, its writer is removed and joins again, and the write is sent only then. It is refused.
20. Setup runs while writers run, and stalls after it stamps. The latest revision doesn't pass its facts until they are stored or never can be.
21. The last publisher can't be retired. With the publishers' facts unreadable, setup can still write them.

## Open

1. **Whether transactions that check the same item conflict in DynamoDB.** [Its documentation](https://docs.aws.amazon.com/amazondynamodb/latest/developerguide/transaction-apis.html) says that two transactions holding the same item conflict, and doesn't say whether that includes two that only check it. [One developer reports](https://www.repost.aws/questions/QUP7oi53yZTnaQqOIFJAYboA/concurrent-dynamodb-transactwriteitems-requests-with-same-conditioncheck) conflicts that stopped once the shared check was gone. A load test has to settle it. If they do conflict, a writer can have several places on the list, and each write checks one of them. The writer counts as removed only once all of them are gone.
2. **How often writers publish, and how long the limit is.** The limit has to be longer than publishing takes and than the clock's uncertainty, or writers that are well are removed over and over. The first sets how long an acknowledgement takes, against the cost of publishing. The second sets how long one writer can hold the others up, against removing one that was only slow.
3. **How readers hear of the latest revision,** apart from asking the store.
4. **A development clock.** The argument rests on readings that bound actual time. `DevClock` is a counter, so it holds for one writer only.
5. **When no writer's right to publish can be evaluated.** Bad data in the publishers' facts would do that. No replica is broken then, and if all of them left, writes would halt. Proposed: those already on the list stay, and an alarm is raised. Setup then repairs the facts. It has to be soon, since a writer that restarts meanwhile can't join. A replica has to be able to tell this from a fault of its own, for instance by whether the error names bad data.
