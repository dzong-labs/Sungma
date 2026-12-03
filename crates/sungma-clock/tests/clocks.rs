//! Each clock against its contract, with NTP servers simulated on the
//! loopback interface.

use std::{
    future::Future,
    net::{SocketAddr, UdpSocket},
    pin::Pin,
    sync::{
        Arc, Barrier,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    task::{Context, Poll, Waker},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use parking_lot::Mutex;
use sungma::revision::Revision;
use sungma_clock::{Clock, ClockFault, Reading};
use sungma_clock::{
    ClockError, DevClock, FaultCounts, Leap, ManualClock, ManualTime, NtpClock, Refresh, Servers,
    SystemClock, TimeSource,
};
use tokio::time::timeout;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Runs a fake server on its own thread, reporting on stderr how it stopped
/// short, since a test thread that panicked would go unnoticed.
fn background(run: impl FnOnce() -> TestResult + Send + 'static) {
    thread::spawn(move || {
        if let Err(failed) = run() {
            eprintln!("a test server stopped: {failed}");
        }
    });
}

const SECOND: u64 = 1_000_000_000;

fn wall() -> TestResult<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(u64::try_from(since.as_nanos())?)
}

fn at(settled: u64, revision: u64) -> Reading {
    Reading {
        settled: Revision(settled),
        revision: Revision(revision),
    }
}

/// An NTP server that answers one request per entry in `ahead`, each time
/// that many seconds ahead of the client, with a root dispersion of 10 ms.
fn server(address: &str, ahead: Vec<u32>) -> TestResult<SocketAddr> {
    let socket = UdpSocket::bind(address)?;
    let address = socket.local_addr()?;
    background(move || {
        for seconds in ahead {
            let mut request = [0; 48];
            let (_, client) = socket.recv_from(&mut request)?;
            let sent = transmitted(&request);
            let now = sent.wrapping_add(u64::from(seconds) << 32).to_be_bytes();
            let mut reply = [0; 48];
            reply[0] = 0x24;
            reply[1] = 2;
            // 10 ms of root dispersion, in 16.16 fixed-point seconds.
            reply[8..12].copy_from_slice(&655u32.to_be_bytes());
            reply[24..32].copy_from_slice(&request[40..48]);
            reply[32..40].copy_from_slice(&now);
            reply[40..48].copy_from_slice(&now);
            socket.send_to(&reply, client)?;
        }
        Ok(())
    });
    Ok(address)
}

/// A request's transmit timestamp.
fn transmitted(request: &[u8; 48]) -> u64 {
    let [.., a, b, c, d, e, f, g, h] = *request;
    u64::from_be_bytes([a, b, c, d, e, f, g, h])
}

/// What a counting server answers, one request at a time.
#[derive(Clone, Copy)]
enum Answer {
    /// That many seconds ahead of the client.
    Ahead(i32),
    /// Kiss-o'-Death with this code.
    Kiss(&'static [u8; 4]),
    /// In step with the client, announcing this leap indicator.
    Leap(u8),
}

/// A server that gives `answers` in order and then stays silent, counting
/// every request it receives.
fn counting(answers: Vec<Answer>) -> TestResult<(SocketAddr, Arc<AtomicUsize>)> {
    let socket = UdpSocket::bind("127.0.0.1:0")?;
    let address = socket.local_addr()?;
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    background(move || {
        let mut answers = answers.into_iter();
        loop {
            let mut request = [0; 48];
            let (_, client) = socket.recv_from(&mut request)?;
            count.fetch_add(1, Ordering::SeqCst);
            let Some(answer) = answers.next() else {
                continue;
            };
            socket.send_to(&reply(&request, answer), client)?;
        }
    });
    Ok((address, asked))
}

/// The reply that gives `answer` to `request`, with a root dispersion of
/// 10 ms.
fn reply(request: &[u8; 48], answer: Answer) -> [u8; 48] {
    let sent = transmitted(request);
    let mut reply = [0; 48];
    reply[0] = 0x24;
    reply[1] = 2;
    reply[8..12].copy_from_slice(&655u32.to_be_bytes());
    reply[24..32].copy_from_slice(&request[40..48]);
    let mut now = sent;
    match answer {
        Answer::Ahead(seconds) => {
            now = sent.wrapping_add_signed(i64::from(seconds) << 32);
        }
        Answer::Kiss(code) => {
            reply[0] = 0xe4;
            reply[1] = 0;
            reply[12..16].copy_from_slice(code);
        }
        Answer::Leap(indicator) => reply[0] |= indicator << 6,
    }
    reply[32..40].copy_from_slice(&now.to_be_bytes());
    reply[40..48].copy_from_slice(&now.to_be_bytes());
    reply
}

/// Three servers in step with the client that each hold their answer until
/// all three have been asked, so only a client that asks them at once
/// hears from any of them.
fn gathered() -> TestResult<Vec<SocketAddr>> {
    let asked = Arc::new(Barrier::new(3));
    (0..3)
        .map(|_| {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            let address = socket.local_addr()?;
            let asked = asked.clone();
            background(move || {
                let mut request = [0; 48];
                let (_, client) = socket.recv_from(&mut request)?;
                asked.wait();
                let answer = reply(&request, Answer::Ahead(0));
                socket.send_to(&answer, client)?;
                Ok(())
            });
            Ok(address)
        })
        .collect()
}

fn asked(count: &AtomicUsize) -> usize {
    count.load(Ordering::SeqCst)
}

/// Three servers like [`server`], the fewest a sync takes.
fn trio(address: &str, ahead: Vec<u32>) -> TestResult<Vec<SocketAddr>> {
    (0..3).map(|_| server(address, ahead.clone())).collect()
}

/// Three counting servers giving the same answers.
fn counting_trio(answers: Vec<Answer>) -> TestResult<[SocketAddr; 3]> {
    Ok([
        counting(answers.clone())?.0,
        counting(answers.clone())?.0,
        counting(answers)?.0,
    ])
}

/// A server that never answers.
fn silent() -> TestResult<(UdpSocket, SocketAddr)> {
    let socket = UdpSocket::bind("127.0.0.1:0")?;
    let address = socket.local_addr()?;
    Ok((socket, address))
}

/// The servers' root dispersion, 655/65536 s, in nanoseconds.
const DISPERSION: u64 = 9_994_506;

/// Whether `clock` reads true time as the system clock plus `ahead`
/// seconds, within a bound of the servers' dispersion plus half the
/// loopback round trip.
fn reads_ahead(clock: &impl Clock, ahead: u64) -> TestResult {
    let before = wall()? + ahead * SECOND;
    let now = clock.now()?;
    let after = wall()? + ahead * SECOND;
    assert!(
        now.settled.0 <= after && before <= now.revision.0,
        "{now:?}"
    );
    let width = now.revision.0 - now.settled.0;
    assert!(width >= 2 * DISPERSION, "{width}");
    Ok(())
}

#[test]
fn a_dev_clock_counts_one_past_the_last_reading() {
    let clock = DevClock::default();
    assert_eq!(clock.now(), Ok(at(1, 1)));
    assert_eq!(clock.now(), Ok(at(2, 2)));
    let restarted = DevClock::starting_after(Revision(41));
    assert_eq!(restarted.now(), Ok(at(42, 42)));
}

#[tokio::test]
async fn a_dev_clock_wait_moves_the_counter_past_the_revision() -> TestResult {
    let clock = DevClock::default();
    clock.wait(at(9, 9)).await?;
    assert_eq!(clock.now(), Ok(at(10, 10)));
    clock.wait(at(3, 3)).await?;
    assert_eq!(clock.now(), Ok(at(11, 11)));
    Ok(())
}

/// Polls `wait` once, so a test sees whether it has ended without waiting.
fn poll<T>(wait: Pin<&mut impl Future<Output = T>>) -> Poll<T> {
    wait.poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn a_manual_clock_holds_a_wait_until_settled_passes() {
    let clock = ManualClock::new(at(5, 9));
    assert_eq!(clock.now(), Ok(at(5, 9)));
    let wait = clock.wait(at(5, 9));
    tokio::pin!(wait);
    assert!(poll(wait.as_mut()).is_pending());
    clock.set(at(9, 13));
    assert_eq!(clock.now(), Ok(at(9, 13)));
    assert!(poll(wait.as_mut()).is_pending());
    clock.set(at(10, 14));
    assert_eq!(poll(wait), Poll::Ready(Ok(())));
}

#[test]
fn a_manual_fault_ends_a_wait_and_every_reading() {
    let clock = ManualClock::new(at(5, 9));
    let wait = clock.wait(at(5, 9));
    tokio::pin!(wait);
    assert!(poll(wait.as_mut()).is_pending());
    clock.fault(ClockFault::Drifted);
    assert_eq!(poll(wait), Poll::Ready(Err(ClockFault::Drifted)));
    assert_eq!(clock.now(), Err(ClockFault::Drifted));
    clock.set(at(5, 9));
    assert_eq!(clock.now(), Ok(at(5, 9)));
}

#[test]
fn a_revision_stamped_past_the_clocks_reading_is_a_fault() {
    let clock = ManualClock::new(at(5, 9));
    assert_eq!(clock.observe(Revision(9)), Ok(()));
    assert_eq!(
        clock.observe(Revision(10)),
        Err(ClockFault::Behind {
            seen: Revision(10),
            revision: Revision(9)
        })
    );
    clock.fault(ClockFault::Unsynchronized);
    assert_eq!(clock.observe(Revision(1)), Err(ClockFault::Unsynchronized));
}

#[test]
fn an_ntp_clock_reads_the_servers_time() -> TestResult {
    let clock = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![3])?))?;
    reads_ahead(&clock, 3)?;
    Ok(())
}

#[test]
fn an_ntp_clock_reaches_a_server_over_ipv6() -> TestResult {
    if UdpSocket::bind("[::1]:0").is_ok() {
        let clock = NtpClock::sync(Servers::new(trio("[::1]:0", vec![0])?))?;
        reads_ahead(&clock, 0)?;
    }
    Ok(())
}

#[test]
fn servers_that_disagree_fail_the_sync() -> TestResult {
    let servers = [
        server("127.0.0.1:0", vec![0])?,
        server("127.0.0.1:0", vec![100])?,
        server("127.0.0.1:0", vec![200])?,
    ];
    assert!(matches!(
        NtpClock::sync(Servers::new(servers)),
        Err(ClockError::Disagree)
    ));
    Ok(())
}

#[test]
fn a_server_that_doesnt_answer_is_skipped() -> TestResult {
    let (_socket, quiet) = silent()?;
    let clock = NtpClock::sync(Servers::new(
        [vec![quiet], trio("127.0.0.1:0", vec![2])?].concat(),
    ))?;
    reads_ahead(&clock, 2)?;
    Ok(())
}

#[test]
fn a_sync_with_no_answer_fails() -> TestResult {
    let (_socket, quiet) = silent()?;
    assert!(matches!(
        NtpClock::sync(Servers::new([quiet])),
        Err(ClockError::Io(_))
    ));
    let none: [&str; 0] = [];
    assert!(matches!(
        NtpClock::sync(Servers::new(none)),
        Err(ClockError::NoServers)
    ));
    Ok(())
}

#[test]
fn a_resync_adds_to_the_window_and_a_failed_one_keeps_it() -> TestResult {
    let clock = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![3, 3])?))?;
    reads_ahead(&clock, 3)?;
    clock.resync()?;
    reads_ahead(&clock, 3)?;
    assert!(matches!(clock.resync(), Err(ClockError::Io(_))));
    reads_ahead(&clock, 3)?;
    Ok(())
}

#[test]
fn a_resync_that_disagrees_is_a_drift_and_starts_the_window_over() -> TestResult {
    let clock = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0, 50])?))?;
    reads_ahead(&clock, 0)?;
    assert!(matches!(
        clock.resync(),
        Err(ClockError::Fault(ClockFault::Drifted))
    ));
    reads_ahead(&clock, 50)?;
    Ok(())
}

#[tokio::test]
async fn an_ntp_clock_waits_until_settled_passes() -> TestResult {
    let clock = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0])?))?;
    let stamped = clock.now()?;
    timeout(Duration::from_secs(5), clock.wait(stamped)).await??;
    assert!(clock.now()?.settled > stamped.revision);
    Ok(())
}

#[tokio::test]
async fn the_system_clock_reads_true_time_and_waits_it_out() -> TestResult {
    // A server in step with the system clock, for a platform without a
    // bound of its own.
    let clock = SystemClock::detect(Servers::new(trio("127.0.0.1:0", vec![0])?))?;
    let before = wall()?;
    let now = clock.now()?;
    assert!(
        now.settled.0 <= wall()? && before <= now.revision.0,
        "{now:?}"
    );
    timeout(Duration::from_secs(5), clock.wait(now)).await??;
    assert!(clock.now()?.settled > now.revision);
    Ok(())
}

#[test]
fn a_system_clock_over_ntp_refreshes_with_a_new_sample() -> TestResult {
    let ntp = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0, 50])?))?;
    let clock = SystemClock::Ntp(ntp);
    reads_ahead(&clock, 0)?;
    assert!(matches!(
        clock.refresh(),
        Err(ClockError::Fault(ClockFault::Drifted))
    ));
    reads_ahead(&clock, 50)?;
    Ok(())
}

#[test]
fn a_system_clock_refresh_keeps_it_reading() -> TestResult {
    let clock = SystemClock::detect(Servers::new(trio("127.0.0.1:0", vec![0, 0])?))?;
    clock.refresh()?;
    let before = wall()?;
    let now = clock.now()?;
    assert!(
        now.settled.0 <= wall()? && before <= now.revision.0,
        "{now:?}"
    );
    Ok(())
}

#[test]
fn an_ntp_clock_reads_its_time_source() -> TestResult {
    let start = wall()?;
    let time = Arc::new(ManualTime::new(start));
    let clock = NtpClock::sync_with(Servers::new(trio("127.0.0.1:0", vec![3])?), time.clone())?;
    let reading = |clock: &NtpClock<Arc<ManualTime>>| -> TestResult<u64> {
        let now = clock.now()?;
        Ok((now.settled.0 + now.revision.0) / 2)
    };
    // NTP's fixed-point timestamps cost up to a nanosecond.
    assert!(reading(&clock)?.abs_diff(start + 3 * SECOND) <= 1);
    // Time stood still through the sync, so no round trip widens the bound
    // past the servers' dispersion.
    let now = clock.now()?;
    assert_eq!(now.revision.0 - now.settled.0, 2 * DISPERSION);
    time.advance(Duration::from_secs(1));
    assert!(reading(&clock)?.abs_diff(start + 4 * SECOND) <= 1);
    Ok(())
}

#[test]
fn a_small_step_either_way_widens_the_reading_by_its_size() -> TestResult {
    for by in [5_000_000, -5_000_000] {
        let (time, clock) = driven(1)?;
        let before = clock.now()?;
        time.step(by);
        let after = clock.now()?;
        // True time follows the monotonic clock, so the reading stays put
        // and widens by 5 ms on each side.
        assert_eq!(after.settled.0, before.settled.0 - 5_000_000);
        assert_eq!(after.revision.0, before.revision.0 + 5_000_000);
    }
    Ok(())
}

/// An NTP clock on clocks a test drives, synced to a server in step with
/// true time that answers `answers` times.
fn driven(answers: usize) -> TestResult<(Arc<ManualTime>, NtpClock<Arc<ManualTime>>)> {
    let time = Arc::new(ManualTime::new(wall()?));
    let servers = trio("127.0.0.1:0", vec![0; answers])?;
    let clock = NtpClock::sync_with(Servers::new(servers), time.clone())?;
    Ok((time, clock))
}

#[test]
fn a_step_either_way_faults_the_clock_until_a_resync() -> TestResult {
    for by in [20_000_000, -20_000_000] {
        let (time, clock) = driven(2)?;
        time.step(by);
        assert_eq!(clock.now(), Err(ClockFault::Jumped { by }));
        clock.resync()?;
        assert!(clock.now().is_ok());
    }
    Ok(())
}

#[test]
fn a_suspend_the_monotonic_clock_misses_is_a_jump() -> TestResult {
    let (time, clock) = driven(2)?;
    // The system clock catches up after a minute asleep; a monotonic clock
    // that stopped during the suspend didn't count it.
    time.step(60_000_000_000);
    assert_eq!(clock.now(), Err(ClockFault::Jumped { by: 60_000_000_000 }));
    clock.resync()?;
    assert!(clock.now().is_ok());
    Ok(())
}

#[test]
fn a_suspend_the_monotonic_clock_counts_widens_the_bound() -> TestResult {
    let (time, clock) = driven(1)?;
    let before = clock.now()?;
    time.advance(Duration::from_secs(60));
    let after = clock.now()?;
    let width = |reading: Reading| reading.revision.0 - reading.settled.0;
    // A minute of drift at 500 ppm is 30 ms each side.
    assert_eq!(width(after) - width(before), 60_000_000);
    // The server is in step with the system clock, which is true time.
    assert!(after.settled.0 <= time.wall() && time.wall() <= after.revision.0);
    Ok(())
}

#[test]
fn a_failed_resync_leaves_the_bound_growing_from_each_sample() -> TestResult {
    let (time, clock) = driven(1)?;
    let width = |reading: Reading| reading.revision.0 - reading.settled.0;
    let before = width(clock.now()?);
    time.advance(Duration::from_secs(10));
    assert!(matches!(clock.resync(), Err(ClockError::Io(_))));
    // Ten seconds of drift since the sample: 5 ms each side.
    assert_eq!(width(clock.now()?) - before, 10_000_000);
    Ok(())
}

#[tokio::test]
async fn a_long_outage_refuses_writes_instead_of_hanging_them() -> TestResult {
    let (time, clock) = driven(1)?;
    let stamped = clock.now()?;
    // 35 minutes without a sample: drift alone passes a one-second bound.
    time.advance(Duration::from_secs(35 * 60));
    assert_eq!(clock.now(), Err(ClockFault::Unsynchronized));
    let wait = timeout(Duration::from_secs(1), clock.wait(stamped)).await;
    assert_eq!(wait?, Err(ClockFault::Unsynchronized));
    assert!(matches!(clock.resync(), Err(ClockError::Io(_))));
    assert_eq!(clock.now(), Err(ClockFault::Unsynchronized));
    Ok(())
}

#[test]
fn a_falseticker_is_outvoted_and_named() -> TestResult {
    let honest = counting_trio(vec![Answer::Ahead(0)])?;
    let (wrong, _) = counting(vec![Answer::Ahead(100)])?;
    let servers: Vec<_> = honest.into_iter().chain([wrong]).collect();
    let clock = NtpClock::sync(Servers::new(servers))?;
    reads_ahead(&clock, 0)?;
    assert_eq!(clock.last_sync().falsetickers, vec![wrong.to_string()]);
    Ok(())
}

#[test]
fn two_wrong_servers_of_four_fail_the_sync() -> TestResult {
    let servers: Vec<_> = [0, 0, 100, -100]
        .into_iter()
        .map(|ahead| Ok(counting(vec![Answer::Ahead(ahead)])?.0))
        .collect::<TestResult<_>>()?;
    assert!(matches!(
        NtpClock::sync(Servers::new(servers)),
        Err(ClockError::Disagree)
    ));
    Ok(())
}

#[test]
fn a_sync_asks_every_server_at_once() -> TestResult {
    // Asked one after another, the first would wait out its timeout for
    // the others, and the sync would have one answer.
    let clock = NtpClock::sync(Servers::new(gathered()?))?;
    assert!(clock.last_sync().unanswered.is_empty());
    reads_ahead(&clock, 0)?;
    Ok(())
}

#[test]
fn a_rate_kiss_holds_the_server_off_for_twice_the_poll() -> TestResult {
    let time = Arc::new(ManualTime::new(wall()?));
    let (kisser, kissed) = counting(vec![
        Answer::Kiss(b"RATE"),
        Answer::Ahead(0),
        Answer::Ahead(0),
        Answer::Ahead(0),
    ])?;
    let honest = counting_trio(vec![Answer::Ahead(0); 7])?;
    let servers: Vec<_> = [kisser].into_iter().chain(honest).collect();
    let clock = NtpClock::sync_with(Servers::new(servers), time.clone())?;
    assert_eq!(
        clock.last_sync().kissed,
        vec![(kisser.to_string(), *b"RATE")]
    );
    clock.resync()?;
    assert_eq!(asked(&kissed), 1);
    time.advance(Duration::from_secs(127));
    clock.resync()?;
    assert_eq!(asked(&kissed), 1);
    time.advance(Duration::from_secs(1));
    clock.resync()?;
    assert_eq!(asked(&kissed), 2);
    assert!(clock.last_sync().kissed.is_empty());
    // That ask held the server for the raised poll again, but its answer
    // halved the poll back to 64 s: a spoofed RATE wears off.
    time.advance(Duration::from_secs(127));
    clock.resync()?;
    assert_eq!(asked(&kissed), 2);
    time.advance(Duration::from_secs(1));
    clock.resync()?;
    assert_eq!(asked(&kissed), 3);
    clock.resync()?;
    assert_eq!(asked(&kissed), 4);
    Ok(())
}

#[test]
fn a_deny_kiss_holds_the_server_for_1024_seconds() -> TestResult {
    let time = Arc::new(ManualTime::new(wall()?));
    let (denier, denied) = counting(vec![Answer::Kiss(b"DENY"), Answer::Ahead(0)])?;
    let honest = counting_trio(vec![Answer::Ahead(0); 3])?;
    let servers = [vec![denier], honest.to_vec()].concat();
    let clock = NtpClock::sync_with(Servers::new(servers), time.clone())?;
    assert_eq!(clock.last_sync().denied, vec![denier.to_string()]);
    time.advance(Duration::from_secs(1_023));
    clock.resync()?;
    assert_eq!(asked(&denied), 1);
    // A denied server is listed on every sync while it is held.
    assert_eq!(clock.last_sync().denied, vec![denier.to_string()]);
    assert!(clock.last_sync().kissed.is_empty());
    assert!(clock.last_sync().overridden.is_empty());
    // Kisses aren't authenticated, so the hold ends, and an answer clears it.
    time.advance(Duration::from_secs(1));
    clock.resync()?;
    assert_eq!(asked(&denied), 2);
    assert!(clock.last_sync().denied.is_empty());
    let (alone, _) = counting(vec![Answer::Kiss(b"DENY")])?;
    assert!(matches!(
        NtpClock::sync(Servers::new([alone])),
        Err(ClockError::Kiss(code)) if &code == b"DENY"
    ));
    Ok(())
}

#[test]
fn kisses_that_would_break_quorum_are_overridden() -> TestResult {
    let time = Arc::new(ManualTime::new(wall()?));
    let servers = counting_trio(vec![
        Answer::Ahead(0),
        Answer::Kiss(b"DENY"),
        Answer::Ahead(0),
    ])?;
    let clock = NtpClock::sync_with(Servers::new(servers), time.clone())?;
    assert!(matches!(clock.resync(), Err(ClockError::Kiss(code)) if &code == b"DENY"));
    // All three are held, so honoring them would leave none: all are asked.
    clock.resync()?;
    let names: Vec<_> = servers.iter().map(SocketAddr::to_string).collect();
    assert_eq!(clock.last_sync().overridden, names);
    assert!(clock.last_sync().denied.is_empty());
    Ok(())
}

#[test]
fn only_as_many_kisses_as_quorum_needs_are_overridden_soonest_first() -> TestResult {
    let time = Arc::new(ManualTime::new(wall()?));
    let (first, _) = counting(vec![Answer::Kiss(b"RATE"), Answer::Ahead(0)])?;
    let (second, asked_second) = counting(vec![Answer::Ahead(0), Answer::Kiss(b"RATE")])?;
    let honest = [
        counting(vec![Answer::Ahead(0); 3])?.0,
        counting(vec![Answer::Ahead(0); 3])?.0,
    ];
    let servers: Vec<_> = [first, second].into_iter().chain(honest).collect();
    let clock = NtpClock::sync_with(Servers::new(servers), time.clone())?;
    time.advance(Duration::from_secs(1));
    // The second server kisses too, leaving two answers.
    assert!(matches!(
        clock.resync(),
        Err(ClockError::TooFewAnswers { answered: 2 })
    ));
    // Two are askable, so one held server is asked: the one whose hold
    // ends first.
    clock.resync()?;
    assert_eq!(clock.last_sync().overridden, vec![first.to_string()]);
    assert_eq!(asked(&asked_second), 2);
    Ok(())
}

#[test]
fn a_kiss_that_leaves_quorum_is_honored() -> TestResult {
    let time = Arc::new(ManualTime::new(wall()?));
    let (kisser, kissed) = counting(vec![Answer::Kiss(b"RATE")])?;
    let honest = counting_trio(vec![Answer::Ahead(0); 2])?;
    let servers = [vec![kisser], honest.to_vec()].concat();
    let clock = NtpClock::sync_with(Servers::new(servers), time.clone())?;
    clock.resync()?;
    assert_eq!(asked(&kissed), 1);
    assert!(clock.last_sync().overridden.is_empty());
    Ok(())
}

#[test]
fn a_name_is_resolved_again_on_every_sync() -> TestResult {
    let (first, asked_first) = counting(vec![Answer::Ahead(0)])?;
    let (second, asked_second) = counting(vec![Answer::Ahead(0)])?;
    let others = counting_trio(vec![Answer::Ahead(0); 2])?;
    let address = Arc::new(Mutex::new(first));
    let resolving = address.clone();
    let servers = Servers::new(["moving.test:123", "b.test:123", "c.test:123"]).resolving_with(
        move |name: &str| {
            Ok(vec![match name {
                "moving.test:123" => *resolving.lock(),
                "b.test:123" => others[0],
                _ => others[1],
            }])
        },
    );
    let clock = NtpClock::sync(servers)?;
    *address.lock() = second;
    clock.resync()?;
    assert_eq!((asked(&asked_first), asked(&asked_second)), (1, 1));
    Ok(())
}

#[test]
fn a_failed_resync_reports_what_it_found() -> TestResult {
    let servers = counting_trio(vec![Answer::Ahead(0)])?;
    let clock = NtpClock::sync(Servers::new(servers))?;
    assert!(clock.last_sync().unanswered.is_empty());
    assert!(matches!(clock.resync(), Err(ClockError::Io(_))));
    let names: Vec<_> = servers.iter().map(SocketAddr::to_string).collect();
    assert_eq!(clock.last_sync().unanswered, names);
    Ok(())
}

#[test]
fn a_leap_second_a_server_announces_is_noted() -> TestResult {
    for (indicator, leap) in [(0, None), (1, Some(Leap::Insert)), (2, Some(Leap::Delete))] {
        let servers = counting_trio(vec![Answer::Leap(indicator)])?;
        let clock = NtpClock::sync(Servers::new(servers))?;
        assert_eq!(clock.last_sync().leap, leap);
    }
    Ok(())
}

#[test]
fn a_refresh_takes_a_sample_from_the_servers() -> TestResult {
    let ntp = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0, 50])?))?;
    assert!(matches!(
        Refresh::refresh(&ntp),
        Err(ClockError::Fault(ClockFault::Drifted))
    ));
    reads_ahead(&ntp, 50)?;
    let ntp = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0, 50])?))?;
    let system = SystemClock::Ntp(ntp);
    assert!(matches!(
        Refresh::refresh(&system),
        Err(ClockError::Fault(ClockFault::Drifted))
    ));
    reads_ahead(&system, 50)?;
    Ok(())
}

#[test]
fn two_of_three_agreeing_servers_pass_the_sync() -> TestResult {
    let honest = counting_trio(vec![Answer::Ahead(0)])?;
    let (wrong, _) = counting(vec![Answer::Ahead(100)])?;
    let clock = NtpClock::sync(Servers::new([honest[0], honest[1], wrong]))?;
    reads_ahead(&clock, 0)?;
    assert_eq!(clock.last_sync().falsetickers, vec![wrong.to_string()]);
    Ok(())
}

#[test]
fn fewer_than_three_answers_fail_the_sync_and_are_reported() -> TestResult {
    let (_quiet, unreachable) = silent()?;
    let two = [
        counting(vec![Answer::Ahead(0)])?.0,
        unreachable,
        counting(vec![Answer::Ahead(0)])?.0,
    ];
    assert!(matches!(
        NtpClock::sync(Servers::new(two)),
        Err(ClockError::TooFewAnswers { answered: 2 })
    ));
    // Four servers, two of them gone by the resync: the two that agree
    // aren't enough, and the window stays as it was.
    let staying = counting_trio(vec![Answer::Ahead(0); 2])?;
    let (leaving, _) = counting(vec![Answer::Ahead(0)])?;
    let servers = [staying[0], staying[1], leaving, unreachable];
    let clock = NtpClock::sync(Servers::new(servers))?;
    let before = clock.now()?;
    assert!(matches!(
        clock.resync(),
        Err(ClockError::TooFewAnswers { answered: 2 })
    ));
    assert_eq!(
        clock.last_sync().unanswered,
        vec![leaving.to_string(), unreachable.to_string()]
    );
    let after = clock.now()?;
    assert!(after.revision.0 - after.settled.0 >= before.revision.0 - before.settled.0);
    assert_eq!(
        ClockError::TooFewAnswers { answered: 2 }.to_string(),
        "2 of the NTP servers answered; a sync needs 3"
    );
    Ok(())
}

#[test]
fn a_status_reports_the_clock_without_counting_or_disturbing_it() -> TestResult {
    let (time, clock) = driven(3)?;
    let status = clock.status();
    // No round trip on frozen clocks: twice the 9.99 ms root dispersion.
    assert_eq!(status.width, Some(19_989_012));
    assert_eq!(status.fault, None);
    assert_eq!(status.faults, FaultCounts::default());
    assert_eq!(status.since_sample, Some(Duration::ZERO));
    assert_eq!(status.failed_syncs, 0);
    assert_eq!(status.drift.map(|drift| drift.allowance), Some(500_000));
    assert!(
        status
            .last_sync
            .is_some_and(|report| report.unanswered.is_empty())
    );
    time.advance(Duration::from_secs(7));
    assert_eq!(clock.status().since_sample, Some(Duration::from_secs(7)));
    time.step(20_000_000);
    let status = clock.status();
    assert_eq!(status.fault, Some(ClockFault::Jumped { by: 20_000_000 }));
    assert_eq!(status.faults.jumped, 0);
    assert!(clock.now().is_err());
    assert_eq!(clock.status().faults.jumped, 1);
    clock.resync()?;
    assert!(clock.observe(Revision(u64::MAX)).is_err());
    assert_eq!(clock.status().faults.behind, 1);
    clock.resync()?;
    assert!(matches!(clock.resync(), Err(ClockError::Io(_))));
    assert_eq!(clock.status().failed_syncs, 1);
    Ok(())
}

#[test]
fn a_drift_found_by_a_resync_is_counted() -> TestResult {
    let clock = NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0, 50])?))?;
    assert!(clock.resync().is_err());
    let status = clock.status();
    assert_eq!((status.faults.drifted, status.failed_syncs), (1, 0));
    let system = SystemClock::Ntp(NtpClock::sync(Servers::new(trio("127.0.0.1:0", vec![0])?))?);
    assert_eq!(system.status().fault, None);
    assert!(system.observe(Revision(u64::MAX)).is_err());
    assert_eq!(system.status().faults.behind, 1);
    Ok(())
}

/// An address nothing listens on: a socket bound, then closed.
fn closed() -> TestResult<SocketAddr> {
    Ok(UdpSocket::bind("127.0.0.1:0")?.local_addr()?)
}

/// The good server a test name resolves to.
fn pick(good: &[SocketAddr; 3], name: &str) -> SocketAddr {
    match name {
        "a.test:123" => good[0],
        "b.test:123" => good[1],
        _ => good[2],
    }
}

#[test]
fn an_address_that_refuses_gives_way_to_the_next() -> TestResult {
    let good = counting_trio(vec![Answer::Ahead(0)])?;
    let refusing = closed()?;
    let names = ["a.test:123", "b.test:123", "c.test:123"];
    let servers =
        Servers::new(names).resolving_with(move |name: &str| Ok(vec![refusing, pick(&good, name)]));
    let clock = NtpClock::sync(servers)?;
    assert!(clock.last_sync().unanswered.is_empty());
    Ok(())
}

#[test]
fn a_slow_resolver_leaves_its_server_unanswered_in_time() -> TestResult {
    let good = counting_trio(vec![Answer::Ahead(0)])?;
    let names = ["a.test:123", "b.test:123", "c.test:123", "slow.test:123"];
    // The slow lookup holds until the test lets it go, or for a minute
    // should the sync wait on it.
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let finished = Arc::new(AtomicBool::new(false));
    let done = finished.clone();
    let servers = Servers::new(names).resolving_with(move |name: &str| {
        if name == "slow.test:123" {
            let _ = released.lock().recv_timeout(Duration::from_secs(60));
            done.store(true, Ordering::SeqCst);
        }
        Ok(vec![pick(&good, name)])
    });
    let clock = NtpClock::sync(servers)?;
    // The sync ended while the lookup was still running.
    assert!(!finished.load(Ordering::SeqCst));
    assert_eq!(
        clock.last_sync().unanswered,
        vec!["slow.test:123".to_owned()]
    );
    drop(release);
    Ok(())
}

#[test]
fn a_silent_address_gives_the_next_its_share_of_the_time() -> TestResult {
    let good = counting_trio(vec![Answer::Ahead(0)])?;
    let (_quiet, silent_address) = silent()?;
    let names = ["a.test:123", "b.test:123", "c.test:123"];
    let servers = Servers::new(names)
        .resolving_with(move |name: &str| Ok(vec![silent_address, pick(&good, name)]));
    // Half the second waiting on the silent address, then the good one.
    let clock = NtpClock::sync(servers)?;
    assert!(clock.last_sync().unanswered.is_empty());
    Ok(())
}
