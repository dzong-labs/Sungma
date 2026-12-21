//! The row writer over the memory table.

use bounded_clock::{Clock, Nanos};
use sungma::revision::Revision;
use sungma_write::{rows::dev_clock, testkit::rows::MakeMemory};

sungma_write::row_writer_tests!(MakeMemory);

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_dev_clock_starts_after_the_head() -> TestResult {
    assert_eq!(dev_clock(Some(Revision(41))).now()?.latest, Nanos(42));
    assert_eq!(dev_clock(None).now()?.latest, Nanos(1));
    Ok(())
}
