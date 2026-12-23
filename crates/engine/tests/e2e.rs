//! End-to-end: the engine downloads from a labserver (with faults) and the file is verified
//! byte for byte against the generator.

use mdm_engine::cookies::CookieJar;
use mdm_engine::{Destination, Download, FileHook, Options, Request};
use mdm_labserver::{Config, Faults, LabServer, LogEntry, content};
use std::sync::Arc;

#[path = "support/resume.rs"]
mod resume;
use resume::on_disk;

/// How long a test waits for the lab server's log to take in every request (`settled`).
const SETTLE: std::time::Duration = std::time::Duration::from_secs(20);

async fn server(faults: &str) -> LabServer {
    LabServer::start(Config {
        faults: Faults::parse(faults).unwrap(),
        ..Config::default()
    })
    .await
    .unwrap()
}

fn fast_opts() -> Options {
    Options {
        retry_delay: std::time::Duration::from_millis(50),
        ..Options::default()
    }
}

/// The length of the file at `path` if it holds the lab's content for `seed` from its first byte,
/// compared a piece at a time. Read whole beside a copy of what it should hold, the busy-disk
/// test's 1 GiB file took 2 GiB of memory at once: in a 32-bit test process (Windows x86), with
/// the other tests' files in memory too, that allocation failed now and then and aborted the
/// whole suite ("memory allocation of 1073741824 bytes failed").
fn content_len(path: &std::path::Path, seed: u64) -> Option<u64> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).unwrap();
    let (mut got, mut want) = (vec![0; 4 << 20], vec![0; 4 << 20]);
    let mut at = 0u64;
    loop {
        let n = file.read(&mut got).unwrap();
        if n == 0 {
            return Some(at);
        }
        content::fill(seed, at, &mut want[..n]);
        if got[..n] != want[..n] {
            return None;
        }
        at += n as u64;
    }
}

/// Download `path` from `s` into a temp dir; returns the log and the verified size.
async fn fetch(s: &LabServer, path: &str, seed: u64, opts: Options) -> (Vec<LogEntry>, u64) {
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, opts)
        .wait()
        .await
        .expect("download succeeds");
    let len = content_len(&out.path, seed).expect("content mismatch");
    assert_eq!(len, out.size);
    // The server logs a request when its response body is dropped, which can trail the client:
    // wait until every one is in the log (and its connection slot is free).
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    (s.log(), out.size)
}

fn max_concurrent(log: &[LogEntry]) -> usize {
    let mut edges: Vec<(u64, i32)> = log
        .iter()
        .flat_map(|e| [(e.t_start_ms, 1), (e.t_end_ms, -1)])
        .collect();
    edges.sort();
    edges
        .iter()
        .scan(0, |n, (_, d)| {
            *n += d;
            Some(*n)
        })
        .max()
        .unwrap_or(0) as usize
}

#[tokio::test]
async fn segmented_download_uses_many_connections() {
    let s = server("rate=4M").await;
    let (log, size) = fetch(&s, "/gen/8M/a.bin?seed=1", 1, fast_opts()).await;
    assert_eq!(size, 8 << 20);
    // The probe plus one ranged request per other connection (more only if a split happens,
    // which depends on timing when all connections run at the same speed).
    let ranged = log.iter().filter(|e| e.status == 206).count();
    let others = Options::default().max_connections as usize - 1;
    assert!(
        ranged >= others,
        "expected ≥ {others} ranged requests, got {ranged}"
    );
    assert!(max_concurrent(&log) >= 4, "connections ran in parallel");
}

/// How far into the file data lies once `at_least` bytes have arrived, the order on or off.
async fn furthest_data(sequential: bool, at_least: u64) -> u64 {
    let s = server("rate=2M").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/128M/v.bin?seed=7").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, fast_opts());
    // Before the planner exists: the order must still reach it.
    dl.set_sequential(sequential);
    loop {
        let snap = dl.snapshot();
        if snap.downloaded >= at_least {
            dl.cancel();
            return snap
                .segments
                .iter()
                .filter(|g| g.cursor > g.start)
                .map(|g| g.cursor)
                .max()
                .unwrap_or(0);
        }
        assert!(snap.error.is_none(), "{:?}", snap.error);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn preview_order_downloads_from_the_start() {
    const MB: u64 = 1 << 20;
    // Usual order: the connections spread over the whole file.
    let spread = furthest_data(false, 16 * MB).await;
    assert!(spread > 64 * MB, "usual order reached only {spread}");
    // Sequential: everything is in the front, within the connections' 4 MB chunks.
    let front = furthest_data(true, 16 * MB).await;
    assert!(front <= 56 * MB, "sequential order reached {front}");
}

#[tokio::test]
async fn connections_skip_a_dead_address() {
    let s = server("").await;
    let port = s.url("/").parse::<url::Url>().unwrap().port().unwrap();
    // The host's first address never answers (TEST-NET-1); the second is the lab server.
    // A connect timeout long enough that waiting on the dead address can't pass for a slow
    // machine (#136): 60 s per address, against the 30 s the whole download is given.
    let opts = Options {
        hosts: vec![(
            "mirror.test".into(),
            vec!["192.0.2.1".parse().unwrap(), "127.0.0.1".parse().unwrap()],
        )],
        connect_timeout: std::time::Duration::from_secs(120),
        ..Options::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: format!("http://mirror.test:{port}/gen/2M?seed=19")
            .parse()
            .unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    // Without the race every connection would wait 60 s on the dead address (half the connect
    // timeout) before trying the next. A 3 s budget failed on a starved CPU, where 2 MiB alone
    // can take longer (#136).
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        Download::start(req, opts).wait(),
    )
    .await
    .expect("the connections waited for the dead address")
    .expect("completes");
    let mut want = vec![0; 2 << 20];
    content::fill(19, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
}

#[tokio::test]
async fn a_slow_download_does_not_rewrite_its_state_every_tick() {
    let s = server("rate=4K").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/1M/slow.bin?seed=22").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        save_interval: std::time::Duration::from_millis(50),
        ..fast_opts()
    };
    let dl = Download::start(req, opts);
    let state = loop {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if let Some(f) = dl.snapshot().file {
            let p = mdm_engine::state::state_path(&f);
            if p.exists() {
                break p;
            }
        }
    };
    let first = std::fs::read(&state).unwrap();
    // Save ticks while bytes trickle in: no flush is due, nothing is rewritten. Waits for the
    // bytes themselves, not a time (#201: on a starved CPU none had come in a second): the first
    // ones, then more, over at least a second (20 ticks; fewer on a starved CPU, never none).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let running = &dl;
    let bytes_in = move |more_than: u64| async move {
        while running.snapshot().downloaded <= more_than {
            assert!(std::time::Instant::now() < deadline, "no bytes came in");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        running.snapshot().downloaded
    };
    let ticks = tokio::time::sleep(std::time::Duration::from_secs(1));
    let early = bytes_in(0).await;
    bytes_in(early).await;
    ticks.await;
    assert_eq!(
        std::fs::read(&state).unwrap(),
        first,
        "rewritten between flushes"
    );
    // Pausing always flushes and records the progress.
    dl.cancel();
    let _ = dl.wait().await;
    let last = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(last.downloaded() > 0);
    assert_ne!(std::fs::read(&state).unwrap(), first);
}

#[tokio::test]
async fn a_global_cap_is_shared_by_all_downloads() {
    let s = server("").await;
    // Timed from the cap's start: its budget builds up from then on, however long the
    // downloads take to start (a burst of up to a second's), so 2 MiB can't take less than 2 s.
    let started = std::time::Instant::now();
    let global = std::sync::Arc::new(mdm_engine::limiter::Limiter::new(Some(1 << 20)));
    let opts = Options {
        global: Some(global),
        ..fast_opts()
    };
    let (a, b) = tokio::join!(
        fetch(&s, "/gen/1M/a.bin?seed=25", 25, opts.clone()),
        fetch(&s, "/gen/1M/b.bin?seed=26", 26, opts.clone()),
    );
    assert_eq!((a.1, b.1), (1 << 20, 1 << 20));
    // 2 MiB through one 1 MiB/s cap.
    let took = started.elapsed();
    assert!(
        took >= std::time::Duration::from_millis(1700),
        "took {took:?}"
    );
}

/// The SHA-256 of generated content `seed` of `size` bytes.
fn sha256_of(seed: u64, size: usize) -> mdm_engine::verify::Hash {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("want");
    let mut want = vec![0; size];
    content::fill(seed, 0, &mut want);
    std::fs::write(&p, &want).unwrap();
    let algo = mdm_engine::verify::Algo::Sha256;
    mdm_engine::verify::Hash {
        algo,
        value: mdm_engine::verify::digest(&p, algo).unwrap(),
        origin: mdm_engine::verify::Origin::User,
    }
}

/// The real MD5 of generated content `seed` of `size` bytes, as a `Content-MD5` value
/// (base64), %-encoded for a query.
fn content_md5_of(seed: u64, size: usize) -> String {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("want");
    let mut want = vec![0; size];
    content::fill(seed, 0, &mut want);
    std::fs::write(&p, &want).unwrap();
    let md5 = mdm_engine::verify::digest(&p, mdm_engine::verify::Algo::Md5).unwrap();
    base64::engine::general_purpose::STANDARD
        .encode(md5)
        .replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D")
}

/// Downloads `path` from `s` into a temp dir with `opts` to its end: the outcome, the events
/// and the folder.
async fn to_its_end(
    s: &LabServer,
    path: &str,
    opts: Options,
) -> (
    Result<mdm_engine::Outcome, mdm_engine::Error>,
    mdm_engine::Snapshot,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, opts);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let snap = loop {
        let snap = dl.snapshot();
        if matches!(
            snap.state,
            mdm_engine::download::State::Done | mdm_engine::download::State::Failed
        ) {
            break snap;
        }
        assert!(std::time::Instant::now() < deadline, "never ended");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    (dl.wait().await, snap, dir)
}

fn said(snap: &mdm_engine::Snapshot, part: &str) -> bool {
    snap.events.iter().any(|e| e.text.contains(part))
}

/// #2064: a server that announces a Content-MD5 its file doesn't have (the object as it stores
/// it) no longer fails the download: it completes, the file kept whole, with a warning.
#[tokio::test]
async fn a_servers_wrong_checksum_completes_with_a_warning() {
    let s = server("content_md5=wrong").await;
    let (out, snap, dir) = to_its_end(&s, "/gen/1M/served.bin?seed=31", fast_opts()).await;
    let out = out.expect("completes");
    assert_eq!(
        out.checksum_warning,
        Some(mdm_engine::verify::Algo::Md5),
        "with a warning"
    );
    assert_eq!(snap.checksum_warning, Some(mdm_engine::verify::Algo::Md5));
    assert_eq!(content_len(&out.path, 31), Some(1 << 20), "the file whole");
    assert_eq!(out.path, dir.path().join("served.bin"));
    assert!(!dir.path().join("served.bin.mdm.part").exists());
    assert!(
        said(&snap, "the server's MD5 checksum didn't match"),
        "{:?}",
        snap.events
    );
    assert!(!said(&snap, "Checksum verified"));
}

/// The server's right Content-MD5 is still checked, and says so; no warning.
#[tokio::test]
async fn a_servers_right_checksum_is_verified() {
    let s = server("").await;
    let md5 = content_md5_of(32, 1 << 20);
    let (out, snap, _dir) = to_its_end(
        &s,
        &format!("/gen/1M/right.bin?seed=32&content_md5={md5}"),
        fast_opts(),
    )
    .await;
    assert_eq!(out.expect("completes").checksum_warning, None);
    assert!(said(&snap, "Checksum verified (MD5)"), "{:?}", snap.events);
}

/// A checksum the user gave still must match, whatever the server announces: a wrong one fails
/// (the data kept), a right one wins over the server's wrong one.
#[tokio::test]
async fn a_users_checksum_still_must_match() {
    let s = server("content_md5=wrong").await;
    let wrong = Options {
        checksum: Some(sha256_of(99, 1 << 20)),
        ..fast_opts()
    };
    let (out, _, dir) = to_its_end(&s, "/gen/1M/typed.bin?seed=33", wrong).await;
    let err = out.unwrap_err();
    assert!(
        matches!(err, mdm_engine::Error::ChecksumMismatch("SHA-256")),
        "{err}"
    );
    assert!(dir.path().join("typed.bin.mdm.part").exists(), "kept");
    assert!(!dir.path().join("typed.bin").exists());
    // A published one (a hub's digest) binds as the user's does.
    let published = Options {
        checksum: Some(sha256_of(99, 1 << 20).published()),
        ..fast_opts()
    };
    let (out, _, _dir) = to_its_end(&s, "/gen/1M/hub.bin?seed=34", published).await;
    assert!(matches!(
        out.unwrap_err(),
        mdm_engine::Error::ChecksumMismatch("SHA-256")
    ));
    let right = Options {
        checksum: Some(sha256_of(35, 1 << 20)),
        ..fast_opts()
    };
    let (out, snap, _dir) = to_its_end(&s, "/gen/1M/ok.bin?seed=35", right).await;
    assert_eq!(out.expect("completes").checksum_warning, None);
    assert!(said(&snap, "Checksum verified (SHA-256)"));
}

/// #2064, PikPak's answer: a Content-MD5 beside `x-oss-meta-encode: 1` (an object stored
/// encoded, decoded as it is served) is no promise about the bytes sent: not checked at all.
#[tokio::test]
async fn an_object_stored_encoded_is_not_checked() {
    let s = server("content_md5=wrong&oss_encode=1").await;
    let (out, snap, _dir) = to_its_end(&s, "/gen/1M/pikpak.bin?seed=36", fast_opts()).await;
    let out = out.expect("completes");
    assert_eq!(out.checksum_warning, None);
    assert_eq!(content_len(&out.path, 36), Some(1 << 20));
    assert!(
        !snap
            .events
            .iter()
            .any(|e| e.text.to_ascii_lowercase().contains("checksum")),
        "{:?}",
        snap.events
    );
}

#[tokio::test]
async fn a_known_checksum_is_verified() {
    let s = server("").await;
    let opts = Options {
        checksum: Some(sha256_of(27, 1 << 20)),
        ..fast_opts()
    };
    let (_, size) = fetch(&s, "/gen/1M/ok.bin?seed=27", 27, opts).await;
    assert_eq!(size, 1 << 20);
}

#[tokio::test]
async fn a_wrong_checksum_fails_and_keeps_the_data() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/1M/bad.bin?seed=28").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        checksum: Some(sha256_of(99, 1 << 20)),
        ..fast_opts()
    };
    let err = Download::start(req, opts).wait().await.unwrap_err();
    assert!(
        matches!(err, mdm_engine::Error::ChecksumMismatch("SHA-256")),
        "{err}"
    );
    assert!(
        dir.path().join("bad.bin.mdm.part").exists(),
        "the data is kept"
    );
    assert!(!dir.path().join("bad.bin").exists());
}

#[tokio::test]
async fn the_event_log_tells_what_happened() {
    // Every response is cut after 300 KiB, so a retry is certain (#123). Cutting only every
    // third request left it to timing: on a busy machine that request could be a part under
    // 300 KiB, be taken over before it got there, or be cut after its part was already done,
    // and the download then had nothing to retry.
    let s = server("rate=8M&drop_after=300K").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/4M/log.bin?seed=29").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, fast_opts());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let snap = loop {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let snap = dl.snapshot();
        if snap.state == mdm_engine::download::State::Done {
            break snap;
        }
        assert!(std::time::Instant::now() < deadline, "never finished");
    };
    let texts: Vec<&str> = snap.events.iter().map(|e| e.text.as_str()).collect();
    assert!(texts[0].starts_with("Connected to 127.0.0.1"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("retrying")), "{texts:?}");
    assert!(texts.last().unwrap().starts_with("Complete"), "{texts:?}");
    assert!(snap.events.windows(2).all(|w| w[0].seq < w[1].seq));
}

#[tokio::test]
async fn a_host_connection_limit_is_learned_and_reused() {
    // The cap is learned from the connections seen receiving at once when others are refused.
    // On a starved CPU the first connection (the probe) could finish its part before the second
    // had its first bytes, so only one was ever seen and the cap learned was 1 (#136). Now the
    // byte at 256 KiB, inside the probe's part however the file is split, is held back until
    // the cap is learned: the probe keeps receiving while the other connection fetches the rest.
    let s = server("rate=2M&max_conns=2&stall_at=256K").await;
    let limits = std::sync::Arc::new(mdm_engine::hosts::HostLimits::default());
    let opts = Options {
        host_limits: Some(limits.clone()),
        ..fast_opts()
    };
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/4M/a.bin?seed=30").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, opts.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while limits.cap("127.0.0.1") != Some(2) {
        assert!(
            std::time::Instant::now() < deadline,
            "the cap learned: {:?}",
            limits.learned()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    s.set_faults(Faults::parse("rate=2M&max_conns=2").unwrap());
    let out = dl.wait().await.expect("download succeeds");
    let mut want = vec![0; 4 << 20];
    content::fill(30, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    // Every request of the first download has ended and given its slot back.
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    assert!(s.log().iter().any(|e| e.outcome == "fault:max_conns"));
    assert_eq!(limits.cap("127.0.0.1"), Some(2), "{:?}", limits.learned());
    // The next download from the host opens only what it allows: nothing is refused for a
    // connection too many. A connection that reconnects (its part done, it takes over or
    // splits another) can still be refused once: the server sees that the client dropped its
    // previous response only when it next writes to it, and on a starved CPU the new request
    // can come first (#224). That refusal is told by the server's count at the time: one of
    // the responses holding the slots had been sent up to where another part begins, so the
    // client had all it needed of it and had dropped it, or was about to.
    s.clear_log();
    let (second, size) = fetch(&s, "/gen/4M/b.bin?seed=31", 31, opts).await;
    assert_eq!(size, 4 << 20);
    let starts: Vec<u64> = second
        .iter()
        .filter(|e| matches!(e.status, 200 | 206))
        .map(|e| e.body_start)
        .collect();
    let done = |h: &mdm_labserver::Held| starts.iter().any(|&s| h.from < s && s <= h.sent_to);
    let too_many: Vec<_> = second
        .iter()
        .filter(|e| e.outcome == "fault:max_conns" && !e.held.iter().any(done))
        .collect();
    assert!(
        too_many.is_empty(),
        "refused: {:?}; requests: {:?}",
        too_many.iter().map(|e| &e.held).collect::<Vec<_>>(),
        second
            .iter()
            .map(|e| (e.body_start, e.bytes_sent, &e.outcome))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_refusal_below_the_learned_cap_is_retried() {
    // The cap (2) is known, but a slot is still held elsewhere (here another client; in practice
    // a connection of ours that just closed and the server hasn't noticed yet): the second
    // connection is refused while only one works. It must come back once the slot frees, not
    // leave the whole file to one connection (benchmark 2026-10-29).
    // The other client's slot is held by the test until our download has been refused (#136:
    // a blocking request could end before our second connection asked). Our download can't
    // finish meanwhile either: the server holds back its byte at 6 MiB until a second connection
    // has joined, so on a starved CPU the first one can't fetch the whole file alone before it.
    let s = server("rate=2M&max_conns=2&stall_at=6M").await;
    let ip: std::net::IpAddr = "127.0.0.1".parse().unwrap();
    let limits = std::sync::Arc::new(mdm_engine::hosts::HostLimits::default());
    limits.refused("127.0.0.1", 2);
    limits.refused("127.0.0.1", 2);
    let blocker = s.hold_slot(ip);
    let opts = Options {
        host_limits: Some(limits),
        // Room to come back after the slot frees, however slowly the test notices the refusal.
        max_retries: 8,
        ..fast_opts()
    };
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/8M/c.bin?seed=33").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, opts);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !s
        .log()
        .iter()
        .any(|e| e.path.contains("c.bin") && e.outcome == "fault:max_conns")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the blocker held a slot"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // The slot frees: a second connection can join, and once it has the first may go on.
    drop(blocker);
    let receiving = |dl: &Download| {
        dl.snapshot()
            .connections
            .iter()
            .filter(|c| matches!(c.status, mdm_engine::download::ConnStatus::Receiving))
            .count()
    };
    while receiving(&dl) < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "no second connection joined"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    s.set_faults(Faults::parse("rate=2M&max_conns=2").unwrap());
    let out = dl.wait().await.expect("download succeeds");
    let size = out.size;
    let mut want = vec![0; 8 << 20];
    content::fill(33, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    assert_eq!(size, 8 << 20);
    let ours: Vec<_> = log.iter().filter(|e| e.path.contains("c.bin")).collect();
    assert!(
        ours.iter().any(|e| e.outcome == "fault:max_conns"),
        "the blocker held a slot"
    );
    // Retired, connection 2's half would wait for connection 1 to finish its own: sequential.
    let served: Vec<LogEntry> = ours
        .iter()
        .filter(|e| e.status != 503)
        .map(|e| (*e).clone())
        .collect();
    assert_eq!(
        max_concurrent(&served),
        2,
        "a second connection joined once the slot freed: {:?}",
        ours.iter()
            .map(|e| (e.status, e.t_start_ms, e.t_end_ms, &e.outcome))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn slow_connections_reconnect_instead_of_holding_the_end() {
    // Every third request crawls at 1 KB/s. The other connections split such a request's part
    // and take its halves over, down to pieces too small to split again (64 KiB here): without
    // shedding, a slow request holds the end on such a piece for over a minute.
    let s = server("rate=8M&slow_every=3&slow_rate=1K").await;
    let opts = Options {
        min_split: 64 << 10,
        ..fast_opts()
    };
    let (log, size) = fetch(&s, "/gen/8M/slow.bin?seed=32", 32, opts).await;
    assert_eq!(size, 8 << 20);
    // Timed from each slow request's own start, not the download's (#201: on a starved CPU the
    // whole download took 8-25 s against an 8 s budget, and at 20 KB/s it took under 8 s without
    // shedding too). Shedding drops a slow request once 2 s have shown it slow (or lets it end
    // with under 2 s of its own pace left): about 2 s on an idle machine, up to 8 s on a starved
    // one. Without shedding the last ones run 64 s or more.
    let slow: Vec<_> = log
        .iter()
        .filter(|e| e.rate == Some(1024))
        .map(|e| (e.t_end_ms - e.t_start_ms, e.bytes_sent, e.body_len))
        .collect();
    assert!(!slow.is_empty(), "the fault was there");
    assert!(
        slow.iter().all(|(ms, ..)| *ms < 20_000),
        "a slow request held its piece (ms, sent, asked): {slow:?}"
    );
}

/// Download `path` from `s` as `fetch` does, counting the connections shed as much slower than
/// the others (the download's events, read as they come: the log keeps only the last ones).
async fn fetch_counting_sheds(
    s: &LabServer,
    path: &str,
    seed: u64,
    opts: Options,
) -> (Vec<LogEntry>, u64, usize) {
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let slow = mdm_engine::Error::SlowConnection.to_string();
    let dl = Download::start(req, opts);
    let (mut seen, mut shed) = (0, 0);
    loop {
        let v = dl.snapshot();
        let since = seen;
        for e in v.events.iter().filter(|e| e.seq > since) {
            shed += usize::from(e.text.contains(&slow));
            seen = e.seq;
        }
        if !matches!(
            v.state,
            mdm_engine::download::State::Probing
                | mdm_engine::download::State::Downloading
                | mdm_engine::download::State::Completing
        ) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let out = dl.wait().await.expect("download succeeds");
    assert!(content_len(&out.path, seed).is_some(), "content mismatch");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    (s.log(), out.size, shed)
}

#[tokio::test]
async fn connections_sharing_a_link_are_not_shed() {
    // One 16 MB/s line the connections share (#896), and ranges answered half a second late (a
    // far server's handshakes): the first connection has the line to itself meanwhile, then
    // each of the 8 gets 2 MB/s. Measured against that first speed every one of them read as
    // "much slower than the others", and they were reconnected together every few seconds (26
    // times for 96 MB on an 8 MB/s line), each time a dip in the speed and half a second more.
    let s = server("link_rate=16M&range_latency_ms=500").await;
    let (_, size, shed) =
        fetch_counting_sheds(&s, "/gen/80M/line.bin?seed=33", 33, fast_opts()).await;
    assert_eq!(size, 80 << 20);
    assert_eq!(shed, 0, "connections sharing the line were shed as slow");
}

#[tokio::test]
async fn a_slow_connection_on_a_shared_link_is_still_replaced() {
    // The same shared line, every third request crawling at 1 KB/s: a crawling connection is
    // still far under its share of the line, and reconnects instead of holding the end. Also on
    // a busy machine, where the disk set the pace while the line was full: the line was then
    // measured at the end only, at the crawling connections' own pace, and none was shed: a
    // crawling one held the last piece for a minute in 13 runs of 90 under load.
    let s = server("link_rate=16M&slow_every=3&slow_rate=1K").await;
    let opts = Options {
        min_split: 64 << 10,
        ..fast_opts()
    };
    let (log, size, shed) = fetch_counting_sheds(&s, "/gen/16M/slow.bin?seed=34", 34, opts).await;
    assert_eq!(size, 16 << 20);
    let slow: Vec<_> = log
        .iter()
        .filter(|e| e.rate == Some(1024))
        .map(|e| (e.t_end_ms - e.t_start_ms, e.bytes_sent, e.body_len))
        .collect();
    assert!(!slow.is_empty(), "the fault was there");
    // Shed once it read the network for 2 s (`SHED_GRACE`), unless the other connections took
    // every crawling piece over before that: once the whole download took 1.2 s, its crawling
    // requests taken over before their first byte.
    assert!(
        shed > 0 || slow.iter().all(|(ms, ..)| *ms < 2_000),
        "no slow connection was shed (ms, sent, asked): {slow:?}"
    );
    assert!(
        slow.iter().all(|(ms, ..)| *ms < 20_000),
        "a slow request held its piece (ms, sent, asked): {slow:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_slow_to_get_ready_keeps_the_one_connection_allowed() {
    // #2547: a server that sends each connection 1 MiB/s and allows one, and a part file that
    // takes 4 s to get ready after the first answer (a phone's shared storage took 2 s; here the
    // hook takes them, on its own thread while the server goes on). The server sent meanwhile
    // what the first connection then read in a burst: counted from that first read, one
    // connection "could do" nine times the server's pace, the connection fell under a quarter of
    // it and was reconnected every 2 s, each time giving the server's one connection up. Once
    // another download from that server held it, the reconnection was refused (503) and the
    // download failed, "server busy". Counted from the answer, as the bytes came, it is the
    // server's pace: nothing is slow, and one answer brings the whole file. One connection asked
    // for, as the server allows: it has the whole file ahead of it, as the phone's 6 MiB part of
    // 48 MiB was (a connection with under 2 s of its part left is never shed).
    let s = server("rate=1M&max_conns=1").await;
    let opts = Options {
        max_connections: 1,
        on_file_created: Some(FileHook::new(|_| {
            std::thread::sleep(std::time::Duration::from_secs(4))
        })),
        ..fast_opts()
    };
    let (log, size, shed) = fetch_counting_sheds(&s, "/gen/16M/ready.bin?seed=35", 35, opts).await;
    assert_eq!(size, 16 << 20);
    assert_eq!(shed, 0, "the one connection was shed as slow");
    let served: Vec<_> = log
        .iter()
        .filter(|e| e.bytes_sent > 0)
        .map(|e| (e.range.clone(), e.bytes_sent, e.outcome.clone()))
        .collect();
    assert_eq!(served.len(), 1, "the connection was given up: {served:?}");
}

#[tokio::test]
async fn ranges_ask_for_no_more_than_the_file() {
    // 32 connections sharing one link, as on a real line. What the range requests ask for is
    // what a buffering proxy or CDN (Cloudflare, nginx) fetches from the origin, however soon
    // the client drops them: each first request asked for what its segment was before the next
    // connections split it (half the file, a quarter, …), 2.5x the file in all, and the origin
    // sent far more than the file for a client that kept it once.
    let s = server("link_rate=64M").await;
    let opts = Options {
        max_connections: 32,
        ..fast_opts()
    };
    let (log, size) = fetch(&s, "/gen/32M/a.bin?seed=40", 40, opts).await;
    assert_eq!(size, 32 << 20);
    let ranged: Vec<_> = log.iter().filter(|e| e.status == 206).collect();
    assert!(ranged.len() >= 31, "segmented: {} ranges", ranged.len());
    let asked: u64 = ranged.iter().map(|e| e.body_len).sum();
    assert!(
        asked <= size + size / 8,
        "ranges asked for {:.2}x the file",
        asked as f64 / size as f64
    );
}

/// How long a download of `path` takes from `s` (verified), without waiting for the server to
/// see every request end (a silent response only notices its client left when it speaks again).
async fn timed(s: &LabServer, path: &str, seed: u64, opts: Options) -> std::time::Duration {
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let t = std::time::Instant::now();
    let out = Download::start(req, opts)
        .wait()
        .await
        .expect("download succeeds");
    let took = t.elapsed();
    assert_eq!(
        content_len(&out.path, seed),
        Some(out.size),
        "content mismatch"
    );
    took
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_connection_does_not_hold_the_end() {
    // Every third answer goes quiet for 15 s after its first 256 KiB (a path that stalls: Wi-Fi,
    // a congested route, a CDN waiting on its origin), then goes on. Its connection kept its
    // last piece until the silence ended (or its read timed out, 30 s): it is only judged when
    // data arrives, the others cut its part down to a piece too small to split and stopped, and
    // the download sat at 99.9%.
    for conns in [8, 32] {
        let s = server("rate=4M&hang_every=3&hang_after=256K&hang_ms=15000").await;
        let opts = Options {
            max_connections: conns,
            ..fast_opts()
        };
        let took = timed(&s, "/gen/16M/quiet.bin?seed=41", 41, opts).await;
        assert!(
            took < std::time::Duration::from_secs(10),
            "{conns} connections: the download waited for a silent one ({took:?})"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_answer_does_not_hold_the_end() {
    // Every seventh answer sends its headers, then nothing for 15 s: the connection has no byte
    // of its piece yet. Only the piece right after a connection that just finished was taken
    // over from it; any other waited out the silence (or the read timeout, 30 s). Not every
    // third, as for the silent ones above: late answers hold their connections, and once all of
    // them are held nothing is left to take over (the whole line looks down then, and
    // reconnecting every connection would only make a proxy fetch more for nothing).
    for conns in [8, 32] {
        let s = server("rate=4M&hang_every=7&hang_ms=15000").await;
        let opts = Options {
            max_connections: conns,
            ..fast_opts()
        };
        let took = timed(&s, "/gen/16M/late.bin?seed=42", 42, opts).await;
        assert!(
            took < std::time::Duration::from_secs(10),
            "{conns} connections: the download waited for a late answer ({took:?})"
        );
    }
}

/// What the resume of `stop_and_resume_with` asked of the server.
struct Resumed {
    /// Its range requests, and those of them under 256 KiB.
    ranges: usize,
    tiny: usize,
    /// The bytes they asked for, and the bytes left to fetch when it was stopped.
    asked: u64,
    left: u64,
    /// The most connections at once.
    most: usize,
}

/// Download a 64 MiB file from a server with `faults` on `from` connections, stop it once `at`
/// bytes are in, then resume it on `to` (its connections changed meanwhile, #1778), and verify
/// it.
async fn stop_and_resume_with(faults: &str, from: u32, to: u32, at: u64, seed: u64) -> Resumed {
    let s = server(faults).await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s
            .url(&format!("/gen/64M/c.bin?seed={seed}"))
            .parse()
            .unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = |n| Options {
        max_connections: n,
        save_interval: std::time::Duration::from_millis(100),
        ..fast_opts()
    };
    let dl = Download::start(req, opts(from));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let file = loop {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let snap = dl.snapshot();
        if let Some(f) = snap.file.filter(|_| snap.downloaded >= at) {
            break f;
        }
        assert!(std::time::Instant::now() < deadline, "never started");
    };
    dl.cancel();
    let _ = dl.wait().await;
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    s.clear_log();
    let state = mdm_engine::state::state_path(&file);
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let left = saved.size - saved.downloaded();
    let out = Download::resume(state, Default::default(), opts(to))
        .unwrap()
        .wait()
        .await
        .expect("resume succeeds");
    assert_eq!(
        content_len(&out.path, seed),
        Some(out.size),
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    let ranged: Vec<_> = log.iter().filter(|e| e.status == 206).collect();
    Resumed {
        ranges: ranged.len(),
        tiny: ranged.iter().filter(|e| e.body_len < 256 << 10).count(),
        asked: ranged.iter().map(|e| e.body_len).sum(),
        left,
        most: max_concurrent(&log),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_on_other_connection_counts_asks_for_what_is_left() {
    // Stopped on one number of connections, resumed on another. On more, each old part was asked
    // for whole and then halved by the new connections as they came, and a proxy or CDN fetches
    // what is asked. On fewer, each takes an old part as it is.
    for (i, (from, to)) in [(8, 8), (8, 16), (8, 32), (16, 8), (32, 8)]
        .into_iter()
        .enumerate()
    {
        let r = stop_and_resume_with("link_rate=32M", from, to, 16 << 20, 60 + i as u64).await;
        let ratio = r.asked as f64 / r.left as f64;
        assert!(
            r.asked <= r.left + r.left / 8,
            "{from} -> {to}: asked {ratio:.2}x what was left in {} requests",
            r.ranges
        );
        assert!(
            r.most as u32 >= to * 3 / 4 && r.most as u32 <= to + 1,
            "{from} -> {to}: {} connections at once",
            r.most
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resumed_download_learns_how_long_the_server_takes_to_answer() {
    // A server 150 ms away. A new download learns that from its first answer and doesn't split a
    // part its connection is about to finish; a resumed one has no such answer and was judged by
    // a 20 ms floor: its last parts were split down to slivers.
    let r = stop_and_resume_with("link_rate=32M&latency_ms=150", 8, 16, 16 << 20, 71).await;
    assert!(
        r.tiny <= 2,
        "{} of {} requests under 256 KiB",
        r.tiny,
        r.ranges
    );
}

#[tokio::test]
async fn a_weak_etag_means_no_if_range() {
    let s = server("rate=4M&etag=weak").await;
    let (log, _) = fetch(&s, "/gen/4M?seed=20", 20, fast_opts()).await;
    assert!(log.iter().filter(|e| e.status == 206).count() > 1);
    assert!(
        log.iter().all(|e| e.if_range.is_none()),
        "neither the weak ETag nor the date behind it"
    );
}

#[tokio::test]
async fn per_node_etags_fall_back_to_the_date() {
    // Every answer carries a new ETag for the same file, as CDN nodes do.
    let s = server("rate=4M&etag=per-request").await;
    let (log, size) = fetch(&s, "/gen/8M?seed=21", 21, fast_opts()).await;
    assert_eq!(size, 8 << 20);
    assert!(
        log.iter().filter(|e| e.status == 206).count() > 1,
        "still segmented, not one connection"
    );
    assert!(
        log.iter()
            .any(|e| e.status == 206 && e.if_range.as_deref().is_some_and(|v| !v.starts_with('"'))),
        "validated with Last-Modified"
    );
}

/// #1577: a CDN in front of two copies of the file, each with its own ETag and Last-Modified
/// (ModelScope's nodes fetch from two origins), both sending the whole file's digest. A copy
/// that doesn't match the `If-Range` answers with the whole file: the download goes on by the
/// digest, segmented, instead of falling back to one connection or stopping with "the file
/// changed on the server".
#[tokio::test]
async fn copies_with_their_own_validators_go_on_by_their_digest() {
    let s = server("rate=4M&nodes=2&digest=1").await;
    let (log, size) = fetch(&s, "/gen/8M?seed=23", 23, fast_opts()).await;
    assert_eq!(size, 8 << 20);
    assert!(
        log.iter().any(|e| e.range.is_some() && e.status == 200),
        "the other copy refused the If-Range"
    );
    assert!(
        log.iter()
            .filter(|e| e.status == 206 && e.if_range.is_none())
            .count()
            > 1,
        "still segmented, by the digest: {:?}",
        log.iter()
            .map(|e| (e.status, e.if_range.clone()))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn sockets_are_reused_between_segments() {
    // Every other connection is slow: the fast ones finish early and take over the rest of the
    // slow ones' segments, on the keep-alive sockets they already have.
    let s = server("rate=4M&slow_every=2&slow_rate=512K").await;
    let opts = Options {
        max_connections: 4,
        ..fast_opts()
    };
    let (log, _) = fetch(&s, "/gen/8M?seed=18", 18, opts).await;
    let sockets: std::collections::HashSet<_> = log.iter().map(|e| e.peer).collect();
    assert!(
        log.iter().any(|e| e.conn_req > 1) && sockets.len() < log.len(),
        "{} sockets for {} requests",
        sockets.len(),
        log.len()
    );
}

#[tokio::test]
async fn survives_drops_and_503s() {
    let s = server("rate=8M&drop_after=300K&drop_every=3&fail_every=5").await;
    let (log, _) = fetch(&s, "/gen/6M?seed=2", 2, fast_opts()).await;
    assert!(log.iter().any(|e| e.outcome == "dropped"));
}

/// A server busy when the download starts (its first answers 503): the first request is retried
/// like any connection instead of failing the download (night e2e, 2026-10-30).
#[tokio::test]
async fn a_server_busy_at_the_start_is_retried() {
    let s = server("fail_first=3").await;
    let (log, _) = fetch(&s, "/gen/2M?seed=4", 4, fast_opts()).await;
    assert_eq!(
        log.iter()
            .filter(|e| e.outcome == "fault:fail_first")
            .count(),
        3
    );
}

/// A dead link still fails at once: only failures a later try may not have are retried.
#[tokio::test]
async fn a_dead_link_is_not_retried() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/not-a-size").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let err = Download::start(req, fast_opts()).wait().await.unwrap_err();
    assert!(err.to_string().contains("404"), "{err}");
    assert_eq!(s.log().len(), 1, "one request, no retries");
}

/// #2687: the number of connections changed while the download runs. Lowered from 8 to 2, the
/// six highest-numbered close within seconds and their parts go to the other two; raised to 6,
/// four more open. Every byte arrives, the file is whole.
#[tokio::test]
async fn the_number_of_connections_changes_while_it_runs() {
    use mdm_engine::download::ConnStatus;
    // 128 KB/s a connection: 16 MiB takes long enough for both changes.
    let s = server("rate=128K").await;
    let dir = tempfile::tempdir().unwrap();
    let opts = Options {
        max_connections: 8,
        ..fast_opts()
    };
    let dl = start_in(&s, "/gen/16M/live.bin?seed=2687", dir.path(), opts);
    until("8 connections receive", || receiving(&dl) == 8).await;
    assert_eq!(dl.connections(), Some(8));

    dl.set_connections(2);
    let closed = |dl: &Download| {
        dl.snapshot()
            .connections
            .iter()
            .filter(|c| matches!(c.status, ConnStatus::Closed { wanted: 2 }))
            .count()
    };
    until("six connections close and two stay", || {
        closed(&dl) == 6 && receiving(&dl) == 2
    })
    .await;
    let snap = dl.snapshot();
    let mut staying: Vec<u32> = snap
        .connections
        .iter()
        .filter(|c| matches!(c.status, ConnStatus::Receiving))
        .map(|c| c.id)
        .collect();
    staying.sort_unstable();
    assert_eq!(staying, [0, 1], "the highest numbers closed");
    assert!(said(
        &snap,
        "Connections: 2 wanted, changed while downloading"
    ));
    assert!(said(&snap, "Connection 8: closed, 2 connection(s) wanted"));

    dl.set_connections(6);
    until("four more connections open", || receiving(&dl) == 6).await;
    assert!(said(&dl.snapshot(), "Connections: 4 more opened, 6 in all"));
    assert_eq!(dl.connections(), Some(6));

    // The rest at full speed.
    s.set_faults(Faults::parse("").unwrap());
    let out = dl.wait().await.expect("download succeeds");
    assert_eq!(out.size, 16 << 20);
    assert_eq!(
        content_len(&out.path, 2687),
        Some(16 << 20),
        "every byte, once"
    );
}

#[tokio::test]
async fn respects_server_connection_limit() {
    let s = server("rate=4M&max_conns=2").await;
    let (log, _) = fetch(&s, "/gen/4M?seed=3", 3, fast_opts()).await;
    assert!(log.iter().any(|e| e.outcome == "fault:max_conns"));
}

/// Start a download of `path` from `s` into `dir`.
fn start_in(s: &LabServer, path: &str, dir: &std::path::Path, opts: Options) -> Download {
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.to_owned()),
    };
    Download::start(req, opts)
}

/// Its connections receiving data now.
fn receiving(dl: &Download) -> usize {
    dl.snapshot()
        .connections
        .iter()
        .filter(|c| matches!(c.status, mdm_engine::download::ConnStatus::Receiving))
        .count()
}

/// Wait (at most 20 s) until `done` holds, polling every 20 ms.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        // sleep-ok: the pause between polls of the condition, under a deadline.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// #2730 (the Android smoke test): four downloads from a server that allows four connections
/// to each visitor (`max_conns=4`) hold every one of them, and a fifth download's first request
/// is refused (503) for longer than its retries used to last. The connections the server is
/// busy with are MDM's own: the fifth waits until one of them ends, then downloads, instead of
/// failing "server busy" after a few tries (1, 2, 4, 8 s apart).
#[tokio::test]
async fn a_server_busy_with_our_own_downloads_is_waited_for() {
    let s = server("rate=1M&max_conns=4").await;
    let one = Options {
        max_connections: 1,
        ..fast_opts()
    };
    let dirs: Vec<_> = (0..5).map(|_| tempfile::tempdir().unwrap()).collect();
    // About 3 s each at 1 MiB/s: far longer than the fifth's old retries (about 0.75 s here).
    let holders: Vec<_> = (0..4u64)
        .map(|i| {
            let path = format!("/gen/3M/hold{i}.bin?seed={}", 60 + i);
            start_in(&s, &path, dirs[i as usize].path(), one.clone())
        })
        .collect();
    until("the four downloads hold every slot", || {
        holders.iter().map(receiving).sum::<usize>() == 4
    })
    .await;
    let fifth = start_in(&s, "/gen/1M/fifth.bin?seed=64", dirs[4].path(), one.clone());
    let out = match fifth.wait().await {
        Ok(out) => out,
        Err(e) => panic!(
            "the fifth download failed while the server was busy with our own four: {e}; log: {:?}",
            s.log()
                .iter()
                .filter(|e| e.path.contains("fifth"))
                .map(|e| (e.status, e.t_start_ms, &e.outcome))
                .collect::<Vec<_>>()
        ),
    };
    assert_eq!(
        content_len(&out.path, 64),
        Some(1 << 20),
        "content mismatch"
    );
    for h in holders {
        h.wait().await.expect("the four holders finish");
    }
    assert!(
        s.log()
            .iter()
            .any(|e| e.path.contains("fifth") && e.outcome == "fault:max_conns"),
        "the fifth was refused while the four held the slots"
    );
}

/// #2730: a download's extra connection is refused (503) because another of our downloads holds
/// the server's other slots. The download goes on with the connection it has, and its extra
/// part joins once the other download ends, instead of giving up after a few tries. The
/// refusals don't teach the host a lower connection count for later downloads: the server
/// allows four, and four of ours were open when it refused.
#[tokio::test]
async fn a_refused_extra_part_joins_when_our_other_download_ends() {
    let s = server("rate=1M&max_conns=4").await;
    let limits = Arc::new(mdm_engine::hosts::HostLimits::default());
    let base = Options {
        host_limits: Some(limits.clone()),
        ..fast_opts()
    };
    let (dir_y, dir_x) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // Y: three connections of 2 MiB each, about 2 s at 1 MiB/s once all three receive: longer
    // than the extra connection's old retries (about 0.75 s here).
    let y = start_in(
        &s,
        "/gen/6M/other.bin?seed=70",
        dir_y.path(),
        Options {
            max_connections: 3,
            ..base.clone()
        },
    );
    until("the other download holds three slots", || {
        receiving(&y) == 3
    })
    .await;
    // X: 8 MiB, two connections wanted; alone, its one connection takes about 8 s.
    let x = start_in(
        &s,
        "/gen/8M/long.bin?seed=71",
        dir_x.path(),
        Options {
            max_connections: 2,
            ..base.clone()
        },
    );
    y.wait().await.expect("the other download finishes");
    let out = x.wait().await.expect("the long download finishes");
    assert_eq!(
        content_len(&out.path, 71),
        Some(8 << 20),
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let ours: Vec<LogEntry> = s
        .log()
        .into_iter()
        .filter(|e| e.path.contains("long"))
        .collect();
    let refused = ours
        .iter()
        .filter(|e| e.outcome == "fault:max_conns")
        .count();
    let served: Vec<LogEntry> = ours.iter().filter(|e| e.status != 503).cloned().collect();
    assert!(
        refused > 0 && max_concurrent(&served) == 2,
        "refused {refused} times, then a second connection joined: {:?}",
        ours.iter()
            .map(|e| (e.status, e.t_start_ms, e.t_end_ms, &e.outcome))
            .collect::<Vec<_>>()
    );
    assert!(
        limits.cap("127.0.0.1").is_none_or(|c| c >= 4),
        "a lower count learned for later downloads: {:?}",
        limits.learned()
    );
}

/// #2730: a busy server's Retry-After is waited out (seconds, or an HTTP date), however short
/// the download's own retry delay.
#[tokio::test]
async fn a_busy_servers_retry_after_is_waited_out() {
    for (wait, seed) in [("2", 72), ("date:3", 73)] {
        let s = server(&format!("fail_first=1&retry_after={wait}")).await;
        let (log, _) = fetch(&s, &format!("/gen/256K?seed={seed}"), seed, fast_opts()).await;
        let busy = log
            .iter()
            .find(|e| e.outcome == "fault:fail_first")
            .expect("the first answer was busy");
        let next = log
            .iter()
            .filter(|e| e.t_start_ms > busy.t_start_ms)
            .map(|e| e.t_start_ms)
            .min()
            .expect("asked again");
        // An HTTP date has whole seconds: "3 s ahead" can be 2.0 s after the answer.
        assert!(
            next - busy.t_start_ms >= 1900,
            "Retry-After {wait}: asked again {} ms after the busy answer",
            next - busy.t_start_ms
        );
    }
}

#[tokio::test]
async fn no_range_server_uses_one_connection() {
    // Rate-limited: unlimited, the 200 sent to a range attempt can fit whole into the socket
    // buffers before the engine drops it, and the server logs it complete (macOS runners). The
    // byte at 2 MiB is held back until the engine knows the server has no ranges, so the range
    // attempts always come while the probe is still streaming, however busy the machine (#136).
    let s = server("no_range=true&rate=8M&stall_at=2M").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/3M?seed=4").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, fast_opts());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while dl.snapshot().resumable != Some(false) {
        assert!(
            std::time::Instant::now() < deadline,
            "never learned the server has no ranges"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    s.set_faults(Faults::parse("no_range=true&rate=8M").unwrap());
    let out = dl.wait().await.expect("download succeeds");
    let size = out.size;
    let mut want = vec![0; 3 << 20];
    content::fill(4, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    assert_eq!(size, 3 << 20);
    // Like IDM (lab S6): range attempts get 200 and are dropped; the probe finishes alone.
    let complete: Vec<_> = log.iter().filter(|e| e.outcome == "complete").collect();
    let requests: Vec<_> = log
        .iter()
        .map(|e| {
            (
                e.range.clone(),
                e.outcome.clone(),
                e.bytes_sent,
                e.t_start_ms,
                e.t_end_ms,
            )
        })
        .collect();
    assert_eq!(complete.len(), 1, "{requests:#?}");
    assert_eq!(complete[0].range, None, "the probe is a plain GET");
}

/// #1859: a server without ranges whose probe stops partway starts over on one connection, and a
/// kind of file that is never a web page (a .zip) has its first bytes read before it is written
/// (#701). Those bytes count toward the size the answer announced: the whole file isn't taken
/// for a short one.
#[tokio::test]
async fn a_fresh_start_on_one_connection_counts_the_bytes_read_first() {
    // The probe holds back the byte at 1 MiB until the engine knows the server has no ranges,
    // then goes on and is cut at 2 MiB (its own drop, set when it was asked): the download has
    // to start over, under faults that let the new answer through whole.
    let s = server("no_range=true&rate=8M&stall_at=1M&drop_after=2M").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/3M/pack.zip?seed=59").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, fast_opts());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while dl.snapshot().resumable != Some(false) {
        assert!(
            std::time::Instant::now() < deadline,
            "never learned the server has no ranges"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    s.set_faults(Faults::parse("no_range=true&rate=8M").unwrap());
    let out = dl.wait().await.expect("download succeeds");
    assert_eq!(out.size, 3 << 20);
    let mut want = vec![0; 3 << 20];
    content::fill(59, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    let requests: Vec<_> = log
        .iter()
        .map(|e| (e.range.clone(), e.outcome.clone(), e.bytes_sent))
        .collect();
    // The probe and the fresh start: plain GETs, the last one sent whole.
    assert!(
        log.iter().filter(|e| e.range.is_none()).count() >= 2,
        "{requests:#?}"
    );
    assert!(
        log.iter()
            .any(|e| e.range.is_none() && e.outcome == "complete"),
        "{requests:#?}"
    );
}

/// Part of #136: a server without ranges sends the file once, even when the range attempts are
/// answered after the probe's plain GET has run on (a busy machine): every part is taken by the
/// probe, none is fetched again by a fresh start on one connection.
#[tokio::test]
async fn a_server_without_ranges_sends_the_file_once() {
    // The probe takes about 375 ms; every range attempt is answered after 300 ms, so the first
    // answers come while it runs and a retry's after it has ended. The range attempts' answers
    // (the whole file, which the engine drops at their headers) come at 32 KB/s: at the probe's
    // 8 MB/s the server filled each one's socket (1.3 MiB on Windows) before a starved CPU had
    // dropped them, and 7 of them made 12.8 MB served for 3 MiB (#201).
    let s = server("no_range=true&rate=8M&range_latency_ms=300&range_rate=32K").await;
    let (log, size) = fetch(&s, "/gen/3M?seed=41", 41, fast_opts()).await;
    assert_eq!(size, 3 << 20);
    let sent: u64 = log.iter().map(|e| e.bytes_sent).sum();
    let requests: Vec<_> = log
        .iter()
        .map(|e| (e.range.clone(), e.outcome.clone(), e.bytes_sent))
        .collect();
    // One plain GET, the probe: no start over on one connection. The bytes served beyond the
    // file are what the server had written into the range attempts' sockets when the engine
    // dropped them (32 KB a second each); a second copy would double them.
    assert_eq!(
        log.iter().filter(|e| e.range.is_none()).count(),
        1,
        "{requests:#?}"
    );
    assert!(
        sent < 2 * size,
        "{sent} bytes served for a {size}-byte file: {requests:#?}"
    );
    assert_eq!(
        log.iter().filter(|e| e.outcome == "complete").count(),
        1,
        "{requests:#?}"
    );
}

/// A CDN whose edges sometimes ignore ranges, with the same file and the same ETag: a full
/// answer to a range request is retried, and the download stays on several connections (#136:
/// telling it from a server without ranges must not cost it its speed). `every` = 2: the very
/// first range request is the one answered in full; 3: one in three.
async fn a_cdn_ignoring_ranges_now_and_then(every: u32, seed: u64) {
    let s = server(&format!("rate=2M&no_range_every={every}")).await;
    let path = format!("/gen/8M/cdn.bin?seed={seed}");
    let (log, size) = fetch(&s, &path, seed, fast_opts()).await;
    assert_eq!(size, 8 << 20);
    let ranged: Vec<LogEntry> = log.iter().filter(|e| e.status == 206).cloned().collect();
    assert!(
        max_concurrent(&ranged) >= 2,
        "one connection only: {:?}",
        log.iter()
            .map(|e| (e.range.clone(), e.status, e.outcome.clone()))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_cdn_ignoring_the_first_range_stays_segmented() {
    a_cdn_ignoring_ranges_now_and_then(2, 44).await;
}

#[tokio::test]
async fn a_cdn_ignoring_one_range_in_three_stays_segmented() {
    a_cdn_ignoring_ranges_now_and_then(3, 45).await;
}

#[tokio::test]
async fn probe_is_a_plain_get() {
    let s = server("rate=4M").await;
    let (log, _) = fetch(&s, "/gen/2M?seed=6", 6, fast_opts()).await;
    assert_eq!(log.iter().filter(|e| e.range.is_none()).count(), 1);
    assert!(
        log.iter()
            .all(|e| e.user_agent.as_deref() == Some(mdm_engine::agent::automatic().as_str()))
    );
}

#[tokio::test]
async fn tiny_file_is_not_split() {
    let s = server("").await;
    let (log, _) = fetch(&s, "/gen/16K?seed=5", 5, fast_opts()).await;
    assert_eq!(log.iter().filter(|e| e.bytes_sent > 0).count(), 1);
}

/// Start a download, cancel it once some data is on disk; returns (dir, state file). The server
/// holds the byte at 4 MiB back meanwhile, so the download can't finish before it is stopped
/// however busy the machine (#123: on a slow CI runner the whole file could arrive before the
/// stop). On return the server's faults are as before and every request of the stopped
/// download is in its log.
async fn paused(s: &LabServer, path: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let faults = s.faults();
    s.set_faults(Faults {
        stall_at: Some(4 << 20),
        ..faults.clone()
    });
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        save_interval: std::time::Duration::from_millis(100),
        ..fast_opts()
    };
    let dl = Download::start(req, opts);
    // Wait for the real condition (not a fixed time: a busy machine is slower): the probe is
    // done and a MiB is in (the server holds back only what follows its stall point).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let file = loop {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let snap = dl.snapshot();
        if let Some(f) = snap.file.filter(|_| snap.downloaded >= 1 << 20) {
            break f;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the download never started"
        );
    };
    dl.cancel();
    let stopped = dl.wait().await;
    assert!(
        matches!(stopped, Err(mdm_engine::Error::Cancelled)),
        "{:?}",
        stopped.map(|o| o.size)
    );
    // The held-back responses go on (into connections the download closed), and end.
    s.set_faults(faults);
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("the stopped download's requests end");
    (dir, mdm_engine::state::state_path(&file))
}

/// Watch `dl` to its end: the file its view last named, and the path it reports. The view is what
/// the app's row follows.
async fn view_and_outcome(dl: Download) -> (Option<std::path::PathBuf>, std::path::PathBuf) {
    let until = std::time::Instant::now() + SETTLE;
    let file = loop {
        let v = dl.snapshot();
        if v.state == mdm_engine::download::State::Done {
            break v.file;
        }
        assert!(
            !matches!(
                v.state,
                mdm_engine::download::State::Failed | mdm_engine::download::State::Cancelled
            ),
            "{:?}",
            v.error
        );
        assert!(std::time::Instant::now() < until, "no end: {:?}", v.state);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    (file, dl.wait().await.unwrap().path)
}

/// #442: a file took the destination while the download ran, so it was saved under the next
/// number. The view says that name (the row used to keep the old one and open the other file).
#[tokio::test]
async fn the_view_names_the_file_when_its_place_was_taken_meanwhile() {
    // Several connections, and one connection on a server that refuses ranges.
    for query in ["seed=11&rate=4M", "seed=12&rate=4M&no_range=true"] {
        let s = server("").await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("master.mp4");
        let dl = Download::start(
            Request {
                url: s
                    .url(&format!("/gen/2M/master.mp4?{query}"))
                    .parse()
                    .unwrap(),
                headers: Default::default(),
                dest: Destination::File(dest.clone()),
            },
            fast_opts(),
        );
        // Another program's file, once the download is under way.
        while dl.snapshot().file.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        std::fs::write(&dest, b"someone else's").unwrap();
        let (file, path) = view_and_outcome(dl).await;
        assert_eq!(path, dir.path().join("master (1).mp4"), "{query}");
        assert_eq!(file.as_deref(), Some(path.as_path()), "{query}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"someone else's");
    }
}

/// #743: a name given before its folder was looked at (Download File Info doesn't wait for a
/// slow disk) is numbered as the download starts when it is taken by then, by a file or by
/// another download's part file: neither is touched, and the view names the file made.
#[tokio::test]
async fn a_name_given_unlooked_is_numbered_as_it_starts() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("master.mp4");
    std::fs::write(&dest, b"someone else's").unwrap();
    let part = mdm_engine::naming::part_path(&dir.path().join("master (1).mp4"));
    std::fs::write(&part, b"another download's").unwrap();
    let dl = Download::start(
        Request {
            url: s.url("/gen/256K/master.mp4?seed=7").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Free(dest.clone()),
        },
        fast_opts(),
    );
    let (file, path) = view_and_outcome(dl).await;
    assert_eq!(path, dir.path().join("master (2).mp4"));
    assert_eq!(file.as_deref(), Some(path.as_path()));
    assert_eq!(std::fs::read(&dest).unwrap(), b"someone else's");
    assert_eq!(std::fs::read(&part).unwrap(), b"another download's");
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 256 * 1024);
    // Free, it keeps its name.
    let free = dir.path().join("free.mp4");
    let dl = Download::start(
        Request {
            url: s.url("/gen/64K/free.mp4?seed=8").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Free(free.clone()),
        },
        fast_opts(),
    );
    assert_eq!(view_and_outcome(dl).await.1, free);
}

/// The generated content `seed` of `size` bytes.
fn generated(seed: u64, size: usize) -> Vec<u8> {
    let mut want = vec![0; size];
    content::fill(seed, 0, &mut want);
    want
}

/// #1088: a file the user chose to replace (the system Save dialog's "Replace?" answered Yes)
/// keeps its name for the download, on a fresh start (`Free`, as Download File Info starts one,
/// or `File`) and with one connection on a server without ranges. It is there, untouched, while
/// the download runs, and replaced only as it completes.
#[tokio::test]
async fn a_file_chosen_to_be_replaced_is_replaced_as_the_download_completes() {
    let s = server("").await;
    for (i, query) in ["seed=21", "seed=21&no_range=true"].iter().enumerate() {
        for free in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let dest = dir.path().join("taken.7z");
            std::fs::write(&dest, b"the old file").unwrap();
            // Held back at 512 KiB: it is looked at mid-way, then let go.
            s.set_faults(Faults {
                stall_at: Some(512 << 10),
                ..Faults::default()
            });
            let dl = Download::start(
                Request {
                    url: s.url(&format!("/gen/1M/taken.7z?{query}")).parse().unwrap(),
                    headers: Default::default(),
                    dest: if free {
                        Destination::Free(dest.clone())
                    } else {
                        Destination::File(dest.clone())
                    },
                },
                Options {
                    replace_existing: true,
                    ..fast_opts()
                },
            );
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while dl.snapshot().downloaded == 0 {
                assert!(std::time::Instant::now() < deadline, "never started");
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            assert_eq!(dl.snapshot().file.as_deref(), Some(dest.as_path()), "{i}");
            assert_eq!(std::fs::read(&dest).unwrap(), b"the old file", "{i}");
            assert!(mdm_engine::naming::part_path(&dest).exists(), "{i}");
            s.set_faults(Faults::default());
            let (file, path) = view_and_outcome(dl).await;
            assert_eq!(path, dest, "{i} {free}");
            assert_eq!(file.as_deref(), Some(dest.as_path()));
            assert_eq!(std::fs::read(&dest).unwrap(), generated(21, 1 << 20));
            assert!(!dir.path().join("taken (1).7z").exists());
            assert!(!mdm_engine::naming::part_path(&dest).exists());
        }
    }
}

/// #1088: a download that fails (its checksum, at the very end) or is cancelled leaves the file
/// it was to replace as it was.
#[tokio::test]
async fn a_file_chosen_to_be_replaced_stays_when_the_download_fails() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("taken.7z");
    std::fs::write(&dest, b"the old file").unwrap();
    let err = Download::start(
        Request {
            url: s.url("/gen/256K/taken.7z?seed=22").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Free(dest.clone()),
        },
        Options {
            replace_existing: true,
            checksum: Some(sha256_of(23, 256 << 10)),
            ..fast_opts()
        },
    )
    .wait()
    .await
    .unwrap_err();
    assert!(
        matches!(err, mdm_engine::Error::ChecksumMismatch(_)),
        "{err}"
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"the old file");

    // Cancelled half-way.
    s.set_faults(Faults {
        stall_at: Some(512 << 10),
        ..Faults::default()
    });
    let dl = Download::start(
        Request {
            url: s.url("/gen/1M/taken.7z?seed=24").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Free(dest.clone()),
        },
        Options {
            replace_existing: true,
            ..fast_opts()
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while dl.snapshot().downloaded == 0 {
        assert!(std::time::Instant::now() < deadline, "never started");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    dl.cancel();
    assert!(matches!(dl.wait().await, Err(mdm_engine::Error::Cancelled)));
    assert_eq!(std::fs::read(&dest).unwrap(), b"the old file");
    s.set_faults(Faults::default());
}

/// #1088: a paused download whose user chose to replace the file at its place replaces it when
/// a resume completes it (the choice is given again with the resume, as its headers are).
/// Without the choice, the file there is kept and the download numbered (as before).
#[tokio::test]
async fn a_resume_replaces_the_file_chosen_to_be_replaced() {
    let s = server("rate=1M").await;
    for replace in [true, false] {
        let (dir, state) = paused(&s, "/gen/8M/master.mp4?seed=25").await;
        let dest = mdm_engine::state::ResumeState::load(&state).unwrap().dest;
        std::fs::write(&dest, b"the old file").unwrap();
        s.set_faults(Faults::default());
        let opts = Options {
            replace_existing: replace,
            ..fast_opts()
        };
        let dl = Download::resume(state.clone(), Default::default(), opts).unwrap();
        let (file, path) = view_and_outcome(dl).await;
        assert_eq!(file.as_deref(), Some(path.as_path()));
        if replace {
            assert_eq!(path, dest);
        } else {
            assert_eq!(path, dir.path().join("master (1).mp4"));
            assert_eq!(std::fs::read(&dest).unwrap(), b"the old file");
        }
        assert_eq!(std::fs::read(&path).unwrap(), generated(25, 8 << 20));
        s.set_faults(Faults {
            rate: Some(1 << 20),
            ..Faults::default()
        });
    }
}

/// #1088: a file chosen to be replaced that can't be as the download completes (another program
/// has it open without letting it be deleted) is kept, and the download saved beside it,
/// numbered. Windows only: elsewhere an open file doesn't stop a rename over it.
#[cfg(windows)]
#[tokio::test]
async fn a_file_that_cannot_be_replaced_is_kept_and_the_download_numbered() {
    use std::os::windows::fs::OpenOptionsExt;
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("taken.7z");
    std::fs::write(&dest, b"the old file").unwrap();
    // Read-only sharing: no one may delete or replace it while it is open.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ
        .open(&dest)
        .unwrap();
    let dl = Download::start(
        Request {
            url: s.url("/gen/256K/taken.7z?seed=26").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Free(dest.clone()),
        },
        Options {
            replace_existing: true,
            ..fast_opts()
        },
    );
    let (file, path) = view_and_outcome(dl).await;
    drop(held);
    assert_eq!(path, dir.path().join("taken (1).7z"));
    assert_eq!(file.as_deref(), Some(path.as_path()));
    assert_eq!(std::fs::read(&dest).unwrap(), b"the old file");
    assert_eq!(std::fs::read(&path).unwrap(), generated(26, 256 << 10));
}

/// The same for a resumed download: the row follows, and the resume itself still works.
#[tokio::test]
async fn the_view_names_the_file_when_a_resume_finds_its_place_taken() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/master.mp4?seed=13").await;
    let dest = mdm_engine::state::ResumeState::load(&state).unwrap().dest;
    std::fs::write(&dest, b"someone else's").unwrap();
    s.set_faults(Faults::default());
    let dl = Download::resume(state.clone(), Default::default(), fast_opts()).unwrap();
    let (file, path) = view_and_outcome(dl).await;
    assert_eq!(path.parent(), Some(dir.path()));
    assert_ne!(path, dest);
    assert_eq!(file.as_deref(), Some(path.as_path()));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 8 << 20);
    assert!(!state.exists(), "state file removed on completion");
    assert_eq!(std::fs::read(&dest).unwrap(), b"someone else's");
}

/// #1872: a resumed download's first snapshot shows the bytes already on disk, before the run
/// has read its state again: a watcher's speed (the command line's) doesn't count them as new.
#[tokio::test]
async fn a_resume_shows_the_bytes_on_disk_from_its_first_snapshot() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/shown.bin?seed=73").await;
    let before = mdm_engine::state::ResumeState::load(&state)
        .unwrap()
        .downloaded();
    assert!(before > 0, "partial progress saved");
    s.set_faults(Faults::default());
    // The test's runtime runs one task at a time: the download's own task hasn't started yet.
    let dl = Download::resume(state, Default::default(), fast_opts()).unwrap();
    assert_eq!(dl.snapshot().downloaded, before);
    let out = dl.wait().await.expect("the resume goes on");
    assert_eq!(out.size, 8 << 20);
}

#[tokio::test]
async fn pause_and_resume_continues_where_it_stopped() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/r.bin?seed=7").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let before = saved.downloaded();
    assert!(
        before > 0 && before < 8 << 20,
        "partial progress saved: {before}"
    );
    // Every request of the stopped download is in the log (`paused`): only the resume's follow.
    s.clear_log();

    let out = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap();
    let data = std::fs::read(&out.path).unwrap();
    let mut want = vec![0; 8 << 20];
    content::fill(7, 0, &mut want);
    assert!(data == want, "content mismatch after resume");
    assert!(!state.exists(), "state file removed on completion");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("the resume's requests end");
    // Nothing that was on disk is asked for again, but for the few bytes before each part that
    // a connection re-reads to check the file is the same (verify_overlap). How much of the
    // rest comes twice depends on timing (a part split while its bytes are on the way), so a
    // total would be flaky on a busy machine (#123).
    let overlap = fast_opts().verify_overlap;
    for e in s.log() {
        assert!(
            on_disk(e.range.as_deref(), &saved) <= overlap,
            "the resume asked again for data it had: {:?} ({} on disk)",
            e.range,
            on_disk(e.range.as_deref(), &saved)
        );
    }
    assert!(!s.log().is_empty());
    assert!(
        s.log().iter().all(|e| e.if_range.is_some()),
        "resume validates with If-Range"
    );
}

/// `resume_or_start` looks at the disk on the download's own task: with a state there it goes
/// on from it (showing what the caller showed until it knows), without one it starts from
/// scratch, and a state that doesn't read fails it, its data left alone.
#[tokio::test]
async fn resume_or_start_finds_its_state_beside_the_caller() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/r.bin?seed=21").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let before = saved.downloaded();
    s.set_faults(Faults::default());
    let req = |dest: Destination| Request {
        url: s.url("/gen/8M/r.bin?seed=21").parse().unwrap(),
        headers: Default::default(),
        dest,
    };
    let dl = Download::resume_or_start(
        state.clone(),
        req(Destination::File(saved.dest.clone())),
        fast_opts(),
        None,
        before,
    );
    assert!(dl.snapshot().downloaded >= before, "shows what it had");
    let out = dl.wait().await.unwrap();
    assert_eq!(out.path, saved.dest);
    let mut want = vec![0; 8 << 20];
    content::fill(21, 0, &mut want);
    assert!(std::fs::read(&out.path).unwrap() == want, "resumed whole");
    assert!(!state.exists());

    // No state: from scratch, into the file asked for.
    let fresh = dir.path().join("fresh.bin");
    let out = Download::resume_or_start(
        mdm_engine::state::state_path(&fresh),
        req(Destination::File(fresh.clone())),
        fast_opts(),
        None,
        123,
    )
    .wait()
    .await
    .unwrap();
    assert_eq!(out.path, fresh);
    assert!(std::fs::read(&fresh).unwrap() == want, "downloaded whole");

    // A state that doesn't read: failed, its data there as it was.
    let broken = dir.path().join("broken.bin");
    let broken_state = mdm_engine::state::state_path(&broken);
    std::fs::write(&broken_state, b"not a state").unwrap();
    let err = Download::resume_or_start(
        broken_state.clone(),
        req(Destination::File(broken.clone())),
        fast_opts(),
        None,
        5,
    )
    .wait()
    .await
    .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::BadState(_)), "{err}");
    assert_eq!(std::fs::read(&broken_state).unwrap(), b"not a state");
    assert!(!broken.exists());
}

/// A download that starts while its place's old files are being deleted (`naming::clear`: a
/// Redownload, a duplicate overwritten) waits for the delete before it looks at the disk: it
/// neither resumes from the old state nor numbers its name past the old file, and it takes the
/// name they leave. Cancelled meanwhile, it stops without waiting.
#[tokio::test]
async fn a_start_waits_for_its_places_old_files() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("again.bin");
    // The old download's state (another address: resuming it would fail) and finished file.
    std::fs::write(mdm_engine::state::state_path(&dest), b"the old state").unwrap();
    std::fs::write(&dest, b"the old file").unwrap();
    let req = |dest: Destination| Request {
        url: s.url("/gen/1M?seed=3").parse().unwrap(),
        headers: Default::default(),
        dest,
    };
    let clearing = mdm_engine::naming::clear(&dest);
    let resumed = Download::resume_or_start(
        mdm_engine::state::state_path(&dest),
        req(Destination::File(dest.clone())),
        fast_opts(),
        None,
        0,
    );
    let free = dir.path().join("free.bin");
    std::fs::write(&free, b"old").unwrap();
    let freed = mdm_engine::naming::clear(&free);
    let numbered = Download::start(req(Destination::Free(free.clone())), fast_opts());
    let cancelled = Download::start(
        req(Destination::Free(dir.path().join("c.bin"))),
        fast_opts(),
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!mdm_engine::naming::part_path(&dest).exists(), "waits");
    assert_eq!(std::fs::read(&free).unwrap(), b"old");
    cancelled.cancel();
    let err = tokio::time::timeout(std::time::Duration::from_secs(5), cancelled.wait())
        .await
        .expect("a cancel doesn't wait for the delete")
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::Cancelled), "{err}");
    // The delete, beside the downloads.
    std::fs::remove_file(mdm_engine::state::state_path(&dest)).unwrap();
    std::fs::remove_file(&dest).unwrap();
    std::fs::remove_file(&free).unwrap();
    drop((clearing, freed));
    let mut want = vec![0; 1 << 20];
    content::fill(3, 0, &mut want);
    let out = resumed.wait().await.unwrap();
    assert_eq!(out.path, dest, "from scratch, under its name");
    assert!(std::fs::read(&dest).unwrap() == want);
    let out = numbered.wait().await.unwrap();
    assert_eq!(out.path, free, "the name the old file left");
    assert!(!mdm_engine::naming::being_cleared(dir.path()));
}

#[tokio::test]
async fn resume_detects_changed_file() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M?seed=8").await;
    // Pretend the data so far was fetched under another version of the file (another ETag
    // and date; another ETag alone is what CDN nodes do — see per_node_etags_...).
    let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    saved.validators.etag = Some("\"another-version\"".into());
    saved.validators.last_modified = Some("Wed, 21 Oct 2015 07:28:00 GMT".into());
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    let err = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
}

/// #1577: a download paused on one copy goes on when its CDN now also serves another copy (its
/// own ETag and date, the same digest), on several connections, and the file is whole.
#[tokio::test]
async fn resume_goes_on_across_copies_with_one_digest() {
    let s = server("rate=1M&digest=1").await;
    let (_dir, state) = paused(&s, "/gen/8M/model.gguf?seed=25").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(!saved.validators.digests.is_empty(), "the digest is kept");
    s.set_faults(Faults::parse("rate=1M&digest=1&nodes=2").unwrap());
    s.clear_log();
    let out = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("goes on by the digest");
    let mut want = vec![0; 8 << 20];
    content::fill(25, 0, &mut want);
    assert!(std::fs::read(&out.path).unwrap() == want);
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    assert!(
        s.log()
            .iter()
            .any(|e| e.status == 206 && e.if_range.is_none())
    );
}

/// #1577: a download paused before MDM kept digests (or on a server that sent none) learns
/// its version's digest from a part the server validated with `If-Range`, keeps it in its
/// state, and then goes on across copies.
#[tokio::test]
async fn a_resumed_download_learns_its_digest_from_a_validated_part() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/model.gguf?seed=29").await;
    let first = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(first.validators.digests.is_empty());
    // One copy, now sending its digest: resumed, then paused again a little later.
    s.set_faults(Faults::parse("rate=1M&digest=1").unwrap());
    let opts = Options {
        save_interval: std::time::Duration::from_millis(100),
        ..fast_opts()
    };
    let dl = Download::resume(state.clone(), Default::default(), opts).unwrap();
    // Further than the first pause: parts came in, validated.
    let start = first.downloaded();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while dl.snapshot().downloaded < start + (512 << 10) {
        assert!(
            std::time::Instant::now() < deadline,
            "the resume never went on"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    dl.cancel();
    assert!(matches!(dl.wait().await, Err(mdm_engine::Error::Cancelled)));
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(
        !saved.validators.digests.is_empty(),
        "{:?}",
        saved.validators
    );
    // Now behind a CDN with the other copy too.
    s.set_faults(Faults::parse("rate=4M&digest=1&nodes=2").unwrap());
    let out = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("goes on by the digest it learned");
    let mut want = vec![0; 8 << 20];
    content::fill(29, 0, &mut want);
    assert!(std::fs::read(&out.path).unwrap() == want);
    drop(dir);
}

/// #1577: a download paused without a digest, resumed where both copies answer: an answer from
/// the other copy waits until a part of its own version teaches it the digest, then it goes on
/// by it, in the same run.
#[tokio::test]
async fn resume_without_a_digest_learns_it_while_the_other_copy_answers() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/model.gguf?seed=30").await;
    assert!(
        mdm_engine::state::ResumeState::load(&state)
            .unwrap()
            .validators
            .digests
            .is_empty()
    );
    s.set_faults(Faults::parse("rate=1M&digest=1&nodes=2").unwrap());
    s.clear_log();
    let out = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("goes on by the digest it learned");
    let mut want = vec![0; 8 << 20];
    content::fill(30, 0, &mut want);
    assert!(std::fs::read(&out.path).unwrap() == want);
    // By the digest, not by comparing the copies' bytes (#3486's way, which would ask the other
    // copy by its own ETag and never learn the digest).
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    assert!(
        log.iter()
            .all(|e| !e.if_range.as_deref().is_some_and(|v| v.contains("-n1"))),
        "{:?}",
        log.iter().map(|e| e.if_range.clone()).collect::<Vec<_>>()
    );
    assert!(log.iter().any(|e| e.status == 206 && e.if_range.is_none()));
}

/// ... and when no part of its version comes (the file changed on every copy), the wait ends and
/// the download stops as a changed file, nothing written.
#[tokio::test]
async fn resume_without_a_digest_stops_when_every_copy_changed() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/model.gguf?seed=31").await;
    let part = mdm_engine::naming::part_path(&dir.path().join("model.gguf"));
    let before = std::fs::read(&part).unwrap();
    s.set_faults(Faults::parse("rate=1M&digest=1&nodes=2&etag_change_every=1").unwrap());
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait(),
    )
    .await
    .expect("the wait for a digest ends")
    .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    assert!(std::fs::read(&part).unwrap() == before, "nothing written");
}

/// #3486, #3535: the same copies without a digest (a CDN whose edge servers each keep their own
/// copy, under their own ETag and date): a resumed download that meets the other copy compares
/// its bytes with its own copy's, finds them the same and goes on with both, asking its ranges
/// without `If-Range` from then on, and the file is whole. It stopped as a changed file before,
/// on every resume.
#[tokio::test]
async fn resume_across_copies_with_their_own_etags_goes_on_by_their_bytes() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/model.gguf?seed=28").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(saved.validators.etag.is_some() && saved.validators.digests.is_empty());
    s.set_faults(Faults::parse("rate=1M&nodes=2").unwrap());
    s.clear_log();
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait(),
    )
    .await
    .expect("it ends")
    .expect("the copies have the same bytes");
    assert_eq!(content_len(&out.path, 28), Some(8 << 20));
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    // Compared: each copy asked for the same part by its own ETag.
    let tags: std::collections::HashSet<_> = log
        .iter()
        .filter_map(|e| e.if_range.clone())
        .filter(|v| v.starts_with('"'))
        .collect();
    assert!(tags.len() >= 2, "{tags:?}");
    // Then the ranges went on without If-Range, on more than one connection.
    assert!(
        log.iter()
            .filter(|e| e.status == 206 && e.if_range.is_none())
            .count()
            > 1
    );
}

/// The same CDN met part way through a new download (#3486: it stopped at 50-80 % when a
/// connection landed on another edge server, whose copy has its own ETag and date): it goes on,
/// segmented, and the file is whole.
#[tokio::test]
async fn another_edge_copy_met_part_way_goes_on_by_its_bytes() {
    // Each answer cut after 1 MiB: the connections reconnect as they go, as over a far, unsteady
    // link.
    let s = server("rate=1M&drop_after=1M").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/16M/part2.bin?seed=29").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, fast_opts());
    // Part way: the ranges are known to work, then the CDN starts sending some requests to its
    // other edge server.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while dl.snapshot().downloaded < 2 << 20 {
        assert!(std::time::Instant::now() < deadline, "it never got going");
        // sleep-ok: the pause between polls of the condition, under a deadline.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    s.set_faults(Faults::parse("rate=1M&drop_after=1M&nodes=2").unwrap());
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), dl.wait())
        .await
        .expect("it ends")
        .expect("the copies have the same bytes");
    assert_eq!(content_len(&out.path, 29), Some(16 << 20));
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    assert!(
        log.iter().any(|e| e.range.is_some() && e.status == 200),
        "the other copy refused the If-Range"
    );
    assert!(
        log.iter()
            .filter(|e| e.status == 206 && e.if_range.is_none())
            .count()
            > 1,
        "still segmented: {:?}",
        log.iter()
            .map(|e| (e.status, e.if_range.clone()))
            .collect::<Vec<_>>()
    );
}

/// ... and a copy under its own ETag whose bytes differ (another version at the same size) still
/// stops it as a changed file, nothing of that copy written: never two versions in one file.
#[tokio::test]
async fn copies_with_their_own_etags_whose_bytes_differ_stop_the_download() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/model.gguf?seed=30").await;
    let part = mdm_engine::naming::part_path(&dir.path().join("model.gguf"));
    let before = std::fs::read(&part).unwrap();
    s.set_faults(Faults::parse("rate=1M&nodes=2&node_bytes=1").unwrap());
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait(),
    )
    .await
    .expect("it ends")
    .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    let after = std::fs::read(&part).unwrap();
    let mut own = vec![0; after.len()];
    content::fill(30, 0, &mut own);
    for (i, (a, b)) in after.iter().zip(&before).enumerate() {
        assert!(
            a == b || *a == own[i],
            "byte {i} is neither the old one nor its copy's"
        );
    }
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
}

/// Once the copies are found the same and the ranges go without `If-Range`, a part from a copy
/// that sends nothing to tell it by (no ETag and no date, or a weak ETag and a date of its own,
/// its bytes another version's) is refused: the download stops as a changed file, and none of
/// that copy's bytes are on the disk.
#[tokio::test]
async fn a_part_from_an_unknown_copy_is_refused_once_going_by_copies() {
    for odd in ["none", "weak"] {
        let s = server("rate=1M").await;
        let (dir, state) = paused(&s, "/gen/32M/model.gguf?seed=32").await;
        let part = mdm_engine::naming::part_path(&dir.path().join("model.gguf"));
        let before = std::fs::read(&part).unwrap();
        s.set_faults(Faults::parse("rate=1M&nodes=2").unwrap());
        let dl = Download::resume(state, Default::default(), fast_opts()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !dl
            .snapshot()
            .events
            .iter()
            .any(|e| e.text.contains("going on with both"))
        {
            assert!(
                std::time::Instant::now() < deadline,
                "{odd}: never compared"
            );
            assert!(
                dl.snapshot().state != mdm_engine::download::State::Failed,
                "{odd}"
            );
            // sleep-ok: the pause between polls of the condition, under a deadline.
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        // Then the CDN adds copies of another version that send nothing to tell them by.
        s.set_faults(
            Faults::parse(&format!(
                "rate=1M&nodes=3&node_bytes=1&node_validators={odd}"
            ))
            .unwrap(),
        );
        let err = tokio::time::timeout(std::time::Duration::from_secs(60), dl.wait())
            .await
            .expect("it ends")
            .unwrap_err();
        assert!(
            matches!(err, mdm_engine::Error::FileChanged),
            "{odd}: {err}"
        );
        let after = std::fs::read(&part).unwrap();
        let mut own = vec![0; after.len()];
        content::fill(32, 0, &mut own);
        for (i, (a, b)) in after.iter().zip(&before).enumerate() {
            assert!(
                a == b || *a == own[i],
                "{odd}: byte {i} is neither the old one nor its copy's"
            );
        }
        tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    }
}

/// A file that really changed on every copy (each answer another ETag and date) leaves no copy of
/// the download's own version to compare with: it stops, nothing written.
#[tokio::test]
async fn resume_stops_when_no_copy_of_its_version_is_left() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/model.gguf?seed=31").await;
    let part = mdm_engine::naming::part_path(&dir.path().join("model.gguf"));
    let before = std::fs::read(&part).unwrap();
    s.set_faults(Faults::parse("rate=1M&nodes=2&etag_change_every=1").unwrap());
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait(),
    )
    .await
    .expect("it ends")
    .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    assert!(std::fs::read(&part).unwrap() == before, "nothing written");
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
}

/// The guarantee behind going on by the digest: a file that really changed (another digest on
/// every copy) still stops the download, and the connections don't stay "Connecting...".
#[tokio::test]
async fn resume_across_copies_stops_when_the_digest_changes() {
    let s = server("rate=1M&digest=1").await;
    let (dir, state) = paused(&s, "/gen/8M/model.gguf?seed=26").await;
    let part = mdm_engine::naming::part_path(&dir.path().join("model.gguf"));
    let before = std::fs::read(&part).unwrap();
    // Every answer from now on is another version (`etag_change_every=1`: its ETag, date and
    // digest), from either copy.
    s.set_faults(Faults::parse("rate=1M&digest=1&nodes=2&etag_change_every=1").unwrap());
    let dl = Download::resume(state, Default::default(), fast_opts()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while dl.snapshot().state != mdm_engine::download::State::Failed {
        assert!(std::time::Instant::now() < deadline, "it never stopped");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let conns = dl.snapshot().connections;
    assert!(
        conns.iter().all(|c| !matches!(
            c.status,
            mdm_engine::download::ConnStatus::Connecting
                | mdm_engine::download::ConnStatus::Receiving
                | mdm_engine::download::ConnStatus::Retrying(_)
        )),
        "{conns:?}"
    );
    let err = dl.wait().await.unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    assert!(std::fs::read(&part).unwrap() == before, "nothing written");
}

/// Once copies are told apart by their digest only (no `If-Range` sent), a part that carries
/// no digest, or another one, is never written.
#[tokio::test]
async fn a_part_without_the_digest_is_refused_once_going_by_it() {
    for (faults, digest) in [
        ("rate=1M", "x-oss-hash-crc64ecma=1"),
        ("rate=1M&digest=1", "x-oss-hash-crc64ecma=1"),
    ] {
        let s = server(faults).await;
        let (dir, state) = paused(&s, "/gen/8M/model.gguf?seed=27").await;
        let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
        saved.validators = mdm_engine::state::Validators {
            digests: vec![digest.into()],
            by_digest: true,
            ..Default::default()
        };
        std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
        let part = mdm_engine::naming::part_path(&dir.path().join("model.gguf"));
        let before = std::fs::read(&part).unwrap();
        s.clear_log();
        let err = Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait()
            .await
            .unwrap_err();
        assert!(
            matches!(err, mdm_engine::Error::FileChanged),
            "{faults}: {err}"
        );
        assert!(
            std::fs::read(&part).unwrap() == before,
            "{faults}: nothing written"
        );
        tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
        assert!(s.log().iter().all(|e| e.if_range.is_none()), "{faults}");
    }
}

/// #2730: a CDN whose origins each keep their own copy of a file, under their own dates and
/// without an ETag (gedown.360safe.com's): a resumed download that meets the other copy compares
/// its bytes with its own copy's, finds them the same and goes on with both, asking its ranges
/// without `If-Range` from then on, and the file is whole. It stopped as a changed file before,
/// on every resume.
#[tokio::test]
async fn resume_across_dated_copies_without_an_etag_goes_on_by_their_bytes() {
    let s = server("rate=1M&etag=none").await;
    let (_dir, state) = paused(&s, "/gen/8M/browser.rpm?seed=41").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(saved.validators.etag.is_none() && saved.validators.last_modified.is_some());
    s.set_faults(Faults::parse("rate=1M&etag=none&nodes=2").unwrap());
    s.clear_log();
    let out = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("the copies have the same bytes");
    let mut want = vec![0; 8 << 20];
    content::fill(41, 0, &mut want);
    assert!(std::fs::read(&out.path).unwrap() == want);
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    // Compared: each copy asked for the same part by its own date.
    let dates: std::collections::HashSet<_> =
        log.iter().filter_map(|e| e.if_range.clone()).collect();
    assert!(dates.len() >= 2, "{dates:?}");
    // Then the ranges went on without If-Range.
    assert!(log.iter().any(|e| e.status == 206 && e.if_range.is_none()));
}

/// ... and a copy whose bytes differ (another version at the same size) still stops it as a
/// changed file, nothing of it written: never two versions in one file.
#[tokio::test]
async fn dated_copies_whose_bytes_differ_stop_the_download() {
    let s = server("rate=1M&etag=none").await;
    let (dir, state) = paused(&s, "/gen/8M/browser.rpm?seed=42").await;
    let part = mdm_engine::naming::part_path(&dir.path().join("browser.rpm"));
    let before = std::fs::read(&part).unwrap();
    s.set_faults(Faults::parse("rate=1M&etag=none&nodes=2&node_bytes=1").unwrap());
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait(),
    )
    .await
    .expect("it ends")
    .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    let after = std::fs::read(&part).unwrap();
    // What the download's own copy sent may be written; nothing of the other copy is.
    let mut own = vec![0; after.len()];
    content::fill(42, 0, &mut own);
    for (i, (a, b)) in after.iter().zip(&before).enumerate() {
        assert!(
            a == b || *a == own[i],
            "byte {i} is neither the old one nor its copy's"
        );
    }
}

/// A different mirror's same-size answer under other validators must not replace the
/// validators of the bytes already on disk when its Last-Modified differs.
#[tokio::test]
async fn resume_rejects_a_changed_mirror_of_the_same_size() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("firmware.bin");
    // The new mirror serves different bytes, with its own ETag and Last-Modified.
    let target: url::Url = format!(
        "http://mirror.test:{}/gen/256K/firmware.bin?seed=12&node=1",
        s.addr().port(),
    )
    .parse()
    .unwrap();
    let validators = mdm_engine::state::Validators::from_response(
        Some("\"old-version\""),
        Some("Wed, 21 Oct 2015 07:28:00 GMT"),
        Some("Wed, 21 Oct 2015 08:00:00 GMT"),
        Some("original.test"),
    );
    let mut saved = mdm_engine::state::ResumeState::new(
        target.clone(),
        target,
        dest.clone(),
        256 << 10,
        validators.clone(),
    );
    saved.segments = vec![mdm_engine::planner::SavedSegment {
        start: 0,
        cursor: 64 << 10,
        end: saved.size,
    }];
    let mut bytes = vec![0; saved.size as usize];
    content::fill(11, 0, &mut bytes[..64 << 10]);
    let part = mdm_engine::naming::part_path(&dest);
    std::fs::write(&part, &bytes).unwrap();
    let state = mdm_engine::state::state_path(&dest);
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    s.clear_log();
    let opts = Options {
        hosts: vec![("mirror.test".into(), vec!["127.0.0.1".parse().unwrap()])],
        max_connections: 1,
        // Check the metadata decision itself, independently of the byte overlap check.
        verify_overlap: 0,
        ..fast_opts()
    };
    let err = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        Download::resume(state.clone(), Default::default(), opts)
            .unwrap()
            .wait(),
    )
    .await
    .expect("the changed mirror is refused promptly")
    .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    assert!(!dest.exists(), "no mixed file is published");
    assert!(
        std::fs::read(&part).unwrap() == bytes,
        "no new bytes written"
    );
    assert_eq!(
        mdm_engine::state::ResumeState::load(&state)
            .unwrap()
            .validators,
        validators,
        "the original validators are kept"
    );
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    assert!(log.iter().any(|e| e.range.is_some() && e.status == 200));
    assert!(
        log.iter()
            .all(|e| e.if_range == saved.validators.last_modified),
        "only the saved date can be sent to another host"
    );
}

/// Pause, then drop the saved validator (a server without ETag/Last-Modified): the resume can
/// only notice a changed file through the overlap check.
async fn paused_without_validator(
    s: &LabServer,
    path: &str,
) -> (tempfile::TempDir, std::path::PathBuf) {
    let (dir, state) = paused(s, path).await;
    let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    saved.validators = Default::default();
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    (dir, state)
}

#[tokio::test]
async fn resume_without_validator_checks_overlap_and_completes() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused_without_validator(&s, "/gen/8M/o.bin?seed=11").await;
    s.clear_log();
    let out = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap();
    let mut want = vec![0; 8 << 20];
    content::fill(11, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
}

#[tokio::test]
async fn resume_overlap_check_detects_changed_data() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused_without_validator(&s, "/gen/8M/c.bin?seed=12").await;
    // Make the data on disk differ from the server's just before every resume point, as if
    // the file had changed on the server since.
    let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let part = mdm_engine::naming::part_path(&saved.dest);
    let mut bytes = std::fs::read(&part).unwrap();
    // Every part with data resumes inside it: a finished one is saved as half done (its data is
    // on disk all the same). Which parts are under way when the download stops depends on the
    // machine's speed (#123: on a busy one only the first connection had any).
    for seg in &mut saved.segments {
        if seg.cursor == seg.end && seg.end - seg.start > 4096 {
            seg.cursor = seg.start + (seg.end - seg.start) / 2;
        }
    }
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    let mut flipped = 0;
    for seg in &saved.segments {
        if seg.cursor > seg.start && seg.cursor < seg.end {
            bytes[seg.cursor as usize - 1] ^= 0xff;
            flipped += 1;
        }
    }
    assert!(flipped > 0, "some segment was partly downloaded");
    std::fs::write(&part, bytes).unwrap();
    let err = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
}

#[tokio::test]
async fn cookies_do_not_follow_a_cross_host_redirect() {
    let s = server("").await;
    let port = s.addr().port();
    // 127.0.0.1 redirects to localhost: another host, as when a site hands off to a CDN.
    let target = format!("http://localhost:{port}/gen/2M/r.bin?seed=3");
    let path = format!(
        "/redirect?to={}",
        target
            .replace(':', "%3A")
            .replace('/', "%2F")
            .replace('?', "%3F")
            .replace('=', "%3D")
    );
    let dir = tempfile::tempdir().unwrap();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::COOKIE, "sid=secret".parse().unwrap());
    let req = Request {
        url: s.url(&path).parse().unwrap(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, fast_opts()).wait().await.unwrap();
    let mut want = vec![0; 2 << 20];
    content::fill(3, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let log = s.log();
    assert!(!log.is_empty());
    assert!(
        log.iter().all(|e| e.cookie.is_none()),
        "the cookie for 127.0.0.1 reached localhost: {:?}",
        log.iter().map(|e| &e.cookie).collect::<Vec<_>>()
    );
}

/// #2110: a Referer given with the download stays the same across HTTP redirects (same host
/// and cross-host) instead of being replaced by the redirecting URL.
#[tokio::test]
async fn custom_referer_is_kept_across_redirects() {
    let s = server("").await;
    let port = s.addr().port();
    let referer = "https://www.nvidia.cn/";
    let enc = |u: &str| url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>();
    let target = format!(
        "http://localhost:{port}/gen/1M/app.bin?seed=211&require_referer={}",
        enc(referer)
    );
    let hop2 = s.url(&format!("/redirect?code=302&to={}", enc(&target)));
    let start = format!("/redirect?code=301&to={}", enc(&hop2));

    let dir = tempfile::tempdir().unwrap();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::REFERER, referer.parse().unwrap());
    let req = Request {
        url: s.url(&start).parse().unwrap(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, fast_opts()).wait().await.unwrap();
    let mut want = vec![0; 1 << 20];
    content::fill(211, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    assert!(!log.is_empty());
    assert!(
        log.iter().all(|e| e.referer.as_deref() == Some(referer)),
        "referer replaced on redirect: {:?}",
        log.iter()
            .map(|e| (&e.path, &e.referer))
            .collect::<Vec<_>>()
    );
}

/// `/redirect?to=<target>` with the target percent-encoded.
fn redirect_path(target: &str) -> String {
    let enc: String = target
        .chars()
        .map(|c| match c {
            ':' => "%3A".to_owned(),
            '/' => "%2F".to_owned(),
            '?' => "%3F".to_owned(),
            '=' => "%3D".to_owned(),
            '&' => "%26".to_owned(),
            c => c.to_string(),
        })
        .collect();
    format!("/redirect?to={enc}")
}

/// Every kind of redirect in one chain (#28): 301, 307, a page with a meta refresh (and a wait),
/// 308, then a page with a `Refresh` header that sets a cookie, and the file; named by its own
/// address, its wait kept, the cookie on every connection.
#[tokio::test]
async fn every_kind_of_redirect_is_followed() {
    let s = server("").await;
    let enc = |u: &str| url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>();
    let file = s.url("/gen/8M/the-real-name.bin?seed=31");
    let header_page = s.url(&format!(
        "/hop?how=header&cookie={}&to={}",
        enc("step=2"),
        enc(&file)
    ));
    let to_header_page = s.url(&format!("/redirect?code=308&to={}", enc(&header_page)));
    let meta_page = s.url(&format!("/hop?how=meta&wait=1&to={}", enc(&to_header_page)));
    let to_meta_page = s.url(&format!("/redirect?code=307&to={}", enc(&meta_page)));
    let start = format!("/redirect?code=301&to={}", enc(&to_meta_page));

    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(&start).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let started = std::time::Instant::now();
    let out = Download::start(req, fast_opts()).wait().await.unwrap();
    // The meta page's 1-second wait was kept.
    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
    assert_eq!(out.path.file_name().unwrap(), "the-real-name.bin");
    let mut want = vec![0; 8 << 20];
    content::fill(31, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let log = s.log();
    // Several connections fetched the file, every one with the page's cookie.
    assert!(log.len() > 1, "one connection only: {}", log.len());
    assert!(
        log.iter().all(|e| e.cookie.as_deref() == Some("step=2")),
        "the page's cookie went on to the file: {:?}",
        log.iter().map(|e| &e.cookie).collect::<Vec<_>>()
    );
}

/// A web page that leads nowhere is the download itself, asked for again after the look.
#[tokio::test]
async fn a_plain_web_page_is_still_downloaded() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/8K/page.html?seed=32").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, fast_opts()).wait().await.unwrap();
    assert_eq!(out.size, 8 << 10);
}

#[tokio::test]
async fn signed_links_that_expire_while_downloading_are_refreshed() {
    // Each redirect hands out a link good for 4 requests; connections drop every 256 KB, so they
    // keep asking for new ranges after their link expired. Counted in requests, not time (#201:
    // a link valid for 400 ms could expire on a starved CPU before the refresh that asked for it
    // had used it, and the download failed with LinkExpired).
    let s = server("rate=1M&drop_after=256K").await;
    let target = s.url("/gen/4M/signed.bin?seed=23");
    let path = format!("{}&uses=4", redirect_path(&target));
    let opts = Options {
        max_connections: 4,
        ..fast_opts()
    };
    let (log, size) = fetch(&s, &path, 23, opts).await;
    assert_eq!(size, 4 << 20);
    assert!(
        log.iter().any(|e| e.outcome == "expired"),
        "a link expired during the download"
    );
}

#[tokio::test]
async fn a_link_that_cannot_be_refreshed_reports_link_expired() {
    let s = server("rate=1M").await;
    let target = s.url("/gen/8M/x.bin?seed=24");
    let (_dir, state) = paused(&s, &redirect_path(&target)).await;
    // The stored link has expired and the original address is gone too.
    let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    saved.final_url = format!("{target}&expires=1").parse().unwrap();
    saved.url = s.url("/gone").parse().unwrap();
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    let err = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::LinkExpired), "{err}");
    assert!(state.exists(), "the data is kept for a fresh address");
}

#[tokio::test]
async fn resume_follows_the_original_address_when_the_redirected_one_expired() {
    let s = server("rate=1M").await;
    let target = s.url("/gen/8M/e.bin?seed=14");
    let (_dir, state) = paused(&s, &redirect_path(&target)).await;
    // The signed CDN link has expired: the stored final address now answers 404.
    let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert_ne!(saved.url, saved.final_url, "the download was redirected");
    saved.final_url = s.url("/expired-link").parse().unwrap();
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    let out = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("resumed from the refreshed address");
    let mut want = vec![0; 8 << 20];
    content::fill(14, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
}

#[tokio::test]
async fn a_dead_link_fails_fast_instead_of_retrying() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/d.bin?seed=15").await;
    // The address now answers 404 (and there is no other address to fall back to); the server
    // logs it ("gone" is no size).
    let mut saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let gone: url::Url = s.url("/gen/gone/d.bin").parse().unwrap();
    saved.url = gone.clone();
    saved.final_url = gone;
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    s.clear_log();
    // Default options: a retry would wait 1 s first, then longer.
    let err = Download::resume(state, Default::default(), Options::default())
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(
        matches!(err, mdm_engine::Error::Status(s) if s.as_u16() == 404),
        "{err}"
    );
    asked_once(&s).await;
}

/// Every request the server got since its log was cleared asks for another part: nothing was
/// asked again, so nothing was retried. Counted, not timed (#201: a 3 s budget, against the 1 s
/// a first retry waits, failed on a starved CPU).
async fn asked_once(s: &LabServer) {
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    let asked: Vec<_> = log
        .iter()
        .map(|e| (e.range.clone(), e.status, e.outcome.clone()))
        .collect();
    let mut ranges: Vec<_> = log.iter().map(|e| e.range.clone()).collect();
    ranges.sort();
    ranges.dedup();
    assert!(!log.is_empty(), "nothing was asked");
    assert_eq!(ranges.len(), log.len(), "a part was asked again: {asked:?}");
}

/// Point a paused download's state at its own address plus the fault overrides `faults`.
fn with_faults(state: &std::path::Path, faults: &str) {
    let mut saved = mdm_engine::state::ResumeState::load(state).unwrap();
    for url in [&mut saved.url, &mut saved.final_url] {
        let q = format!("{}&{faults}", url.query().unwrap_or(""));
        url.set_query(Some(&q));
    }
    std::fs::write(state, serde_json::to_vec(&saved).unwrap()).unwrap();
}

#[tokio::test]
async fn a_web_page_instead_of_the_file_stops_the_resume() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/w.bin?seed=16").await;
    // The link now leads to a sign-in page.
    with_faults(&state, "html=true");
    s.clear_log();
    // Default options: a retry would wait 1 s first, then longer.
    let err = Download::resume(state.clone(), Default::default(), Options::default())
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::GotWebPage), "{err}");
    asked_once(&s).await;
    assert!(state.exists(), "the data is kept for a later resume");
}

#[tokio::test]
async fn a_server_that_sometimes_ignores_ranges_still_completes() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/r.bin?seed=17").await;
    // Every other request is answered in full (same file, same validator): not a changed file.
    with_faults(&state, "no_range_every=2");
    let out = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("completes");
    let mut want = vec![0; 8 << 20];
    content::fill(17, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
}

#[tokio::test]
async fn a_missing_folder_is_reported_and_nothing_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("unplugged");
    let err = Download::resume(gone.join("a.bin.mdm.json"), Default::default(), fast_opts())
        .err()
        .expect("refused");
    assert!(
        matches!(&err, mdm_engine::Error::DestinationUnavailable(p) if *p == gone),
        "{err}"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn a_path_too_long_for_windows_is_refused_before_anything_is_created() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join(format!("{}.bin", "n".repeat(250)));
    let req = Request {
        url: s.url("/gen/64K/x.bin").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::File(dest),
    };
    let err = Download::start(req, fast_opts()).wait().await.unwrap_err();
    assert!(matches!(err, mdm_engine::Error::PathTooLong(_)), "{err}");
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn a_file_bigger_than_the_drive_is_refused_before_it_starts() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    // 1 PiB: no test machine has that free.
    let req = Request {
        url: s.url("/gen/1125899906842624/huge.bin").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let err = Download::start(req, fast_opts()).wait().await.unwrap_err();
    assert!(matches!(err, mdm_engine::Error::NoSpace { .. }), "{err}");
    assert!(
        std::fs::read_dir(dir.path()).unwrap().next().is_none(),
        "nothing is left behind"
    );
}

#[tokio::test]
async fn cookies_are_sent_to_their_own_host() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::COOKIE, "sid=secret".parse().unwrap());
    let req = Request {
        url: s.url("/gen/2M/c.bin?seed=4").parse().unwrap(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    Download::start(req, fast_opts()).wait().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        s.log()
            .iter()
            .all(|e| e.cookie.as_deref() == Some("sid=secret"))
    );
}

/// `u` percent-encoded for a query's value.
fn enc(u: &str) -> String {
    url::form_urlencoded::byte_serialize(u.as_bytes()).collect()
}

/// The log's entries for `host` (its `Host` header's name, without the port).
fn for_host<'a>(log: &'a [LogEntry], host: &str) -> Vec<&'a LogEntry> {
    log.iter()
        .filter(|e| {
            e.host
                .as_deref()
                .is_some_and(|h| h.split(':').next() == Some(host))
        })
        .collect()
}

/// #1540: a download that redirects through a sign-in host to a CDN, as file hosts' do. The
/// link's host (A) has the browser's session, the sign-in step (B) sets a cookie for the CDN's
/// whole domain on its redirect, and the file (C) wants that cookie and the browser's own for
/// it, on every connection. Each host gets its own cookies and no other's: the link's never
/// reaches B or C, C's never A or B, and a browser cookie of a host the download never asks
/// goes nowhere.
#[tokio::test]
async fn cookies_follow_a_redirect_chain_each_to_its_own_hosts() {
    let s = server("").await;
    let port = s.addr().port();
    let file = format!(
        "http://files.cdn.test:{port}/gen/4M/chain.bin?seed=41&require_cookie={}",
        enc("gate=open,tok=c")
    );
    let b = format!(
        "http://login.cdn.test:{port}/jump?to={}&set={}",
        enc(&file),
        enc("gate=open; Domain=cdn.test; Path=/")
    );
    let a = format!("http://site.test:{port}/jump?to={}", enc(&b));
    // The browser's cookies as the extension hands them over: each with its domain.
    let jar = CookieJar::new();
    assert!(jar.add_browser("sid", "a", "site.test", true, "/", false, None));
    assert!(jar.add_browser("tok", "c", "files.cdn.test", true, "/", false, None));
    assert!(jar.add_browser("far", "x", "other.test", true, "/", false, None));
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::COOKIE, "sid=a".parse().unwrap());
    let here: Vec<std::net::IpAddr> = vec!["127.0.0.1".parse().unwrap()];
    let opts = Options {
        hosts: ["site.test", "login.cdn.test", "files.cdn.test"]
            .iter()
            .map(|h| (h.to_string(), here.clone()))
            .collect(),
        cookie_jar: Some(Arc::new(jar)),
        max_connections: 4,
        ..fast_opts()
    };
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: a.parse().unwrap(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, opts).wait().await.expect("downloaded");
    assert_eq!(content_len(&out.path, 41), Some(4 << 20), "content");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let log = s.log();
    let cookie = |e: &LogEntry| e.cookie.clone().unwrap_or_default();
    let (at_a, at_b, at_c) = (
        for_host(&log, "site.test"),
        for_host(&log, "login.cdn.test"),
        for_host(&log, "files.cdn.test"),
    );
    assert!(
        !at_a.is_empty() && !at_b.is_empty() && at_c.len() >= 2,
        "every hop asked, the file in parts"
    );
    assert!(
        at_a.iter().all(|e| cookie(e) == "sid=a"),
        "A: its own session only"
    );
    assert!(
        at_b.iter().all(|e| e.cookie.is_none()),
        "B: nothing of A's or C's"
    );
    for e in &at_c {
        let mut got: Vec<String> = cookie(e).split("; ").map(str::to_owned).collect();
        got.sort_unstable();
        assert_eq!(
            got,
            ["gate=open", "tok=c"],
            "C: B's cookie for its domain and its own"
        );
        assert!(e.status == 200 || e.status == 206, "C answered the file");
    }
    assert!(
        log.iter().all(|e| !cookie(e).contains("far=")),
        "a host never asked gets nothing"
    );
}

/// #1540: a server that sets a cookie on a redirect to its own host (a session for the file it
/// sends to) gets it back there, with the browser's own; the download makes its jar itself when
/// it is given none.
#[tokio::test]
async fn a_cookie_set_on_a_redirect_goes_back_to_its_host() {
    let s = server("").await;
    let file = format!(
        "/gen/2M/own.bin?seed=42&require_cookie={}",
        enc("sid=a,step=2")
    );
    let path = format!("/jump?to={}&set={}", enc(&file), enc("step=2; Path=/"));
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::COOKIE, "sid=a".parse().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(&path).parse().unwrap(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, fast_opts())
        .wait()
        .await
        .expect("downloaded");
    assert_eq!(content_len(&out.path, 42), Some(2 << 20), "content");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let files: Vec<_> = s
        .log()
        .into_iter()
        .filter(|e| e.path.starts_with("/gen/"))
        .collect();
    assert!(!files.is_empty());
    assert!(
        files.iter().all(|e| e.status == 200 || e.status == 206),
        "never refused"
    );
}

/// #1540, and MDM's rule since before it: nothing goes from https down to http. A link over HTTPS
/// that redirects to a plain-HTTP server: neither the link's cookie nor the browser's cookie for
/// that server reaches it.
#[tokio::test]
async fn no_cookie_goes_from_https_down_to_http() {
    let plain = server("").await;
    let secure = LabServer::start(Config {
        tls: true,
        ..Config::default()
    })
    .await
    .unwrap();
    let file = plain.url("/gen/1M/down.bin?seed=43");
    let path = format!("/jump?to={}", enc(&file));
    let jar = CookieJar::new();
    assert!(jar.add_browser("plain", "1", "127.0.0.1", true, "/", false, None));
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::COOKIE, "sid=a".parse().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: secure.url(&path).parse().unwrap(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        extra_roots: vec![secure.ca_der().unwrap()],
        cookie_jar: Some(Arc::new(jar)),
        ..fast_opts()
    };
    Download::start(req, opts).wait().await.expect("downloaded");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let asked = secure.log();
    assert!(!asked.is_empty() && asked.iter().all(|e| e.cookie.as_deref() == Some("sid=a")));
    let down = plain.log();
    assert!(!down.is_empty());
    assert!(
        down.iter().all(|e| e.cookie.is_none()),
        "a cookie went down to http: {:?}",
        down.iter().map(|e| e.cookie.is_some()).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_download_completing_during_a_progress_save_finishes() {
    // #116: progress saved every millisecond, so one is under way (flushing the part file) as
    // the last bytes arrive. The download must wait for it, then finish: no "part file still
    // in use", and no progress file written beside the finished file afterwards (#106).
    let s = server("rate=4M").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/8M/s.bin?seed=34").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        save_interval: std::time::Duration::from_millis(1),
        ..fast_opts()
    };
    let out = Download::start(req, opts).wait().await.expect("finished");
    assert_eq!(std::fs::metadata(&out.path).unwrap().len(), 8 << 20);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(
        !mdm_engine::state::state_path(&out.path).exists(),
        "no progress file beside the finished file"
    );
}

#[tokio::test]
async fn crash_after_the_final_rename_completes_on_resume() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M/f.bin?seed=13").await;
    // Simulate a crash right after the part file was renamed, before the state was removed.
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    std::fs::rename(mdm_engine::naming::part_path(&saved.dest), &saved.dest).unwrap();
    let out = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .expect("recognised as complete");
    assert_eq!(out.path, saved.dest);
    assert!(!state.exists(), "state removed");
}

#[tokio::test]
async fn resume_rejects_damaged_part_file() {
    let s = server("rate=1M").await;
    let (_dir, state) = paused(&s, "/gen/8M?seed=9").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(mdm_engine::naming::part_path(&saved.dest))
        .unwrap()
        .set_len(10)
        .unwrap();
    let err = Download::resume(state, Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::BadState(_)), "{err}");
}

#[tokio::test]
async fn changed_file_fails() {
    // Requests 1–4 see the original validators (probe + 3 range answers confirm ranges);
    // from request 5 on the file has "changed", so If-Range yields 200.
    let s = server("rate=2M&etag_change_every=5").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/4M").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let err = Download::start(req, fast_opts()).wait().await.unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
}

/// #1646: the file changes during the very first burst of requests, before any part has come
/// (`etag_change_every=2`: the first answer is one version, every ranged request after it gets
/// the next one whole, its `If-Range` refused). With a whole-file digest on the answers
/// (`digest=1`) that is a changed file, as it is once a part has come (`changed_file_fails`);
/// before, those answers read as a server without ranges and the download went on with its
/// first connection alone, saying nothing.
#[tokio::test]
async fn a_file_that_changes_in_the_first_burst_fails_by_its_digest() {
    let s = server("rate=2M&digest=1&etag_change_every=2").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/4M").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let err = Download::start(req, fast_opts()).wait().await.unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    // The server logs an answer once its body is dropped, which may come after the download
    // has failed (on GitHub's Linux arm64 runner the log had none of the ranged requests yet).
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    // The ranged requests were all answered whole, with the next version: none was a part.
    let ranged: Vec<_> = s.log().into_iter().filter(|e| e.range.is_some()).collect();
    assert!(!ranged.is_empty(), "no ranged request was sent");
    assert!(ranged.iter().all(|e| e.status == 200), "{ranged:?}");
}

/// The same without a digest: nothing tells those answers from a server that ignores ranges
/// (a CDN's nodes each have their own ETag and date, `per_node_etag`), so the download goes on
/// with its first connection, and what it saves is that connection's version, whole.
#[tokio::test]
async fn without_a_digest_a_first_burst_of_whole_answers_is_a_server_without_ranges() {
    let s = server("rate=2M&etag_change_every=2").await;
    let (_, size) = fetch(&s, "/gen/4M", 0, fast_opts()).await;
    assert_eq!(size, 4 << 20);
}

#[tokio::test]
async fn speed_limit_caps_the_whole_download() {
    // 8 connections, but the limit is per download (IDM: "for one file").
    let s = server("").await;
    // The download alone is timed, not the wait for the server's log (#201: `fetch` waits for
    // it, which a starved CPU stretched to seconds).
    let timed = |path: &str, seed: u64, opts: Options| {
        let dir = tempfile::tempdir().unwrap();
        let req = Request {
            url: s.url(path).parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        };
        async move {
            let started = std::time::Instant::now();
            let out = Download::start(req, opts)
                .wait()
                .await
                .expect("download succeeds");
            let secs = started.elapsed().as_secs_f64();
            let mut want = vec![0; 2 << 20];
            content::fill(seed, 0, &mut want);
            assert!(
                std::fs::read(&out.path).unwrap() == want,
                "content mismatch"
            );
            drop(dir);
            secs
        }
    };
    // At the same time, a yardstick: the same 2 MiB at 1 MiB/s, paced by the server on one
    // connection, with no limit of ours. It takes 2 s on an idle machine, and as long as the
    // machine makes it on a busy one.
    // An unlimited global cap beside the limit counts the bytes the connections pay for.
    let paid = std::sync::Arc::new(mdm_engine::limiter::Limiter::new(None));
    let limited = Options {
        speed_limit: Some(1 << 20),
        global: Some(paid.clone()),
        ..fast_opts()
    };
    let one = Options {
        max_connections: 1,
        ..fast_opts()
    };
    let (secs, paced) = tokio::join!(
        timed("/gen/2M/limited.bin?seed=12", 12, limited),
        timed("/gen/2M/paced.bin?seed=13&rate=1M", 13, one),
    );
    // At least the time the limit allows: the budget builds up from the download's start, so
    // 2 MiB can't come in under 2 s (without the limit: well under a second).
    assert!(secs >= 1.9, "2 MB at 1 MB/s took {secs:.2}s");
    // Every byte kept was paid for once: no byte waits for the limit twice (or for bytes thrown
    // away), whatever the machine's speed.
    assert_eq!(paid.taken(), 2 << 20, "bytes paid for");
    // The upper bound only catches a limit far too strict: 5 times the yardstick, about 10 s on
    // an idle machine (#201: a fixed 6 s failed on a starved CPU or a busy CI runner, which took
    // 6-17 s; there the limited download took up to 3.9 times as long as the yardstick).
    assert!(
        secs < 5.0 * paced,
        "2 MB at 1 MB/s took {secs:.2}s (paced by the server: {paced:.2}s)"
    );
}

/// #39: under a low limit each connection waits seconds for its turn; Stop ends those waits
/// at once instead of waiting them out (it took about 4 s at 400 KB/s in the app).
#[tokio::test]
async fn stop_is_prompt_under_a_low_limit() {
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/8M/slow.bin?seed=41").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    // The global cap starts unlimited: it only counts the bytes each connection pays for, until
    // the test needs a connection in a long wait.
    let global = std::sync::Arc::new(mdm_engine::limiter::Limiter::new(None));
    let opts = Options {
        speed_limit: Some(32 << 10),
        global: Some(global.clone()),
        ..fast_opts()
    };
    let dl = Download::start(req, opts);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while dl.snapshot().downloaded < 64 << 10 {
        assert!(std::time::Instant::now() < deadline, "never started");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // A wait that can't pass for a slow machine (#201: a 1 s budget failed on a starved CPU,
    // where the stop itself took up to 3.4 s, about as long as the waits it must not sit out).
    // The cap goes to 32 KB/s with 4 MiB owed: any connection paying from now on waits two
    // minutes. Stop is pressed once one of them is in that wait.
    global.set(Some(32 << 10));
    let _ = tokio::time::timeout(std::time::Duration::ZERO, global.acquire(4 << 20)).await;
    let owed = global.taken();
    while global.taken() == owed {
        assert!(
            std::time::Instant::now() < deadline,
            "no connection paid again"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    // Measured from Stop: a stop that waited would take 2 minutes, a prompt one well under 10 s
    // however busy the machine (it still writes what arrived, and the resume state).
    dl.cancel();
    let stopped = tokio::time::timeout(std::time::Duration::from_secs(10), dl.wait())
        .await
        .expect("Stop waited out the speed limit");
    assert!(
        matches!(stopped, Err(mdm_engine::Error::Cancelled)),
        "{:?}",
        stopped.map(|o| o.size)
    );
}

/// #621: a limit raised or removed while connections wait under the old one applies to those
/// waits at once. Here they wait at 256 bytes/s, where a chunk owes half a minute (the wait used
/// to be sat out: 1 MiB took 29 s after the limit went up), then the limit goes away (the global
/// cap) or up four million times (this download's).
#[tokio::test]
async fn a_raised_limit_wakes_the_connections_waiting() {
    let s = server("").await;
    for (seed, global) in [(44u64, true), (43, false)] {
        let dir = tempfile::tempdir().unwrap();
        let req = Request {
            url: s
                .url(&format!("/gen/1M/raised.bin?seed={seed}"))
                .parse()
                .unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        };
        let cap = std::sync::Arc::new(mdm_engine::limiter::Limiter::new(Some(256)));
        let opts = Options {
            speed_limit: (!global).then_some(256),
            global: global.then(|| cap.clone()),
            ..fast_opts()
        };
        let dl = Download::start(req, opts);
        // Long enough for the connections to be waiting their turn.
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let before = dl.snapshot().downloaded;
        let raised = std::time::Instant::now();
        if global {
            cap.set(None);
        } else {
            dl.set_speed_limit(Some(1 << 30));
        }
        let out = tokio::time::timeout(std::time::Duration::from_secs(60), dl.wait())
            .await
            .expect("still waiting a minute after the limit went up")
            .expect("download succeeds");
        let took = raised.elapsed();
        println!("global: {global}, {before} bytes before, the rest in {took:?}");
        assert_eq!(out.size, 1 << 20);
        let mut want = vec![0; 1 << 20];
        content::fill(seed, 0, &mut want);
        assert!(
            std::fs::read(&out.path).unwrap() == want,
            "content mismatch"
        );
        // Unlimited, 1 MiB from this machine takes well under a second; the slack is for a
        // busy one. The old waits took a minute.
        assert!(
            took < std::time::Duration::from_secs(10),
            "global: {global}, took {took:?} after the limit went up"
        );
    }
}

#[tokio::test]
async fn the_finished_file_can_take_the_servers_date() {
    // Options → Downloads → "Set file creation date as provided by the server": the lab server
    // dates its files 1_790_000_000 s after the epoch.
    let s = server("").await;
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/1M/dated.bin?seed=40").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        server_time: true,
        ..fast_opts()
    };
    let out = Download::start(req, opts)
        .wait()
        .await
        .expect("download succeeds");
    let meta = std::fs::metadata(&out.path).unwrap();
    let server = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000);
    assert_eq!(meta.modified().unwrap(), server);
    #[cfg(windows)]
    assert_eq!(meta.created().unwrap(), server);
    // Without the option the file keeps the time it was written.
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url("/gen/1M/undated.bin?seed=41").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, fast_opts()).wait().await.unwrap();
    assert_ne!(
        std::fs::metadata(&out.path).unwrap().modified().unwrap(),
        server
    );
}

#[tokio::test]
async fn a_pac_script_routes_through_its_proxy() {
    // The lab server stands in for the proxy: a proxy is sent the whole address and the lab
    // server answers by path, so a host that can't exist only works through the script's proxy.
    let s = server("").await;
    let port = s.url("/").parse::<url::Url>().unwrap().port().unwrap();
    let script = format!(
        "function FindProxyForURL(url, host) {{ \
           return dnsDomainIs(host, '.invalid') ? 'PROXY 127.0.0.1:{port}' : 'DIRECT'; }}"
    );
    let opts = Options {
        proxy: mdm_engine::Proxy::Pac {
            script: std::sync::Arc::from(script.as_str()),
        },
        max_connections: 1,
        ..fast_opts()
    };
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: "http://nowhere.invalid/gen/64K?seed=23".parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, opts)
        .wait()
        .await
        .expect("downloaded through the proxy");
    let mut want = vec![0; 64 << 10];
    content::fill(23, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
}

/// #28: a one-time link (the second request for it is refused). The look Download File Info
/// makes is kept and the download reads it, with one connection or several (the others are
/// refused and connection 1 goes on alone); without it the download is refused, as reported.
#[tokio::test]
async fn a_one_time_link_is_read_from_the_kept_answer() {
    let s = server("").await;
    for (n, connections) in [(1u64, 1u32), (2, 8)] {
        let url: url::Url = s
            .url(&format!("/gen/2M/once{n}.zip?once=1&seed={n}"))
            .parse()
            .unwrap();
        let opts = Options {
            max_connections: connections,
            ..fast_opts()
        };
        let (info, kept) = mdm_engine::probe_kept(url.clone(), Default::default(), &opts)
            .await
            .unwrap();
        assert_eq!(info.size, Some(2 << 20));
        assert!(kept.is_some(), "a 200 from byte 0 is kept");
        let dir = tempfile::tempdir().unwrap();
        let req = Request {
            url: url.clone(),
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        };
        let out = Download::start_with(req, opts.clone(), kept)
            .wait()
            .await
            .unwrap_or_else(|e| panic!("{connections} connection(s): {e}"));
        let data = std::fs::read(&out.path).unwrap();
        let mut want = vec![0; data.len()];
        content::fill(n, 0, &mut want);
        assert!(data == want && data.len() == 2 << 20, "content");
    }
    // Asked again (the look's answer not kept): refused.
    let url: url::Url = s.url("/gen/1M/once9.zip?once=1&seed=9").parse().unwrap();
    mdm_engine::probe(url.clone(), Default::default(), &fast_opts())
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url,
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    assert!(Download::start(req, fast_opts()).wait().await.is_err());
}

/// A download watched from outside while it runs (`a_slow_disk_does_not_stop_the_transfer`).
struct Watched {
    /// From the start until every byte had arrived (`Snapshot::downloaded` counts the bytes
    /// waiting in memory for the disk too): the transfer, without what the disk takes after it.
    received: std::time::Duration,
    /// While the first slow flush held the writes (`gate` taken exclusively): the bytes that
    /// arrived meanwhile, and the bytes still to come when it began.
    during_flush: Option<(u64, u64)>,
    /// The longest time no byte arrived, until all but the last sixteenth had. Not counted
    /// while the computer's own disk holds a write ([`SlowDisk::writing`]): a busy computer's
    /// disk once held every connection's write for about 8 s at once, no flush running, and the
    /// test can't hold it to a pace. A flush of the modelled disk holds the writes before they
    /// reach it, so its stalls still count.
    ///
    /// [`SlowDisk::writing`]: mdm_engine::slowdisk::SlowDisk::writing
    quiet: std::time::Duration,
    /// Connections shed as much slower than the others.
    shed: usize,
}

async fn watch(
    d: Download,
    size: u64,
    disk: Option<&mdm_engine::slowdisk::SlowDisk>,
) -> (Result<mdm_engine::Outcome, mdm_engine::Error>, Watched) {
    use mdm_engine::download::State;
    let started = std::time::Instant::now();
    let mut received = None;
    // `downloaded` when the flush was first seen holding the gate.
    let mut flush_began: Option<u64> = None;
    let mut during_flush = None;
    let (mut last, mut last_at, mut quiet) = (0, started, std::time::Duration::ZERO);
    let (slow, mut shed, mut seen) = (mdm_engine::Error::SlowConnection.to_string(), 0, 0);
    loop {
        let v = d.snapshot();
        // The last bytes may wait for the disk with the rest of their connection's memory.
        let computers_disk = disk.is_some_and(|d| d.writing() > 0);
        if v.downloaded > last || v.downloaded >= size - size / 16 || computers_disk {
            last = v.downloaded;
            last_at = std::time::Instant::now();
        }
        quiet = quiet.max(last_at.elapsed());
        let since = seen;
        for e in v.events.iter().filter(|e| e.seq > since) {
            shed += usize::from(e.text.contains(&slow));
            seen = e.seq;
        }
        let flushing = disk.is_some_and(|d| d.gate.try_read().is_err());
        if flushing && flush_began.is_none() && during_flush.is_none() {
            flush_began = Some(v.downloaded);
        } else if !flushing && let Some(at) = flush_began.take() {
            during_flush = Some((v.downloaded - at, size - at));
        }
        if received.is_none() && v.downloaded >= size {
            received = Some(started.elapsed());
        }
        if matches!(v.state, State::Done | State::Failed | State::Cancelled) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    let received = received.unwrap_or_else(|| started.elapsed());
    (
        d.wait().await,
        Watched {
            received,
            during_flush,
            quiet,
            shed,
        },
    )
}

/// #361, #782: a disk slower than the network must not hold up the download, and none of its
/// connections reconnects for it.
///
/// First a flush that holds up every write (as on NTFS) for 1.5 s: the connections keep
/// receiving meanwhile. Before (#361): the connections stood still during each flush, one per
/// save tick, and were then told apart as slow (reconnections, on top of the stalls). It
/// measures the transfer, not the disk: the bytes received while the flush runs, and the time
/// until every byte arrived. The time until the download completes also counts the real disk
/// taking in 160 MB: on GitHub's Windows runners that alone took 1 s to over 13 s (Windows held
/// the writes into its cache to the disk's pace: 19 MB writes took up to 5.9 s with no flush
/// running), and failed the old wall-clock bound now and then (#518): 7.9 s against 2.6 s, with
/// every byte received in 1.4 s against 1.0 s.
///
/// Then a disk behind the network (#782): the link gives 160 MB/s, the disk takes 48 MiB/s
/// behind a 256 MiB cache, and a flush holds the writes until the cache is written. Once the
/// connections' memory is full the download goes at the disk's pace: evenly, with no connection
/// shed. The download itself is too short for 0.5.2's flushes to grow past what memory covers
/// (`examples/slow_disk` measures that: a 12.5 s freeze 2.9 GB in); the test keeps what the fix
/// does, and its unit tests (`a_flush_starts_only_when_it_should_be_short`,
/// `waiting_for_the_disk_never_makes_a_connection_slow`) what 0.5.2 did wrong.
#[tokio::test]
async fn a_slow_disk_does_not_stop_the_transfer() {
    const SIZE: u64 = 160 << 20;
    let s = server("rate=20M").await; // 8 connections, about 160 MB/s together
    let dir = tempfile::tempdir().unwrap();
    // The same download with a disk that never stalls, on this machine at this moment: the
    // yardstick the slow flush is measured against (#518: a fixed limit failed on busy runners).
    let (done, yardstick) = watch(
        Download::start(
            Request {
                url: s.url("/gen/160M/a.bin?seed=518").parse().unwrap(),
                headers: Default::default(),
                dest: Destination::Dir(dir.path().to_owned()),
            },
            Options {
                save_interval: std::time::Duration::from_millis(100),
                ..fast_opts()
            },
        ),
        SIZE,
        None,
    )
    .await;
    done.expect("the yardstick download succeeds");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let before = s.log().len();
    let slow = mdm_engine::slowdisk::SlowDisk::slow_flush(std::time::Duration::from_millis(1500));
    let opts = Options {
        save_interval: std::time::Duration::from_millis(100),
        slow_disk: Some(slow.clone()),
        ..fast_opts()
    };
    let (out, slowed) = watch(
        Download::start(
            Request {
                url: s.url("/gen/160M/a.bin?seed=361").parse().unwrap(),
                headers: Default::default(),
                dest: Destination::Dir(dir.path().to_owned()),
            },
            opts,
        ),
        SIZE,
        Some(&slow),
    )
    .await;
    let out = out.expect("download succeeds");
    assert_eq!(out.size, SIZE);
    assert_eq!(content_len(&out.path, 361), Some(SIZE), "content mismatch");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log().split_off(before);
    // The connections kept receiving while the flush held their writes: 16 MiB in its 1.5 s
    // (or the rest of the file), where connections waiting for the disk take in a batch each at
    // most (8 x 256 KiB). Measured: 143 MB; with the connections writing during the flush, 0.6
    // to 2.8 MB (and every byte in 2.2 s against 1.0 s, which the bound below lets through).
    let (grew, left) = slowed
        .during_flush
        .expect("a slow flush ran while the connections received");
    assert!(
        grew >= (16 << 20).min(left),
        "{grew} bytes received during the slow flush ({left} left when it began)"
    );
    // Every byte arrived about as soon as without the slow flush, with room for a busy machine:
    // 4.5 s more, or most of the yardstick again when it is long (a busy runner slows this run as
    // much as the yardstick's). Before the fix every tick's flush stalled all writes for 1.5 s,
    // one per 0.1 s tick: 7.6 s measured against about 1 s.
    let allowed = (yardstick.received + std::time::Duration::from_millis(4500))
        .max(yardstick.received.mul_f64(1.8) + std::time::Duration::from_millis(1500));
    assert!(
        slowed.received < allowed,
        "every byte in {:?}, the same download without the slow flush {:?}",
        slowed.received,
        yardstick.received
    );
    // No connection reconnected because of the disk's stall: the probe, seven more, and the
    // planner's closing splits only.
    assert!(log.len() < 48, "{} requests: {log:?}", log.len());
    assert_eq!(slowed.shed, 0, "connections shed during the slow flush");

    // A disk behind the network, the link a real one (`burst`: it doesn't bank what the client
    // didn't take, so a connection that stood still restarts at the link's pace).
    const BEHIND: u64 = 768 << 20;
    let s = server("rate=20M&burst=1M").await;
    let disk = mdm_engine::slowdisk::SlowDisk::new(48 << 20, 256 << 20, Default::default());
    let (out, behind) = watch(
        Download::start(
            Request {
                url: s.url("/gen/768M/b.bin?seed=782").parse().unwrap(),
                headers: Default::default(),
                dest: Destination::Dir(dir.path().to_owned()),
            },
            Options {
                save_interval: std::time::Duration::from_millis(100),
                slow_disk: Some(disk.clone()),
                ..fast_opts()
            },
        ),
        BEHIND,
        Some(&disk),
    )
    .await;
    let out = out.expect("download succeeds");
    assert_eq!(out.size, BEHIND);
    assert_eq!(
        content_len(&out.path, 782),
        Some(BEHIND),
        "content mismatch"
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let stats = disk.stats();
    let (flushes, holds) = (stats.flushes, stats.holds);
    eprintln!(
        "disk behind: {} shed, every byte in {:?}, longest quiet {:?}, flushes {flushes:?}, \
         writes held {holds:?}",
        behind.shed, behind.received, behind.quiet
    );
    // Measured: none shed, at most 11 ms without a byte (until the last sixteenth, which may
    // wait for the disk with the rest of its connection's memory). One flush during the
    // transfer, then the last one once every byte is in: a second one right after the first,
    // expected by the seconds since it rather than the bytes, held the writes for 3 s on
    // GitHub's macOS runners and nothing arrived for 1.2 to 1.5 s of it (`Synced::expected`).
    // The flush during the transfer holds the writes 0.7 to 1.2 s (the 33 to 57 MiB the disk
    // still has to write), on GitHub's Linux runners as here; the machine's own flush after it
    // took 0.01 to 0.9 s there, and once, on a runner whose disk was busy, several seconds
    // (#1626: the flush 7.6 s, nothing arrived for 6 s): it held the writes too then, a stall
    // of the runner's disk, not of the disk modelled here. With the runner's disk held to
    // 16 MiB/s, the same: 9 runs in 12 failed (each whose flush came during the transfer), 4 s
    // of real flush, 3.2 to 3.4 s without a byte; with the real flush outside the hold, none.
    assert_eq!(behind.shed, 0, "connections shed for the disk's pace");
    assert!(
        behind.quiet < std::time::Duration::from_millis(1200),
        "nothing arrived for {:?} (flushes: {flushes:?}, writes held {holds:?})",
        behind.quiet
    );
}

/// #1633: when the disk is already busy as the download starts, the start-up resume state's
/// `fsync` holds up the saver for seconds while the connections keep writing into the cache.
/// That late first progress check must not flush the whole cache at once and freeze the transfer,
/// both on a fast link that fills the cache and on a slower link (~45 MiB/s) that stays under
/// the disk's rate so the cache still has `HOLD_MAX` free.
///
/// Whether a flush runs during the transfer is the runner's pace, not the test's: when the link
/// gives less (30 MiB/s on GitHub's macOS runner) or the download takes longer to start (the
/// queued bytes drain meanwhile), the memory covers a flush, and the rule rightly runs one (2.4 s,
/// nothing stood still for more than 29 ms). So this checks what the user sees, no stall and no
/// connection shed; which flushes the rule lets through, at every pace and start, is
/// `download::tests::a_busy_start_flushes_only_what_the_memory_covers`, on the disk's own clock.
/// On the fast link the connections' memory is full the whole way (the disk sets the pace), so
/// any stall of the computer's own disk stopped the transfer too: 5 runs in 54 failed here with
/// gigabytes written beside the test (1.5 to 5.3 s without a byte), and where it was measured,
/// all eight connections' writes to the part file waited 8 s at once for the computer's disk,
/// no flush running. The quiet time leaves those out (`Watched::quiet`).
#[tokio::test]
async fn a_busy_disk_at_the_start_does_not_stop_the_transfer() {
    const SIZE: u64 = 1024 << 20;
    const SLOWER: u64 = 512 << 20;
    for (label, size, rate, path, seed) in [
        (
            "busy start",
            SIZE,
            "rate=20M&burst=1M",
            "/gen/1024M/busy.bin?seed=1633",
            1633u64,
        ),
        (
            "busy start (slower link)",
            SLOWER,
            "rate=6M&burst=1M",
            "/gen/512M/busy-slow.bin?seed=1634",
            1634u64,
        ),
    ] {
        let s = server(rate).await;
        let dir = tempfile::tempdir().unwrap();
        let disk = mdm_engine::slowdisk::SlowDisk::new(48 << 20, 256 << 20, Default::default());
        // 240 MiB already queued on the 48 MiB/s disk (5 s before the start-up state's sync finishes).
        disk.write(240 << 20, || ());
        let (out, behind) = watch(
            Download::start(
                Request {
                    url: s.url(path).parse().unwrap(),
                    headers: Default::default(),
                    dest: Destination::Dir(dir.path().to_owned()),
                },
                Options {
                    save_interval: std::time::Duration::from_millis(100),
                    slow_disk: Some(disk.clone()),
                    ..fast_opts()
                },
            ),
            size,
            Some(&disk),
        )
        .await;
        let out = out.expect("download succeeds");
        assert_eq!(out.size, size);
        assert_eq!(content_len(&out.path, seed), Some(size), "content mismatch");
        tokio::time::timeout(SETTLE, s.settled())
            .await
            .expect("every request ends");
        let stats = disk.stats();
        let (flushes, holds) = (stats.flushes, stats.holds);
        eprintln!(
            "{label}: {} shed, every byte in {:?}, longest quiet {:?}, flushes {flushes:?}, \
             writes held {holds:?}",
            behind.shed, behind.received, behind.quiet
        );
        assert_eq!(behind.shed, 0, "connections shed for the disk's pace");
        assert!(
            behind.quiet < std::time::Duration::from_millis(1200),
            "nothing arrived for {:?} (flushes: {flushes:?}, writes held {holds:?})",
            behind.quiet
        );
    }
}

/// How long a pause or a resume may take here (#1328): generous for a busy runner, where a stop
/// once took 3.4 s (#201), and far from what the disk took before the fix (10 s and more).
const PROMPT: std::time::Duration = std::time::Duration::from_secs(4);

/// #1328: Pause while the disk is flushing (a disk slower than the network, where a flush and
/// then the last one took 80 s measured): the connections close and the download says it is
/// stopped at once; what they received and the resume state are written once the disk lets
/// them. A resume asked for meanwhile waits for that, and goes on from the state saved last
/// rather than the one it was handed.
#[tokio::test]
async fn pause_is_prompt_while_the_disk_flushes() {
    use mdm_engine::download::State;
    const SIZE: u64 = 32 << 20;
    let s = server("rate=512K").await; // 8 connections, 4 MB/s together
    let dir = tempfile::tempdir().unwrap();
    let flush = std::time::Duration::from_secs(10);
    let disk = mdm_engine::slowdisk::SlowDisk::slow_flush(flush);
    let opts = Options {
        save_interval: std::time::Duration::from_millis(100),
        slow_disk: Some(disk.clone()),
        ..fast_opts()
    };
    let dl = Download::start(
        Request {
            url: s.url("/gen/32M/paused.bin?seed=1328").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        },
        opts,
    );
    // A flush during the transfer holds the disk (and the writes): the first comes once 2 MiB
    // are in.
    let deadline = std::time::Instant::now() + SETTLE;
    while disk.gate.try_read().is_ok() {
        assert!(std::time::Instant::now() < deadline, "no flush began");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let file = dl.snapshot().file.expect("the download has its file");
    let state = mdm_engine::state::state_path(&file);
    let asked = std::time::Instant::now();
    dl.cancel();
    while !matches!(dl.snapshot().state, State::Stopping | State::Cancelled) {
        assert!(
            asked.elapsed() < PROMPT,
            "still {:?} {:?} after Pause, the disk flushing",
            dl.snapshot().state,
            asked.elapsed()
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let stopped = asked.elapsed();
    // The connections are closed: the server sees every request end.
    tokio::time::timeout(PROMPT.saturating_sub(asked.elapsed()), s.settled())
        .await
        .expect("the connections closed at once");
    let closed = asked.elapsed();
    assert!(
        dl.snapshot().state == State::Stopping,
        "the flush still runs"
    );
    assert!(mdm_engine::naming::is_settling(&file));
    // What came in: all of it is saved once the disk lets it.
    let received = dl.snapshot().downloaded;
    // The state as it is now, from before the flush under way: resumed from it, everything
    // since would come again.
    let stale = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(
        stale.downloaded() < received,
        "{} of {received}",
        stale.downloaded()
    );
    s.clear_log();
    let resumed = Download::resume(state.clone(), Default::default(), fast_opts()).unwrap();
    assert!(matches!(dl.wait().await, Err(mdm_engine::Error::Cancelled)));
    assert!(!mdm_engine::naming::is_settling(&file));
    eprintln!(
        "#1328: stopped {stopped:?} after Pause, connections closed {closed:?}, saved {:?}",
        asked.elapsed()
    );
    // The state the stopped download saved last (the resume's own first save, as it starts,
    // writes the same parts; its next comes seconds later).
    let last = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert!(
        last.downloaded() >= received,
        "{} of {received} saved",
        last.downloaded()
    );
    let out = resumed.wait().await.expect("the resume completes");
    assert_eq!((out.path.as_path(), out.size), (file.as_path(), SIZE));
    let data = std::fs::read(&out.path).unwrap();
    let mut want = vec![0; data.len()];
    content::fill(1328, 0, &mut want);
    assert!(data == want, "content mismatch");
    // The resume asked again only for each part's check of what was saved (`verify_overlap`):
    // from the state it was handed, it would have asked for everything since the flush.
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let again: Vec<u64> = s
        .log()
        .iter()
        .map(|e| on_disk(e.range.as_deref(), &last))
        .collect();
    assert!(
        again
            .iter()
            .all(|n| *n <= Options::default().verify_overlap),
        "bytes saved asked again, by request: {again:?}"
    );
}

/// #1328: a resume's first part is asked for as soon as the original address has led it to
/// today's target, never after a flush of the part file: a signed link asked again changes only
/// the address in the state, which needs no flush, and that write goes beside the connections.
/// Before, the state was written, the part file flushed with it, before any connection: on a busy
/// disk that took seconds (here 5 s).
#[tokio::test]
async fn a_resume_asks_for_its_first_part_at_once() {
    let s = server("rate=1M").await;
    let target = s.url("/gen/8M/r.bin?seed=1329");
    let (_dir, state) = paused(&s, &format!("{}&ttl_ms=600000", redirect_path(&target))).await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    s.clear_log();
    let opts = Options {
        slow_disk: Some(mdm_engine::slowdisk::SlowDisk::slow_every_flush(
            std::time::Duration::from_secs(5),
        )),
        ..fast_opts()
    };
    let asked = std::time::Instant::now();
    let dl = Download::resume(state, Default::default(), opts).unwrap();
    while dl.snapshot().downloaded <= saved.downloaded() {
        assert!(
            asked.elapsed() < PROMPT,
            "no byte {:?} after Resume",
            asked.elapsed()
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    eprintln!("#1328: first bytes {:?} after Resume", asked.elapsed());
    dl.cancel();
    let _ = dl.wait().await;
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    // It went the way a signed link's resume goes: the original address asked again first (a new
    // link, so a new address to save), then the parts.
    assert!(
        s.log()
            .iter()
            .any(|e| e.range.as_deref() == Some("bytes=0-0") && e.query.is_some()),
        "the original address wasn't asked again"
    );
}

/// #372: a server that refuses a browser's User-Agent with 403 (seen on a public
/// PDF) is asked once more with MDM's own, and the download goes on.
#[tokio::test]
async fn a_refused_browser_agent_is_asked_again_as_mdm() {
    let s = server("rate=20M&refuse_agent=Chrome").await;
    let browser = "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 Chrome/156.0 Safari/537.36";
    let dir = tempfile::tempdir().unwrap();
    // Without the fallback, the 403 is the end of it.
    let refused = Download::start(
        Request {
            url: s.url("/gen/2M/a.bin?seed=372").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        },
        Options {
            user_agent: browser.to_owned(),
            automatic_agent: false,
            ..fast_opts()
        },
    )
    .wait()
    .await;
    assert!(
        matches!(refused, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 403),
        "{refused:?}"
    );
    // With it, the same download succeeds under MDM's agent, every connection.
    let out = Download::start(
        Request {
            url: s.url("/gen/2M/a.bin?seed=372").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        },
        Options {
            user_agent: browser.to_owned(),
            automatic_agent: false,
            agent_fallback: Some("MDM-test".to_owned()),
            ..fast_opts()
        },
    )
    .wait()
    .await
    .expect("download succeeds after the fallback");
    assert_eq!(out.size, 2 << 20);
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    assert!(
        log.iter().any(|e| e.outcome.contains("refuse_agent")),
        "{log:?}"
    );
    assert!(
        log.iter()
            .filter(|e| e.status == 200 || e.status == 206)
            .all(|e| e.user_agent.as_deref() == Some("MDM-test")),
        "{log:?}"
    );
}

/// A download handed over by the browser: `link` with a session cookie and the page as Referer,
/// and where the browser's own download of it ended (`browser_final`).
async fn handed_over(
    link: String,
    browser_final: Option<&str>,
    dir: &std::path::Path,
) -> Result<mdm_engine::Outcome, mdm_engine::Error> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::COOKIE, "sid=1".parse().unwrap());
    headers.insert(
        reqwest::header::REFERER,
        "http://127.0.0.1/program/".parse().unwrap(),
    );
    Download::start(
        Request {
            url: link.parse().unwrap(),
            headers,
            dest: Destination::Dir(dir.to_owned()),
        },
        Options {
            browser_final: browser_final.map(|u| u.parse().unwrap()),
            ..fast_opts()
        },
    )
    .wait()
    .await
}

/// #630: a site that refuses MDM the link (FileHippo's 412) while the browser's own download of
/// it ended on another host (its CDN): the download goes on from there, without the link's
/// cookie (another host) but with the page as Referer.
#[tokio::test]
async fn a_refused_link_goes_on_where_the_browser_download_ended() {
    let s = server("rate=20M").await;
    let port = s.addr().port();
    let link = s.url("/gen/2M/fh.bin?seed=630&refuse=412");
    let cdn = format!("http://localhost:{port}/gen/2M/fh.bin?seed=630");
    let dir = tempfile::tempdir().unwrap();
    // Without the browser's address, the 412 is the end of it (what 0.5.2 did).
    let refused = handed_over(link.clone(), None, dir.path()).await;
    assert!(
        matches!(refused, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 412),
        "{refused:?}"
    );
    let out = handed_over(link, Some(&cdn), dir.path())
        .await
        .expect("the download goes on where the browser's ended");
    let mut want = vec![0; 2 << 20];
    content::fill(630, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    assert_eq!(out.path.file_name().unwrap(), "fh.bin");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    let refused = |browser_like: bool| {
        log.iter()
            .filter(|e| e.outcome == "fault:refuse" && e.sec_fetch_mode.is_some() == browser_like)
            .count()
    };
    assert_eq!(
        refused(false),
        2,
        "the link was asked once per download: {log:?}"
    );
    // Without the browser's address, it was asked once more the way a browser connects (#668),
    // refused too; with it, the browser's address got the file first.
    let once_more = if cfg!(feature = "browser-connection") {
        1
    } else {
        0
    };
    assert_eq!(refused(true), once_more, "{log:?}");
    let served: Vec<_> = log
        .iter()
        .filter(|e| e.status == 200 || e.status == 206)
        .collect();
    assert!(!served.is_empty());
    for e in served {
        assert!(
            e.host
                .as_deref()
                .is_some_and(|h| h.starts_with("localhost")),
            "{e:?}"
        );
        assert_eq!(e.cookie, None, "the link's cookie reached another host");
        assert_eq!(e.referer.as_deref(), Some("http://127.0.0.1/program/"));
    }
}

/// #630: a one-time link the browser already spent (410) is followed on the same site, where
/// the session's cookie still goes; when the browser's address is refused too, the link's own
/// refusal is the one told.
#[tokio::test]
async fn a_spent_link_goes_on_where_the_browser_download_ended() {
    let s = server("rate=20M").await;
    let link = s.url("/gen/1M/once.bin?seed=631&once=1");
    // The browser's own download used it up.
    let spent = reqwest::get(&link).await.unwrap();
    assert_eq!(spent.status(), 200);
    drop(spent.bytes().await);
    let dir = tempfile::tempdir().unwrap();
    let final_url = s.url("/gen/1M/once.bin?seed=631&require_cookie=sid=1");
    let out = handed_over(link.clone(), Some(&final_url), dir.path())
        .await
        .expect("the download goes on where the browser's ended");
    let mut want = vec![0; 1 << 20];
    content::fill(631, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    // Both refused: the link's 410 is told, not the other address's 403.
    let gone = s.url("/gen/1M/once.bin?seed=631&refuse=403");
    let refused = handed_over(link, Some(&gone), dir.path()).await;
    assert!(
        matches!(refused, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 410),
        "{refused:?}"
    );
}

/// #2358: a one-time link that only redirects to its file (an ebook site's `/dl/`), spent by the
/// browser's own download, answers a status of its own (517) and a page. The download goes on
/// where the browser's ended; so does the file's information window's look, which names it by
/// the file's own answer (not "redirection.pdf", the address's) and keeps that answer for the
/// download: the link is never asked by the download, and the file once by MDM. Without the
/// browser's address, the 517 is the end of it (what 0.5.2 did).
#[tokio::test]
async fn a_spent_one_time_redirect_goes_on_where_the_browser_download_ended() {
    let s = server("").await;
    let file = |seed: u64| {
        s.url(&format!(
            "/gen/1M/redirection?seed={seed}&cd=Book%20{seed}.pdf&type=application%2Fpdf"
        ))
    };
    let link = |seed: u64| {
        let to: String = url::form_urlencoded::byte_serialize(file(seed).as_bytes()).collect();
        s.url(&format!("/dl/tok{seed}?spent=517&to={to}"))
    };
    // The browser's own download spends each link (and reads its file).
    let spend = |seed: u64| {
        let link = link(seed);
        async move {
            let got = reqwest::get(&link).await.unwrap();
            assert_eq!(got.status(), 200);
            drop(got.bytes().await);
        }
    };
    let check = |path: &std::path::Path, seed: u64, name: &str| {
        let mut want = vec![0; 1 << 20];
        content::fill(seed, 0, &mut want);
        assert!(std::fs::read(path).unwrap() == want, "content mismatch");
        assert_eq!(path.file_name().unwrap(), name);
    };
    let dir = tempfile::tempdir().unwrap();
    // The download alone (the browser named the file: no look).
    spend(2358).await;
    let refused = handed_over(link(2358), None, dir.path()).await;
    assert!(
        matches!(refused, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 517),
        "{refused:?}"
    );
    let out = handed_over(link(2358), Some(&file(2358)), dir.path())
        .await
        .expect("the download goes on where the browser's ended");
    check(&out.path, 2358, "Book 2358.pdf");
    // The look first (Download File Info, the browser's name only the address's).
    spend(2359).await;
    let at: url::Url = link(2359).parse().unwrap();
    let alone = mdm_engine::probe_kept(at.clone(), Default::default(), &fast_opts()).await;
    assert!(
        matches!(alone, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 517),
        "{alone:?}"
    );
    let opts = Options {
        browser_final: Some(file(2359).parse().unwrap()),
        max_connections: 1,
        ..fast_opts()
    };
    let (info, kept) = mdm_engine::probe_kept(at.clone(), Default::default(), &opts)
        .await
        .expect("looked at where the browser's download ended");
    assert_eq!(
        (info.file_name.as_str(), info.size),
        ("Book 2359.pdf", Some(1 << 20))
    );
    assert!(kept.is_some(), "its answer is kept for the download");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let asked = |path: &str, seed: &str| {
        s.log()
            .iter()
            .filter(|e| e.path == path && e.query.as_deref().is_some_and(|q| q.contains(seed)))
            .count()
    };
    let before = (
        asked("/dl/tok2359", ""),
        asked("/gen/1M/redirection", "seed=2359"),
    );
    let req = Request {
        url: at,
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start_with(req, opts, kept)
        .wait()
        .await
        .expect("the download reads the look's answer");
    check(&out.path, 2359, "Book 2359.pdf");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    // The browser's and the look's; the download asked neither again.
    assert_eq!(before, (3, 2), "{:?}", s.log());
    assert_eq!(
        (
            asked("/dl/tok2359", ""),
            asked("/gen/1M/redirection", "seed=2359")
        ),
        before,
        "{:?}",
        s.log()
    );
}

/// #2614 (Moddb): the link the browser handed over is a mirror address behind a bot check that
/// no connection of MDM's passes (the lab's `js_challenge`, which wants its script run), while
/// the browser's own download of it ended on the file's server (a CDN without the check). The
/// download goes on there, and so does the look (Download File Info) — as it does for a link
/// refused with a status (#630). Without the browser's address, the bot check is the end of it
/// (what 0.5.2 did).
#[tokio::test]
async fn a_link_behind_a_bot_check_goes_on_where_the_browser_download_ended() {
    let s = server("rate=20M").await;
    let port = s.addr().port();
    let link = s.url("/gen/2M/mod.zip?seed=2614&js_challenge=600000");
    let cdn = format!("http://localhost:{port}/gen/2M/mod.zip?seed=2614");
    let dir = tempfile::tempdir().unwrap();
    let refused = handed_over(link.clone(), None, dir.path()).await;
    assert!(
        matches!(refused, Err(mdm_engine::Error::BotCheck)),
        "{refused:?}"
    );
    let out = handed_over(link.clone(), Some(&cdn), dir.path())
        .await
        .expect("the download goes on where the browser's ended");
    let mut want = vec![0; 2 << 20];
    content::fill(2614, 0, &mut want);
    assert!(
        std::fs::read(&out.path).unwrap() == want,
        "content mismatch"
    );
    assert_eq!(out.path.file_name().unwrap(), "mod.zip");
    // The look, as Link grabber's and the information window's.
    let at: url::Url = link.parse().unwrap();
    let alone = mdm_engine::probe_kept(at.clone(), Default::default(), &fast_opts()).await;
    assert!(
        matches!(alone, Err(mdm_engine::Error::BotCheck)),
        "{alone:?}"
    );
    let opts = Options {
        browser_final: Some(cdn.parse().unwrap()),
        ..fast_opts()
    };
    let (info, _) = mdm_engine::probe_kept(at, Default::default(), &opts)
        .await
        .expect("looked at where the browser's download ended");
    assert_eq!(
        (info.file_name.as_str(), info.size),
        ("mod.zip", Some(2 << 20))
    );
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    // The mirror address never gave a byte; every byte came from the CDN's host, without the
    // link's cookie (another host) and with the page as Referer.
    assert!(
        log.iter()
            .filter(|e| e
                .host
                .as_deref()
                .is_some_and(|h| h.starts_with("127.0.0.1")))
            .all(|e| e.outcome == "fault:js_challenge"),
        "{log:?}"
    );
    let served: Vec<_> = log
        .iter()
        .filter(|e| e.status == 200 || e.status == 206)
        .collect();
    assert!(!served.is_empty());
    for e in served {
        assert!(
            e.host
                .as_deref()
                .is_some_and(|h| h.starts_with("localhost")),
            "{e:?}"
        );
        assert_eq!(e.cookie, None, "the link's cookie reached another host");
    }
}

/// The span a ranged request asked for (`bytes=a-b`), in bytes.
fn asked_len(range: &str) -> Option<u64> {
    let (a, b) = range.strip_prefix("bytes=")?.split_once('-')?;
    Some(b.parse::<u64>().ok()? - a.parse::<u64>().ok()? + 1)
}

/// #769: a server that slows long answers down (YouTube's media servers, yt-dlp's
/// `http_chunk_size`): under `request_cap` every request, the first one too, asks for at most
/// that many bytes, one after another on each connection, and the file comes whole.
#[tokio::test]
async fn requests_stay_within_the_cap() {
    let s = server("rate=8M").await;
    const CAP: u64 = 256 * 1024;
    let opts = Options {
        request_cap: Some(CAP),
        max_connections: 4,
        ..fast_opts()
    };
    let (log, size) = fetch(&s, "/gen/3M/capped.bin?seed=769", 769, opts).await;
    assert_eq!(size, 3 << 20);
    let file: Vec<&LogEntry> = log.iter().filter(|e| e.path.starts_with("/gen/")).collect();
    assert!(
        file.iter().all(|e| e.status == 206),
        "every answer is a range"
    );
    let spans: Vec<u64> = file
        .iter()
        .map(|e| e.range.as_deref().and_then(asked_len).expect("a range"))
        .collect();
    assert!(
        spans.iter().all(|n| *n <= CAP),
        "a request over the cap: {spans:?}"
    );
    // 3 MB in pieces of 256 KB at most: twelve requests or more, kept alive on few connections.
    assert!(spans.len() >= 12, "{} requests", spans.len());
    assert!(
        file.iter().any(|e| e.conn_req > 1),
        "the next piece goes on the same connection"
    );
    assert!(max_concurrent(&log) >= 2, "connections ran in parallel");
}

/// #769: a capped download stopped half-way resumes with capped requests and comes whole.
#[tokio::test]
async fn a_capped_download_resumes_within_the_cap() {
    let s = server("rate=2M").await;
    const CAP: u64 = 128 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("capped-resume.bin");
    let opts = Options {
        request_cap: Some(CAP),
        max_connections: 3,
        save_interval: std::time::Duration::from_millis(100),
        ..fast_opts()
    };
    let req = Request {
        url: s.url("/gen/2M/r.bin?seed=770").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::File(dest.clone()),
    };
    let dl = Download::start(req, opts.clone());
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if dl.snapshot().downloaded > 600 * 1024 {
            break;
        }
    }
    dl.cancel();
    let _ = dl.wait().await;
    let state = mdm_engine::state::state_path(&dest);
    assert!(state.exists(), "the resume state is kept");
    s.clear_log();
    let out = Download::resume(state, Default::default(), opts)
        .expect("resumes")
        .wait()
        .await
        .expect("completes");
    let data = std::fs::read(&out.path).unwrap();
    let mut want = vec![0; data.len()];
    content::fill(770, 0, &mut want);
    assert!(data.len() == 2 << 20 && data == want, "content mismatch");
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let spans: Vec<u64> = s
        .log()
        .iter()
        .filter(|e| e.path.starts_with("/gen/"))
        .filter_map(|e| e.range.as_deref().and_then(asked_len))
        .collect();
    assert!(
        !spans.is_empty() && spans.iter().all(|n| *n <= CAP),
        "{spans:?}"
    );
}

/// Download `path` from `s` into a fresh folder the engine names it in; its name and its bytes
/// (the generated file `seed`, with `head` over its first bytes).
async fn named_download(
    s: &LabServer,
    path: &str,
    seed: u64,
    head: &[u8],
    opts: Options,
) -> String {
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s.url(path).parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let out = Download::start(req, opts)
        .wait()
        .await
        .expect("download succeeds");
    let data = std::fs::read(&out.path).unwrap();
    let mut want = vec![0; data.len()];
    content::fill_with_head(seed, 0, &mut want, head);
    assert!(data == want, "{path}: content mismatch");
    assert_eq!(data.len() as u64, 1 << 20, "{path}");
    out.path.file_name().unwrap().to_string_lossy().into_owned()
}

/// #695, #800: a video a server's program sends (`/stream.php?id=…` as video/mp4) is named by
/// its type, its `file=` value, its bytes and the page's title, never the script's extension;
/// the server's own name still wins; segmented as any download.
#[tokio::test]
async fn a_scripts_video_is_named_by_what_it_is() {
    let s = server("").await;
    let titled = || Options {
        page_title: Some("Lecture: one".into()),
        ..fast_opts()
    };
    let mp4 = content::media_head("mp4").unwrap();
    // Its type: video/mp4.
    assert_eq!(
        named_download(&s, "/stream.php?id=7", 0, &[], fast_opts()).await,
        "stream.mp4"
    );
    // Its `file=` value, before the page's title.
    assert_eq!(
        named_download(&s, "/stream.php?file=clip.mp4&token=x", 0, &[], titled()).await,
        "clip.mp4"
    );
    // The page's title for a name that means nothing.
    assert_eq!(
        named_download(&s, "/remote_control.php?id=9&seed=4", 4, &[], titled()).await,
        "Lecture one.mp4"
    );
    // No type said (none, or octet-stream): its first bytes say it, and are saved as sent.
    assert_eq!(
        named_download(
            &s,
            "/remote_control.php?id=9&type=none&magic=mp4&seed=5",
            5,
            mp4,
            titled()
        )
        .await,
        "Lecture one.mp4"
    );
    assert_eq!(
        named_download(
            &s,
            "/stream.php?id=3&type=application/octet-stream&magic=webm&seed=6",
            6,
            content::media_head("webm").unwrap(),
            fast_opts()
        )
        .await,
        "stream.webm"
    );
    // Nothing says what it is: the script's name stays (nothing is guessed).
    assert_eq!(
        named_download(&s, "/stream.php?id=3&type=none&seed=8", 8, &[], fast_opts()).await,
        "stream.php"
    );
    // The server's own name (Content-Disposition) wins over all of it.
    assert_eq!(
        named_download(
            &s,
            "/stream.php?file=clip.mp4&inline=0&cd=Lecture%201.webm",
            0,
            &[],
            titled()
        )
        .await,
        "Lecture 1.webm"
    );
    // Download File Info's look-up gives the same name, its bytes kept for the download.
    let opts = titled();
    let url: url::Url = s
        .url("/remote_control.php?id=9&type=none&magic=mp4&seed=5")
        .parse()
        .unwrap();
    let (info, kept) = mdm_engine::probe_kept(url.clone(), Default::default(), &opts)
        .await
        .unwrap();
    assert_eq!(info.file_name, "Lecture one.mp4");
    let dir = tempfile::tempdir().unwrap();
    let out = Download::start_with(
        Request {
            url,
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        },
        opts,
        kept,
    )
    .wait()
    .await
    .expect("download succeeds");
    let data = std::fs::read(&out.path).unwrap();
    let mut want = vec![0; data.len()];
    content::fill_with_head(5, 0, &mut want, mp4);
    assert!(data == want, "the kept answer's first bytes are the file's");
    assert_eq!(out.path.file_name().unwrap(), "Lecture one.mp4");
}

/// #1427: a link whose first address only redirects (302) to the file, and whose name is only in
/// the file's own answer: the download and Download File Info's look name it from that answer,
/// as Chrome and Firefox do, through a relative `Location` and two redirects too. A plain
/// `filename` percent-encoded (`My%20Report.pdf`) is decoded as both browsers decode it, and so
/// is one in RFC 2047's encoded words.
#[tokio::test]
async fn a_name_only_the_redirected_answer_gives_is_the_files() {
    let s = server("").await;
    let enc = |u: &str| url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>();
    // The file, answering with this Content-Disposition, at an address that names nothing.
    let file = |cd: &str| format!("gen/64K/download?seed=7&cdraw={}", enc(cd));
    let both = "attachment; filename=\"fallback.bin\"; \
                filename*=UTF-8''My%20Report%20%E2%80%93%20v2.pdf";
    let cases = [
        // Both names: filename* wins, decoded (RFC 8187).
        (
            format!("/redirect?to={}", enc(&s.url(&format!("/{}", file(both))))),
            "My Report – v2.pdf",
        ),
        // Only filename*.
        (
            format!(
                "/redirect?to={}",
                enc(&s.url(&format!(
                    "/{}",
                    file("attachment; filename*=UTF-8''My%20Report%20%E2%80%93%20v2.pdf")
                )))
            ),
            "My Report – v2.pdf",
        ),
        // Only a plain filename, percent-encoded: decoded, as Chrome and Firefox do.
        (
            format!(
                "/redirect?to={}",
                enc(&s.url(&format!(
                    "/{}",
                    file("attachment; filename=\"My%20Report.pdf\"")
                )))
            ),
            "My Report.pdf",
        ),
        // The same unquoted.
        (
            format!(
                "/redirect?to={}",
                enc(&s.url(&format!(
                    "/{}",
                    file("attachment; filename=My%20Report%20v3.pdf")
                )))
            ),
            "My Report v3.pdf",
        ),
        // A plain filename in RFC 2047's encoded words (both browsers read them).
        (
            format!(
                "/redirect?to={}",
                enc(&s.url(&format!(
                    "/{}",
                    file("attachment; filename=\"=?UTF-8?Q?My_Report_=E2=80=93_v6.pdf?=\"")
                )))
            ),
            "My Report – v6.pdf",
        ),
        // A relative Location (`gen/…`, from `/redirect`).
        (
            format!("/redirect?to={}", enc(&file(both))),
            "My Report – v2.pdf",
        ),
        // Two redirects.
        (
            format!(
                "/redirect?to={}",
                enc(&format!(
                    "/redirect?to={}",
                    enc(&format!("/{}", file(both)))
                ))
            ),
            "My Report – v2.pdf",
        ),
    ];
    for (path, want) in cases {
        let url: url::Url = s.url(&path).parse().unwrap();
        // Download File Info's look.
        let info = mdm_engine::probe(url.clone(), Default::default(), &fast_opts())
            .await
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(info.file_name, want, "the look at {path}");
        assert!(
            info.final_url.path().starts_with("/gen/"),
            "{path}: ended at {}",
            info.final_url
        );
        // The download the engine names (Add URL without its dialog, the command line).
        let dir = tempfile::tempdir().unwrap();
        let req = Request {
            url,
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        };
        let out = Download::start(req, fast_opts())
            .wait()
            .await
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(
            out.path.file_name().unwrap(),
            want,
            "the download of {path}"
        );
        assert_eq!(out.size, 64 << 10);
    }
}

/// A lab server on 127.0.0.1 and on ::1 at one port, so that a host name can have an address of
/// each IP family (#1660).
async fn on_both_families(faults: &str) -> LabServer {
    LabServer::start(Config {
        both_families: true,
        faults: Faults::parse(faults).unwrap(),
        ..Config::default()
    })
    .await
    .expect("a lab server on 127.0.0.1 and ::1 (this machine needs an IPv6 loopback address)")
}

/// The address of `path` on `s` under the name `host`, and the options that give `host` the
/// addresses `ips`, in that order (the first one is connected to first).
fn at_host(s: &LabServer, host: &str, ips: &[&str], path: &str) -> (url::Url, Options) {
    let url = format!("http://{host}:{}{path}", s.addr().port());
    let opts = Options {
        hosts: vec![(
            host.to_owned(),
            ips.iter().map(|ip| ip.parse().unwrap()).collect(),
        )],
        ..fast_opts()
    };
    (url.parse().unwrap(), opts)
}

/// How `dl` ended, what its log said, and the server's log once every request ended.
async fn ended(
    dl: Download,
    s: &LabServer,
) -> (
    Result<mdm_engine::Outcome, mdm_engine::Error>,
    Vec<String>,
    Vec<LogEntry>,
) {
    use mdm_engine::download::State;
    let events = loop {
        let v = dl.snapshot();
        if matches!(v.state, State::Done | State::Failed | State::Cancelled) {
            break v.events;
        }
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    };
    let out = dl.wait().await;
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    (out, events.into_iter().map(|e| e.text).collect(), s.log())
}

/// A download of 2 MB from `s` asked at `host`, whose addresses are `ips` ([`at_host`],
/// [`ended`]); the server's log is of this download only.
async fn get_at_host(
    s: &LabServer,
    host: &str,
    ips: &[&str],
) -> (
    Result<mdm_engine::Outcome, mdm_engine::Error>,
    Vec<String>,
    Vec<LogEntry>,
) {
    s.clear_log();
    let dir = tempfile::tempdir().unwrap();
    let (url, opts) = at_host(s, host, ips, "/gen/2M/a.bin?seed=1660");
    let req = Request {
        url,
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    ended(Download::start(req, opts), s).await
}

/// #1660: a link signed for the IPv4 address that loaded its page is refused with 403 over IPv6.
/// It is asked once more over IPv4 and downloads so, and the log says it. The choice is that
/// download's: the host's next download starts as any does, and finds out for itself.
#[tokio::test]
async fn a_link_refused_over_ipv6_downloads_over_ipv4() {
    let s = on_both_families("rate=20M&refuse_family=6").await;
    let host = "signed-for-v4.mdm.test";
    let said = format!("{host} refused over IPv6, downloading over IPv4");
    for _ in 0..2 {
        let (out, events, log) = get_at_host(&s, host, &["::1", "127.0.0.1"]).await;
        assert_eq!(out.expect("downloads over IPv4").size, 2 << 20, "{log:?}");
        assert!(log[0].peer.is_ipv6() && log[0].status == 403, "{log:?}");
        assert!(log[1..].iter().all(|e| e.peer.is_ipv4()), "{log:?}");
        assert_eq!(log.iter().filter(|e| e.status == 403).count(), 1, "{log:?}");
        assert!(events.contains(&said), "{events:?}");
    }
}

/// #1660, the other way round: a link signed for an IPv6 address, refused over IPv4.
#[tokio::test]
async fn a_link_refused_over_ipv4_downloads_over_ipv6() {
    let s = on_both_families("rate=20M&refuse_family=4").await;
    let host = "signed-for-v6.mdm.test";
    let (out, events, log) = get_at_host(&s, host, &["127.0.0.1", "::1"]).await;
    assert_eq!(out.expect("downloads over IPv6").size, 2 << 20, "{log:?}");
    assert!(log[0].peer.is_ipv4() && log[0].status == 403, "{log:?}");
    assert!(log[1..].iter().all(|e| e.peer.is_ipv6()), "{log:?}");
    let said = format!("{host} refused over IPv4, downloading over IPv6");
    assert!(events.contains(&said), "{events:?}");
}

/// #2591: an iCloud share's download address answers 401 to an address it wasn't made for (its
/// token bound to the address that asked for it), no login involved. Sent without a login, the
/// 401 is asked once over the other family, as a signed link's 403 is (#1660), and downloads.
#[tokio::test]
async fn a_401_without_a_login_is_asked_over_the_other_family() {
    let s = on_both_families("rate=20M&refuse_family=6&refuse_family_status=401").await;
    let host = "bound-to-v4.mdm.test";
    let (out, events, log) = get_at_host(&s, host, &["::1", "127.0.0.1"]).await;
    assert_eq!(out.expect("downloads over IPv4").size, 2 << 20, "{log:?}");
    assert!(log[0].peer.is_ipv6() && log[0].status == 401, "{log:?}");
    assert!(log[1..].iter().all(|e| e.peer.is_ipv4()), "{log:?}");
    assert_eq!(log.iter().filter(|e| e.status == 401).count(), 1, "{log:?}");
    let said = format!("{host} refused over IPv6, downloading over IPv4");
    assert!(events.contains(&said), "{events:?}");
}

/// #2591: a 401 to a request that sent a login is the login's answer (wrong, or wanted
/// elsewhere): it is never asked over the other family, and the download ends with it, so the
/// login prompt comes as before.
#[tokio::test]
async fn a_401_to_a_login_is_never_asked_over_the_other_family() {
    use reqwest::header::{AUTHORIZATION, HeaderValue};
    let s = on_both_families("rate=20M&refuse_family=6&refuse_family_status=401").await;
    let host = "wants-a-login.mdm.test";
    let dir = tempfile::tempdir().unwrap();
    let (url, opts) = at_host(&s, host, &["::1", "127.0.0.1"], "/gen/2M/a.bin?seed=2591");
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_static("Basic dXNlcjpwYXNz"),
    );
    let req = Request {
        url,
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    s.clear_log();
    let (out, events, log) = ended(Download::start(req, opts), &s).await;
    assert!(
        matches!(out, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 401),
        "{out:?}"
    );
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].peer.is_ipv6(), "{log:?}");
    assert!(
        !events.iter().any(|e| e.contains("refused over")),
        "{events:?}"
    );
}

/// #1660: a 403 that both families get is the link's own (expired, forbidden). Each family is
/// asked once, the 403 is the download's error, and the host is kept to neither: its next
/// download starts over the family it started with.
#[tokio::test]
async fn a_403_over_both_families_stands_and_keeps_the_host_to_neither() {
    let s = on_both_families("rate=20M&require_cookie=sid=1").await;
    let host = "forbidden.mdm.test";
    let (out, events, log) = get_at_host(&s, host, &["::1", "127.0.0.1"]).await;
    assert!(
        matches!(out, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 403),
        "{out:?}"
    );
    let peers: Vec<bool> = log.iter().map(|e| e.peer.is_ipv6()).collect();
    assert_eq!(peers, [true, false], "{log:?}");
    assert!(
        !events.iter().any(|e| e.contains("refused over")),
        "{events:?}"
    );

    s.set_faults(Faults::parse("rate=20M").unwrap());
    let (out, _, log) = get_at_host(&s, host, &["::1", "127.0.0.1"]).await;
    assert_eq!(out.expect("downloads").size, 2 << 20, "{log:?}");
    assert!(log.iter().all(|e| e.peer.is_ipv6()), "{log:?}");
}

/// #1660: a host with addresses of one family only has no other one to ask: its 403 is asked
/// once. Nor are other refusals asked again over the other family (404 here).
#[tokio::test]
async fn only_a_403_of_a_host_with_both_families_is_asked_over_the_other() {
    let s = on_both_families("rate=20M&refuse_family=4").await;
    let (out, _, log) = get_at_host(&s, "v4-only.mdm.test", &["127.0.0.1"]).await;
    assert!(
        matches!(out, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 403),
        "{out:?}"
    );
    assert_eq!(log.len(), 1, "{log:?}");

    s.set_faults(Faults::parse("refuse=404").unwrap());
    let (out, _, log) = get_at_host(&s, "gone.mdm.test", &["127.0.0.1", "::1"]).await;
    assert!(
        matches!(out, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 404),
        "{out:?}"
    );
    assert_eq!(log.len(), 1, "{log:?}");
}

/// #1660: the other family is asked once. A host whose other address doesn't answer (nothing
/// listens on ::1 here) isn't tried again as after a temporary failure: the 403 stands at once.
#[tokio::test]
async fn the_other_family_is_asked_once_without_retries() {
    let s = server("rate=20M&refuse_family=4").await;
    let started = std::time::Instant::now();
    let (out, events, log) = get_at_host(&s, "half-down.mdm.test", &["127.0.0.1", "::1"]).await;
    assert!(
        matches!(out, Err(mdm_engine::Error::Status(s)) if s.as_u16() == 403),
        "{out:?}"
    );
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(!events.iter().any(|e| e.contains("retrying")), "{events:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// #1660: the family is the choice of the download that met the 403, never the host's for
/// every download. While a download whose link works over IPv6 only runs, another one of the
/// same host switches to IPv4: the first one's new connections (it loses its own again and
/// again here) still go over IPv6, and none of them meets a 403. The first one's byte at 2 MiB
/// (past the second one's end) is held back until the second one has ended: on a slow machine
/// the first one could otherwise end first, and its new connections after the switch go
/// untested.
#[tokio::test]
async fn one_downloads_family_never_changes_another_download_of_the_host() {
    let s = on_both_families("stall_at=2M").await;
    let (host, ips) = ("two-links.mdm.test", ["::1", "127.0.0.1"]);
    let dir = tempfile::tempdir().unwrap();
    let start = |path: &str| {
        let (url, opts) = at_host(&s, host, &ips, path);
        let req = Request {
            url,
            headers: Default::default(),
            dest: Destination::Dir(dir.path().to_owned()),
        };
        Download::start(req, opts)
    };
    let over_v6 = start("/gen/4M/v6.bin?seed=1&refuse_family=4&rate=2M&drop_after=131072");
    let deadline = std::time::Instant::now() + SETTLE;
    while over_v6.snapshot().downloaded < 256 << 10 {
        assert!(std::time::Instant::now() < deadline, "never started");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let over_v4 = start("/gen/1M/v4.bin?seed=2&refuse_family=6");
    assert_eq!(over_v4.wait().await.expect("over IPv4").size, 1 << 20);
    let still = over_v6.snapshot();
    assert!(
        still.downloaded < 4 << 20,
        "the first one was still running"
    );
    s.set_faults(Faults::default());
    assert_eq!(over_v6.wait().await.expect("over IPv6").size, 4 << 20);
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    let of =
        |name: &str| -> Vec<&LogEntry> { log.iter().filter(|e| e.path.contains(name)).collect() };
    let (v6, v4) = (of("v6.bin"), of("v4.bin"));
    assert!(v6.len() > 8, "it reconnected: {}", v6.len());
    assert!(
        v6.iter().all(|e| e.peer.is_ipv6() && e.status != 403),
        "{v6:?}"
    );
    assert!(v4[0].peer.is_ipv6() && v4[0].status == 403, "{v4:?}");
    assert!(
        v4[1..].iter().all(|e| e.peer.is_ipv4() && e.status != 403),
        "{v4:?}"
    );
}

/// #1660 with #372: a site that refuses the browser's User-Agent and one IP family at once is
/// asked as MDM over the other family too, and downloads.
#[tokio::test]
async fn a_refused_agent_and_a_refused_family_are_both_got_past() {
    let s = on_both_families("rate=20M&refuse_agent=Chrome&refuse_family=6").await;
    let host = "refuses-both.mdm.test";
    let (url, opts) = at_host(&s, host, &["::1", "127.0.0.1"], "/gen/2M/a.bin?seed=1660");
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url,
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let opts = Options {
        user_agent: "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 Chrome/156.0".to_owned(),
        automatic_agent: false,
        agent_fallback: Some("MDM-test".to_owned()),
        ..opts
    };
    let (out, events, log) = ended(Download::start(req, opts), &s).await;
    assert_eq!(out.expect("downloads").size, 2 << 20, "{log:?}");
    let refusals: Vec<(&str, bool)> = log
        .iter()
        .take_while(|e| e.status == 403)
        .map(|e| (e.outcome.as_str(), e.peer.is_ipv6()))
        .collect();
    assert_eq!(
        refusals,
        [
            ("fault:refuse_agent", true),
            ("fault:refuse_agent", false),
            ("fault:refuse_family", true),
        ],
        "{log:?}"
    );
    assert!(
        log[3..].iter().all(|e| e.peer.is_ipv4() && e.status != 403),
        "{log:?}"
    );
    let said = format!("{host} refused over IPv6, downloading over IPv4");
    assert!(events.contains(&said), "{events:?}");
}

/// #1660: the file's information window looks at the link first (`probe_kept`), and its look
/// is refused the same way: it asks the other family too, and the download that goes on from
/// its answer says so in its log and stays on that family.
#[tokio::test]
async fn the_look_at_a_link_asks_the_other_family_and_the_download_says_so() {
    let s = on_both_families("rate=20M&refuse_family=6").await;
    let host = "looked-at.mdm.test";
    let (url, opts) = at_host(&s, host, &["::1", "127.0.0.1"], "/gen/2M/a.bin?seed=1660");
    let (info, kept) = mdm_engine::probe_kept(url.clone(), Default::default(), &opts)
        .await
        .expect("the look gets through over IPv4");
    assert_eq!(info.size, Some(2 << 20));
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url,
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let (out, events, log) = ended(Download::start_with(req, opts, kept), &s).await;
    assert_eq!(out.expect("downloads over IPv4").size, 2 << 20, "{log:?}");
    assert!(log[0].peer.is_ipv6() && log[0].status == 403, "{log:?}");
    assert!(log[1..].iter().all(|e| e.peer.is_ipv4()), "{log:?}");
    assert_eq!(log.iter().filter(|e| e.status == 403).count(), 1, "{log:?}");
    let said = format!("{host} refused over IPv6, downloading over IPv4");
    assert!(events.contains(&said), "{events:?}");
}

/// #1660: the family is saved with the download. Stopped and resumed (after a restart of MDM
/// too), it goes on over the family that worked, where the other one would refuse it as an
/// expired link.
#[tokio::test]
async fn a_resume_goes_on_over_the_family_that_worked() {
    let s = on_both_families("rate=20M&refuse_family=6&stall_at=4194304").await;
    let host = "resumed.mdm.test";
    let (url, opts) = at_host(&s, host, &["::1", "127.0.0.1"], "/gen/8M/r.bin?seed=1660");
    let opts = Options {
        save_interval: std::time::Duration::from_millis(100),
        ..opts
    };
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url,
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let dl = Download::start(req, opts.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let file = loop {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let snap = dl.snapshot();
        if let Some(f) = snap.file.filter(|_| snap.downloaded >= 1 << 20) {
            break f;
        }
        assert!(std::time::Instant::now() < deadline, "never started");
    };
    dl.cancel();
    assert!(matches!(dl.wait().await, Err(mdm_engine::Error::Cancelled)));
    s.set_faults(Faults::parse("rate=20M&refuse_family=6").unwrap());
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("the stopped download's requests end");
    let state = mdm_engine::state::state_path(&file);
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert_eq!(saved.ipv4, Some(true));

    // Another run (MDM restarted, or not): it knows the family from the state alone.
    s.clear_log();
    let dl = Download::resume(state, Default::default(), opts).unwrap();
    let (out, events, log) = ended(dl, &s).await;
    assert_eq!(out.expect("resumes over IPv4").size, 8 << 20, "{log:?}");
    assert!(
        !log.is_empty() && log.iter().all(|e| e.peer.is_ipv4()),
        "{log:?}"
    );
    assert!(log.iter().all(|e| e.status != 403), "{log:?}");
    let said = format!("Going on over IPv4: {host} refused the link over IPv6");
    assert!(events.contains(&said), "{events:?}");
}

/// #1705: a download started under a name still to be numbered (`Destination::Free`) that was
/// at that name already (killed before its caller kept the name) resumes its own state there.
/// Another address's state at the name is someone else's: the name is numbered past it.
#[tokio::test]
async fn a_name_to_be_numbered_resumes_the_downloads_own_state() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/kill.bin?seed=1705").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let dest = saved.dest.clone();
    s.set_faults(Faults::default());
    s.clear_log();
    let own = Request {
        url: saved.url.clone(),
        headers: Default::default(),
        dest: Destination::Free(dest.clone()),
    };
    let dl = Download::start_or_resume_own(state.clone(), own, fast_opts(), None);
    let out = dl.wait().await.expect("resumes");
    assert_eq!(out.path, dest);
    assert_eq!(std::fs::read(&dest).unwrap(), generated(1705, 8 << 20));
    assert!(!state.exists() && !dir.path().join("kill (1).bin").exists());
    tokio::time::timeout(SETTLE, s.settled())
        .await
        .expect("every request ends");
    let log = s.log();
    for e in &log {
        let again = on_disk(e.range.as_deref(), &saved);
        assert!(again <= fast_opts().verify_overlap, "{:?}", e.range);
    }

    s.set_faults(Faults::parse("rate=1M").unwrap());
    let (dir, state) = paused(&s, "/gen/8M/kill.bin?seed=1").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    s.set_faults(Faults::default());
    let other = Request {
        url: s.url("/gen/1M/kill.bin?seed=2").parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Free(saved.dest.clone()),
    };
    let dl = Download::start_or_resume_own(state.clone(), other, fast_opts(), None);
    let out = dl.wait().await.expect("downloads under the next name");
    assert_eq!(out.path, dir.path().join("kill (1).bin"));
    assert_eq!(std::fs::read(&out.path).unwrap(), generated(2, 1 << 20));
    let left = mdm_engine::state::ResumeState::load(&state).unwrap();
    assert_eq!(left, saved, "the other download's state is as it was");
}

/// A file served from `--files` through `garble` (#1661): downloaded on one connection with
/// `keep_state`, its last resume state handed back, and the download's server.
async fn garbled_download(
    data: &[u8],
    garble: u64,
) -> (
    LabServer,
    tempfile::TempDir,
    tempfile::TempDir,
    std::path::PathBuf,
    std::sync::Arc<mdm_engine::state::ResumeState>,
) {
    let served = tempfile::tempdir().unwrap();
    let file = served.path().join("a.zip");
    std::fs::write(&file, data).unwrap();
    // Dated an hour ago: a date within a second of the answer's isn't a validator (RFC 9110
    // §8.8.2.2), and the download would have none to ask `If-Range` with.
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(hour_ago)
        .unwrap();
    let s = LabServer::start(Config {
        files: Some(served.path().to_owned()),
        ..Config::default()
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let req = Request {
        url: s
            .url(&format!("/files/a.zip?garble={garble}"))
            .parse()
            .unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.path().to_owned()),
    };
    // One connection: the one answer that carries the garbled bytes is the one written. The lab
    // garbles only the first answer that carries the byte, and with more connections the first
    // one (the whole file, garbled) can be split off before it reads that far: the byte then
    // comes, right, from a later range, and the file is whole (seen now and then, in CI too).
    let opts = Options {
        keep_state: true,
        max_connections: 1,
        ..fast_opts()
    };
    let dl = Download::start(req, opts);
    let until = std::time::Instant::now() + SETTLE;
    let kept = loop {
        let v = dl.snapshot();
        if v.state == mdm_engine::download::State::Done {
            break v.kept.expect("its last state, handed back");
        }
        assert!(
            v.state != mdm_engine::download::State::Failed,
            "{:?}",
            v.error
        );
        assert!(
            std::time::Instant::now() < until,
            "no end: {:?}, {:?}, {:?}",
            v.state,
            v.connections,
            v.events
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    let path = dl.wait().await.unwrap().path;
    assert_eq!(kept.dest, path);
    assert!(
        !mdm_engine::state::state_path(&path).exists(),
        "its state file still goes"
    );
    (s, served, dir, path, kept)
}

/// #1661: an archive test found damage in a finished file: the file is a part file again with
/// only that range missing, and resuming it fetches only that range (and the overlap check's
/// bytes before it), from the same server and the same version (`If-Range` with the date it was
/// downloaded under); the file comes out whole.
#[tokio::test]
async fn a_finished_files_damaged_range_comes_again() {
    let mut data = vec![0; 2 << 20];
    content::fill(21, 0, &mut data);
    let at = 1_000_000;
    let (s, _served, _dir, path, kept) = garbled_download(&data, at).await;
    let got = std::fs::read(&path).unwrap();
    let differ: Vec<usize> = (0..data.len()).filter(|&i| got[i] != data[i]).collect();
    assert_eq!(
        differ,
        (1_000_000..1_000_064).collect::<Vec<_>>(),
        "garbled"
    );
    let bad = (at - 1000, at + 1000);
    let modified = std::fs::metadata(&path).unwrap().modified().ok();
    let missing = mdm_engine::repair::reopen(&kept, &[bad], modified).unwrap();
    assert_eq!(missing, 2000);
    let state = mdm_engine::state::state_path(&path);
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    s.clear_log();
    let out = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert_eq!(out.path, path);
    assert!(std::fs::read(&path).unwrap() == data, "whole again");
    assert!(!state.exists());
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    // Only the damaged range, from the overlap check's bytes before it, each under the date the
    // file was downloaded under.
    let overlap = mdm_engine::repair::OVERLAP;
    let log = s.log();
    assert!(!log.is_empty());
    let date = kept.validators.last_modified.clone();
    assert!(date.is_some(), "the server dates its files");
    for e in &log {
        assert_eq!(e.if_range, date, "{:?}", e.range);
        let range = e.range.as_deref().expect("a range, never the whole file");
        let (from, to) = range.trim_start_matches("bytes=").split_once('-').unwrap();
        let from: u64 = from.parse().unwrap();
        assert!(from >= bad.0 - overlap, "{range}");
        if let Ok(to) = to.parse::<u64>() {
            assert!(to < bad.1, "{range}");
        }
    }
}

/// #1661: the server's file changed since (another of the same size, dated later): its
/// `If-Range` no longer holds, the server sends the whole other file, and the resume fails, the
/// file on disk left as it was: never a file made of two versions. Without the date (a server
/// that sends none), the overlap check's bytes before the damaged range catch it the same way.
#[tokio::test]
async fn a_damaged_range_is_never_taken_from_another_version() {
    for dated in [true, false] {
        changed_on_the_server(dated).await;
    }
}

async fn changed_on_the_server(dated: bool) {
    let mut data = vec![0; 2 << 20];
    content::fill(22, 0, &mut data);
    let at = 1_500_000;
    let (s, served, _dir, path, kept) = garbled_download(&data, at).await;
    let got = std::fs::read(&path).unwrap();
    let mut kept = (*kept).clone();
    if !dated {
        kept.validators = Default::default();
    }
    mdm_engine::repair::reopen(&kept, &[(at, at + 64)], None).unwrap();
    let mut other = vec![0; 2 << 20];
    content::fill(23, 0, &mut other);
    let file = served.path().join("a.zip");
    std::fs::write(&file, &other).unwrap();
    // A day later: HTTP dates are to the second.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(86_400);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(later)
        .unwrap();
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    s.clear_log();
    let state = mdm_engine::state::state_path(&path);
    let r = Download::resume(state.clone(), Default::default(), fast_opts())
        .unwrap()
        .wait()
        .await;
    assert!(
        matches!(r, Err(mdm_engine::Error::FileChanged)),
        "{:?}",
        r.map(|o| o.path)
    );
    let part = mdm_engine::naming::part_path(&path);
    assert!(
        std::fs::read(&part).unwrap() == got,
        "nothing of the other file in it"
    );
    assert!(state.exists(), "kept, as any stopped download's");
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    if dated {
        // The server said so: the whole other file, not the range.
        assert!(
            s.log()
                .iter()
                .any(|e| e.if_range.is_some() && e.status == 200)
        );
    }
}

/// #1778: what a paused download's Properties change (its headers and User-Agent, a proxy, the
/// number of connections), as the app gives them to its resume.
fn edited(proxy: &LabServer, connections: u32) -> (reqwest::header::HeaderMap, Options) {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-edited", "after-pause".parse().unwrap());
    let opts = Options {
        max_connections: connections,
        user_agent: "Edited/1.0".into(),
        proxy: mdm_engine::Proxy::Manual {
            url: proxy.url("").trim_end_matches('/').to_owned(),
            login: None,
            http: true,
            https: true,
        },
        ..fast_opts()
    };
    (headers, opts)
}

/// #1778: a paused download resumed after its settings changed goes on with them, for the same
/// file: every request of the resume carries the new header and User-Agent, goes through the new
/// proxy (the lab answers as one, by the address's path) on at most the new number of
/// connections, and the file is whole.
#[tokio::test]
async fn a_resume_after_an_edit_goes_on_with_the_new_settings() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/edited.bin?seed=1778").await;
    s.clear_log();
    let proxy = server("rate=1M").await;
    let (headers, opts) = edited(&proxy, 2);
    let out = Download::resume(state, headers, opts)
        .unwrap()
        .wait()
        .await
        .expect("the same file goes on");
    assert_eq!(out.path, dir.path().join("edited.bin"));
    assert!(std::fs::read(&out.path).unwrap() == generated(1778, 8 << 20));
    tokio::time::timeout(SETTLE, proxy.settled()).await.unwrap();
    let log = proxy.log();
    assert!(!log.is_empty());
    for e in &log {
        assert_eq!(e.user_agent.as_deref(), Some("Edited/1.0"), "{e:?}");
        assert_eq!(
            e.x_headers,
            vec![("x-edited".to_owned(), "after-pause".to_owned())],
            "{e:?}"
        );
        assert!(
            e.range.is_some(),
            "a part of the file, not all of it again: {e:?}"
        );
    }
    assert!(max_concurrent(&log) <= 2, "{}", max_concurrent(&log));
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    assert!(s.log().is_empty(), "nothing asked around the new proxy");
}

/// #1778: changed settings never join two files. Resumed through a proxy that now gives another
/// version of the file (its ETag and date changed, `etag_change_every=1`), the download stops on
/// `FileChanged` before writing anything: what was on the disk stays as it was, for the user to
/// keep or start over.
#[tokio::test]
async fn a_resume_after_an_edit_refuses_a_changed_file() {
    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/edited.bin?seed=1779").await;
    let part = mdm_engine::naming::part_path(&dir.path().join("edited.bin"));
    let before = std::fs::read(&part).unwrap();
    let proxy = server("rate=1M&etag_change_every=1").await;
    let (headers, opts) = edited(&proxy, 4);
    let err = Download::resume(state.clone(), headers, opts)
        .unwrap()
        .wait()
        .await
        .unwrap_err();
    assert!(matches!(err, mdm_engine::Error::FileChanged), "{err}");
    assert!(std::fs::read(&part).unwrap() == before, "nothing written");
    assert!(state.exists(), "kept, as any stopped download's");
    tokio::time::timeout(SETTLE, proxy.settled()).await.unwrap();
    assert!(
        proxy
            .log()
            .iter()
            .all(|e| e.user_agent.as_deref() == Some("Edited/1.0")),
        "asked with the new settings"
    );
}

/// #1744: `check_fresh_address` verifies size, validators, and non-HTML before replacing an
/// expired download's address, using only a 1-byte `Range: bytes=0-0` probe when a resume state
/// already exists on disk.
#[tokio::test]
async fn check_fresh_address_verifies_size_validators_and_web_pages() {
    use mdm_engine::{FreshCheck, FreshExpect, FreshMismatch, check_fresh_address};
    use reqwest::{Url, header::HeaderMap};

    let s = server("rate=1M").await;
    let (dir, state) = paused(&s, "/gen/8M/file.bin?seed=1744").await;
    let saved = mdm_engine::state::ResumeState::load(&state).unwrap();
    let opts = fast_opts();
    let expect = FreshExpect {
        state_file: Some(state.clone()),
        size: Some(saved.size),
        file_name: "file.bin".to_owned(),
        expected_type: None,
    };

    // Matching file passes and requests only bytes=0-0.
    s.clear_log();
    let good: Url = s.url("/gen/8M/fresh.bin?seed=1744").parse().unwrap();
    let got = check_fresh_address(good, HeaderMap::new(), &fast_opts(), expect.clone())
        .await
        .unwrap();
    assert!(matches!(
        got,
        FreshCheck::Match {
            size: Some(s),
            kept: None,
            ..
        } if s == saved.size
    ));
    tokio::time::timeout(SETTLE, s.settled()).await.unwrap();
    let log = s.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].range.as_deref(), Some("bytes=0-0"));

    // Wrong size is rejected.
    let wrong_size: Url = s.url("/gen/4M/other.bin?seed=1744").parse().unwrap();
    let got = check_fresh_address(wrong_size, HeaderMap::new(), &fast_opts(), expect.clone())
        .await
        .unwrap();
    assert!(matches!(
        got,
        FreshCheck::Mismatch(FreshMismatch::Size {
            expected: 8_388_608,
            got: 4_194_304
        })
    ));

    // Same size but different validators (changed server) is rejected.
    let changed_server = server("rate=1M&etag_change_every=1").await;
    let changed_url: Url = changed_server
        .url("/gen/8M/file.bin?seed=1744")
        .parse()
        .unwrap();
    let got = check_fresh_address(changed_url, HeaderMap::new(), &fast_opts(), expect.clone())
        .await
        .unwrap();
    assert!(matches!(
        got,
        FreshCheck::Mismatch(FreshMismatch::Validators)
    ));

    // Another copy behind the CDN (an ETag and a date of its own) is rejected too, until its bytes
    // were compared with the download's (#3486): then it is the same file, and the download goes
    // on from it to its end.
    s.set_faults(Faults::parse("rate=4M&node=1").unwrap());
    let copy: Url = s.url("/gen/8M/file.bin?seed=1744").parse().unwrap();
    let ask = || check_fresh_address(copy.clone(), HeaderMap::new(), &opts, expect.clone());
    assert!(matches!(
        ask().await.unwrap(),
        FreshCheck::Mismatch(FreshMismatch::Validators)
    ));
    let mut compared = saved.clone();
    let own = saved.validators.etag.as_deref().unwrap();
    let theirs = format!("{}-n1\"", own.trim_end_matches('"'));
    compared.validators.same_etags.push(theirs);
    std::fs::write(&state, serde_json::to_vec(&compared).unwrap()).unwrap();
    assert!(matches!(ask().await.unwrap(), FreshCheck::Match { .. }));

    // An HTML web page is rejected.
    let page: Url = s.url("/page").parse().unwrap();
    let got = check_fresh_address(page, HeaderMap::new(), &fast_opts(), expect.clone())
        .await
        .unwrap();
    assert!(matches!(got, FreshCheck::Mismatch(FreshMismatch::WebPage)));

    let done = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        Download::resume(state, Default::default(), fast_opts())
            .unwrap()
            .wait(),
    )
    .await
    .expect("it ends")
    .expect("the compared copy goes on");
    assert_eq!(content_len(&done.path, 1744), Some(8 << 20));
    drop(dir);
}
