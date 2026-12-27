//! A write is acknowledged only once the clock's `earliest` is past its
//! stamp. Each write is polled by hand, so a wait that never ends fails the
//! test rather than hanging it.

use std::{
    future::Future,
    pin::{Pin, pin},
    sync::Arc,
    task::{Context, Poll, Waker},
};

use bounded_clock::{Clock, ClockFault, ManualClock, Nanos, Reading};
use sungma::revision::Revision;
use sungma_check::store::{FactReader, NamespaceReader};
use sungma_write::{
    store::{
        FactWrite::Insert, FactWriteError, FactWriter, NamespaceWrite, NamespaceWriteError,
        NamespaceWriter,
    },
    testkit::{
        TestResult,
        rows::{DOC, Memory, OWNER, declared, declaring, owner, reader},
    },
};

const STAMP: Revision = Revision(20);

struct Shared(Arc<ManualClock>);

impl Clock for Shared {
    fn now(&self) -> Result<Reading, ClockFault> {
        self.0.now()
    }

    fn wait(&self, reading: Reading) -> impl Future<Output = Result<(), ClockFault>> + Send {
        self.0.wait(reading)
    }
}

type Writer = sungma_node::Writer<Memory, Shared>;

fn reading(earliest: u64, latest: u64) -> Reading {
    Reading {
        earliest: Nanos(earliest),
        latest: Nanos(latest),
    }
}

async fn held() -> TestResult<(Memory, Arc<ManualClock>, Writer)> {
    let table = Memory::default();
    declared(&table).await?;
    let clock = Arc::new(ManualClock::new(reading(10, STAMP.0)));
    let writer = sungma_node::writer(&table, Shared(clock.clone()));
    Ok((table, clock, writer))
}

fn poll<F: Future>(write: Pin<&mut F>) -> Poll<F::Output> {
    write.poll(&mut Context::from_waker(Waker::noop()))
}

async fn committed<F: Future>(table: &Memory, write: Pin<&mut F>) -> TestResult {
    assert!(poll(write).is_pending(), "acknowledged without waiting");
    assert_eq!(reader(table).head().await?, STAMP);
    Ok(())
}

async fn acknowledged<F: Future>(
    table: &Memory,
    clock: &ManualClock,
    write: F,
) -> TestResult<F::Output> {
    let mut write = pin!(write);
    committed(table, write.as_mut()).await?;
    for earliest in [STAMP.0 - 1, STAMP.0] {
        clock.set(reading(earliest, 30));
        assert!(
            poll(write.as_mut()).is_pending(),
            "acknowledged with earliest at {earliest}"
        );
    }
    clock.set(reading(STAMP.0 + 1, 30));
    match poll(write) {
        Poll::Ready(output) => Ok(output),
        Poll::Pending => Err("still waiting with earliest past the stamp".into()),
    }
}

async fn faulted<F: Future>(
    table: &Memory,
    clock: &ManualClock,
    write: F,
) -> TestResult<F::Output> {
    let mut write = pin!(write);
    committed(table, write.as_mut()).await?;
    clock.fault(ClockFault::Drifted);
    match poll(write) {
        Poll::Ready(output) => Ok(output),
        Poll::Pending => Err("still waiting on a faulted clock".into()),
    }
}

#[tokio::test]
async fn a_fact_write_is_acknowledged_once_its_stamp_is_past() -> TestResult {
    let (table, clock, writer) = held().await?;
    let writes = [Insert(owner("a", "alice"))];
    let written = acknowledged(&table, &clock, writer.write(&writes)).await?;
    assert_eq!(written?, STAMP);
    Ok(())
}

#[tokio::test]
async fn a_namespace_write_is_acknowledged_once_its_stamp_is_past() -> TestResult {
    let (table, clock, writer) = held().await?;
    let version = NamespaceWrite::NewVersion {
        based_on: Revision(1),
        namespace: declaring(OWNER)?,
    };
    let written = acknowledged(&table, &clock, writer.write_namespace(DOC, version)).await?;
    assert_eq!(written?, STAMP);
    Ok(())
}

#[tokio::test]
async fn a_fault_in_a_fact_write_s_wait_leaves_it_stored() -> TestResult {
    let (table, clock, writer) = held().await?;
    let writes = [Insert(owner("a", "alice"))];
    let written = faulted(&table, &clock, writer.write(&writes)).await?;
    assert!(
        matches!(written, Err(FactWriteError::Clock(ClockFault::Drifted))),
        "{written:?}"
    );
    let set = owner("a", "alice").subjectset;
    assert_eq!(reader(&table).subjects(&set, STAMP).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_fault_in_a_namespace_write_s_wait_leaves_it_stored() -> TestResult {
    let (table, clock, writer) = held().await?;
    let retire = NamespaceWrite::Retire {
        based_on: Revision(1),
    };
    let written = faulted(&table, &clock, writer.write_namespace(DOC, retire)).await?;
    assert!(
        matches!(
            written,
            Err(NamespaceWriteError::Clock(ClockFault::Drifted))
        ),
        "{written:?}"
    );
    let reader = reader(&table);
    assert!(reader.version(DOC, Revision(STAMP.0 - 1)).await?.is_some());
    assert!(reader.version(DOC, STAMP).await?.is_none());
    Ok(())
}
