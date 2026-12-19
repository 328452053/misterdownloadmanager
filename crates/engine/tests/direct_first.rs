//! "No proxy/socks" chosen, with "Use proxy/socks from a browser's request if there are download
//! errors" (#2730, `Proxy::DirectFirst`): direct first, always; "Use system settings" (its setup
//! script included) only for a server that gave no answer directly. Its own binary: the system's
//! proxy is set for this whole process (`net::set_test_system_proxy`), never the computer's,
//! and the tests take turns (`TURN`), as they share it and the servers noted.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mdm_engine::{Destination, Download, Options, Proxy, Request};
use mdm_labserver::httpproxy::{HttpProxy, HttpProxyConfig};
use mdm_labserver::{Config, Faults, LabServer, content};

/// A name nothing can look up but the test proxy, which knows it as 127.0.0.1.
const PROXIED: &str = "mdm-proxied.invalid";

/// One test at a time: the system's proxy and the servers noted are this process's.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// "No proxy/socks", direct first, with the system's settings behind it (no setup script).
fn first() -> Proxy {
    Proxy::DirectFirst { script: None }
}

fn opts(proxy: Proxy) -> Options {
    Options {
        proxy,
        retry_delay: Duration::from_millis(50),
        ..Options::default()
    }
}

fn request(url: &str, dir: &std::path::Path) -> Request {
    Request {
        url: url.parse().unwrap(),
        headers: Default::default(),
        dest: Destination::Dir(dir.to_owned()),
    }
}

/// The file at `path` holds the lab's bytes (seed 7): its size.
fn check(path: &std::path::Path) -> u64 {
    let body = std::fs::read(path).unwrap();
    let mut want = vec![0; body.len()];
    content::fill(7, 0, &mut want);
    assert!(body == want, "the file's bytes are the server's");
    body.len() as u64
}

/// `url` downloaded into `dir` with `opts`: its size, its bytes checked; else the error.
async fn get_with(url: &str, opts: Options, dir: &std::path::Path) -> Result<u64, String> {
    match Download::start(request(url, dir), opts).wait().await {
        Ok(o) => Ok(check(&o.path)),
        Err(e) => Err(e.to_string()),
    }
}

async fn get(url: &str, proxy: Proxy, dir: &std::path::Path) -> Result<u64, String> {
    get_with(url, opts(proxy), dir).await
}

async fn lab(faults: &str) -> LabServer {
    LabServer::start(Config {
        faults: Faults::parse(faults).unwrap(),
        ..Config::default()
    })
    .await
    .unwrap()
}

async fn proxy(config: HttpProxyConfig) -> HttpProxy {
    HttpProxy::start("127.0.0.1:0".parse().unwrap(), config)
        .await
        .unwrap()
}

/// The test proxy, which knows [`PROXIED`].
async fn naming_proxy() -> HttpProxy {
    proxy(HttpProxyConfig {
        names: vec![(PROXIED.into(), "127.0.0.1".parse().unwrap())],
        ..Default::default()
    })
    .await
}

/// A port on 127.0.0.1 that refuses every connection while the socket lives: bound, never
/// listened on (a port let go could be another test's meanwhile).
fn refusing() -> (tokio::net::TcpSocket, u16) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let port = socket.local_addr().unwrap().port();
    (socket, port)
}

#[tokio::test]
async fn direct_first_then_the_systems_proxy() {
    let _turn = TURN.lock().await;
    let lab = lab("").await;
    let proxy = naming_proxy().await;
    let port = lab.addr().port();
    let direct = lab.url("/gen/2M/a.bin?seed=7");
    let proxied = format!("http://{PROXIED}:{port}/gen/2M/b.bin?seed=7");
    let dir = tempfile::tempdir().unwrap();

    // A system's proxy is set, and the server answers directly: straight to it, the proxy
    // never asked (before, "No proxy" with the box ticked took the system's proxy at once).
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let got = get(&direct, first(), dir.path()).await;
    assert_eq!(got, Ok(2 << 20), "direct: {got:?}");
    assert!(
        proxy.seen().is_empty(),
        "the proxy was asked: {:?}",
        proxy.seen()
    );

    // Plain "No proxy/socks" (the box unticked): no answer directly fails, the proxy never asked.
    let got = get(&proxied, Proxy::None, dir.path()).await;
    assert!(got.is_err(), "no proxy at all: {got:?}");
    assert!(
        proxy.seen().is_empty(),
        "the proxy was asked: {:?}",
        proxy.seen()
    );

    // Direct first, with no system's proxy to go through: the failure stands.
    mdm_engine::net::set_test_system_proxy(None);
    let got = get(&proxied, first(), dir.path()).await;
    assert!(got.is_err(), "no system's proxy: {got:?}");

    // Direct first, no answer directly (the name isn't found), a system's proxy: through it.
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let got = get(&proxied, first(), dir.path()).await;
    assert_eq!(got, Ok(2 << 20), "through the proxy: {got:?}");
    let seen = proxy.seen();
    assert!(
        !seen.is_empty() && seen.iter().all(|r| r.target == PROXIED && r.ok),
        "the proxy carried it: {seen:?}"
    );

    // The same server's next download goes through the proxy at once; another server still
    // directly.
    let before = proxy.seen().len();
    let next = format!("http://{PROXIED}:{port}/gen/2M/c.bin?seed=7");
    let got = get(&next, first(), dir.path()).await;
    assert_eq!(got, Ok(2 << 20), "again: {got:?}");
    assert!(
        proxy.seen().len() > before,
        "the proxy carried the next one"
    );
    let before = proxy.seen().len();
    let got = get(&lab.url("/gen/2M/d.bin?seed=7"), first(), dir.path()).await;
    assert_eq!(got, Ok(2 << 20), "another server: {got:?}");
    assert_eq!(
        proxy.seen().len(),
        before,
        "another server went through the proxy"
    );
    mdm_engine::net::set_test_system_proxy(None);
}

/// A name not found, a refused connection, and a server that takes the connection and never
/// answers (timed out) are no answer: through the proxy. The first request's quick retries (1 s, 2 s, 4 s, 8 s
/// apart here) aren't waited out first: the proxy is tried at the first no-answer.
#[tokio::test]
async fn refused_and_silent_servers_go_through_the_proxy_at_once() {
    let _turn = TURN.lock().await;
    let lab = lab("").await;
    let (_refusing, refused) = refusing();
    // Takes connections and says nothing.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let quiet = silent.local_addr().unwrap().port();
    let held = Arc::new(std::sync::Mutex::new(Vec::new()));
    let keep = held.clone();
    let quiet_task = tokio::spawn(async move {
        while let Ok((conn, _)) = silent.accept().await {
            keep.lock().unwrap().push(conn);
        }
    });
    let proxy = proxy(HttpProxyConfig {
        ports: vec![(refused, lab.addr()), (quiet, lab.addr())],
        names: vec![(PROXIED.into(), "127.0.0.1".parse().unwrap())],
        ..Default::default()
    })
    .await;
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let dir = tempfile::tempdir().unwrap();
    let slow_retries = Options {
        retry_delay: Duration::from_secs(1),
        read_timeout: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(2),
        ..opts(first())
    };

    // A name not found is one the quick retries would try again (about 15 s with these delays):
    // it goes through the proxy at its first failure.
    let began = Instant::now();
    let got = get_with(
        &format!("http://{PROXIED}:{}/gen/1M/n.bin?seed=7", lab.addr().port()),
        slow_retries.clone(),
        dir.path(),
    )
    .await;
    assert_eq!(got, Ok(1 << 20), "not found, then the proxy: {got:?}");
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the quick retries were waited out first: {:?}",
        began.elapsed()
    );

    let began = Instant::now();
    let got = get_with(
        &format!("http://127.0.0.1:{refused}/gen/1M/r.bin?seed=7"),
        slow_retries.clone(),
        dir.path(),
    )
    .await;
    assert_eq!(got, Ok(1 << 20), "refused, then the proxy: {got:?}");
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the quick retries were waited out first: {:?}",
        began.elapsed()
    );
    assert!(
        proxy.seen().iter().any(|r| r.port == refused && r.ok),
        "the proxy carried it: {:?}",
        proxy.seen()
    );

    let got = get_with(
        &format!("http://127.0.0.1:{quiet}/gen/1M/q.bin?seed=7"),
        slow_retries,
        dir.path(),
    )
    .await;
    assert_eq!(got, Ok(1 << 20), "silent, then the proxy: {got:?}");
    assert!(
        !held.lock().unwrap().is_empty(),
        "it was tried directly first"
    );
    assert!(
        proxy.seen().iter().any(|r| r.port == quiet && r.ok),
        "the proxy carried it: {:?}",
        proxy.seen()
    );
    quiet_task.abort();
    mdm_engine::net::set_test_system_proxy(None);
}

/// The system's setup script is the fallback when it has one (`DirectFirst { script }`), as
/// "Use system settings" goes through it: its proxy, a `DIRECT` before it skipped (that was
/// the direct try). A script that says `DIRECT` alone leaves nothing to fall back to.
#[tokio::test]
async fn the_systems_setup_script_is_the_fallback() {
    let _turn = TURN.lock().await;
    let lab = lab("").await;
    let proxy = naming_proxy().await;
    // No proxy in the system's settings: only the script's.
    mdm_engine::net::set_test_system_proxy(None);
    let port = lab.addr().port();
    let dir = tempfile::tempdir().unwrap();
    let only_direct: Arc<str> =
        Arc::from("function FindProxyForURL(url, host) { return 'DIRECT'; }");
    let got = get(
        &format!("http://{PROXIED}:{port}/gen/1M/n.bin?seed=7"),
        Proxy::DirectFirst {
            script: Some(only_direct),
        },
        dir.path(),
    )
    .await;
    assert!(got.is_err(), "the script says direct only: {got:?}");
    assert!(
        proxy.seen().is_empty(),
        "the proxy was asked: {:?}",
        proxy.seen()
    );

    let script: Arc<str> = Arc::from(format!(
        "function FindProxyForURL(url, host) {{ return 'DIRECT; PROXY {}'; }}",
        proxy.addr()
    ));
    let got = get(
        &format!("http://{PROXIED}:{port}/gen/1M/p.bin?seed=7"),
        Proxy::DirectFirst {
            script: Some(script),
        },
        dir.path(),
    )
    .await;
    assert_eq!(got, Ok(1 << 20), "through the script's proxy: {got:?}");
    assert!(
        proxy.seen().iter().any(|r| r.target == PROXIED && r.ok),
        "the script's proxy carried it: {:?}",
        proxy.seen()
    );
}

/// A download that went on through the proxy, stopped, and resumed after the server's note ran
/// out (10 minutes; a shortened clock here): the resume tries directly again, gets no answer,
/// and goes on through the proxy, the bytes before kept.
#[tokio::test]
async fn a_resume_after_the_note_ran_out_falls_back_again() {
    let _turn = TURN.lock().await;
    let lab = lab("rate=2M").await;
    let proxy = naming_proxy().await;
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let port = lab.addr().port();
    let url = format!("http://{PROXIED}:{port}/gen/6M/resumed.bin?seed=7");
    let at: url::Url = url.parse().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let dl = Download::start(
        request(&url, dir.path()),
        Options {
            save_interval: Duration::from_millis(100),
            ..opts(first())
        },
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let file = loop {
        // sleep-ok: a pause between polls of the download's progress, under a deadline.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let snap = dl.snapshot();
        if let Some(f) = snap.file.filter(|_| snap.downloaded >= 1 << 20) {
            break f;
        }
        assert!(Instant::now() < deadline, "never started");
    };
    dl.cancel();
    let _ = dl.wait().await;
    assert!(mdm_engine::net::noted(&at), "noted after the fallback");
    let carried = proxy.seen().len();

    // The note runs out.
    mdm_engine::net::set_test_direct_failed_for(Duration::from_millis(300));
    // sleep-ok: the point of the test: the note's (shortened) time running out.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!mdm_engine::net::noted(&at), "the note ran out");
    assert_eq!(
        mdm_engine::net::direct_first(&first(), &at),
        Proxy::None,
        "direct again once it ran out"
    );
    mdm_engine::net::set_test_direct_failed_for(Duration::from_secs(600));

    let state = mdm_engine::state::state_path(&file);
    let out = Download::resume(state, Default::default(), opts(first()))
        .unwrap()
        .wait()
        .await
        .expect("the resume completes");
    assert_eq!(check(&out.path), 6 << 20);
    assert!(
        proxy.seen().len() > carried,
        "the resume went through the proxy"
    );
    assert!(mdm_engine::net::noted(&at), "noted again");
    mdm_engine::net::set_test_system_proxy(None);
}

/// A proxy that gives no answer either (a proxy program that quit leaves the system's setting
/// on): the download fails, and its server isn't left noted, so its next try is direct again
/// rather than stuck on that proxy.
#[tokio::test]
async fn a_dead_proxy_leaves_the_server_direct() {
    let _turn = TURN.lock().await;
    let lab = lab("").await;
    let (_dead, dead) = refusing();
    mdm_engine::net::set_test_system_proxy(Some(&format!("http://127.0.0.1:{dead}")));
    let port = lab.addr().port();
    let url = format!("http://{PROXIED}:{port}/gen/1M/dead.bin?seed=7");
    let dir = tempfile::tempdir().unwrap();
    let got = get(&url, first(), dir.path()).await;
    assert!(got.is_err(), "nothing answers: {got:?}");
    assert!(
        !mdm_engine::net::noted(&url.parse().unwrap()),
        "the server stays direct"
    );

    // The proxy quits after a server went through it (noted): its next download goes through the
    // dead proxy, gets no answer, and the note is dropped then too.
    let proxy = naming_proxy().await;
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let url = format!("http://{PROXIED}:{port}/gen/1M/later.bin?seed=7");
    let at: url::Url = url.parse().unwrap();
    assert_eq!(get(&url, first(), dir.path()).await, Ok(1 << 20));
    assert!(mdm_engine::net::noted(&at), "noted after the fallback");
    mdm_engine::net::set_test_system_proxy(Some(&format!("http://127.0.0.1:{dead}")));
    let got = get(&url, first(), dir.path()).await;
    assert!(got.is_err(), "the proxy is gone: {got:?}");
    assert!(
        !mdm_engine::net::noted(&at),
        "the note is dropped once the proxy gives no answer"
    );
    mdm_engine::net::set_test_system_proxy(None);
}

/// A redirect to a server that gives no answer directly (a site's link to its file host): the
/// hop that gives no answer goes through the proxy, decided by its own address, while the first
/// server stays direct; the next download through the same redirect goes the same way at once
/// (#3461 review: the retry's client used to follow the first address's choice for every hop).
#[tokio::test]
async fn a_redirect_to_a_server_with_no_answer_goes_through_the_proxy_for_that_hop() {
    let _turn = TURN.lock().await;
    let lab = lab("").await;
    let proxy = naming_proxy().await;
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let port = lab.addr().port();
    let dir = tempfile::tempdir().unwrap();
    let via_redirect = |name: &str| {
        let to: String = url::form_urlencoded::byte_serialize(
            format!("http://{PROXIED}:{port}/gen/1M/{name}?seed=7").as_bytes(),
        )
        .collect();
        format!("http://127.0.0.1:{port}/redirect?to={to}")
    };
    for name in ["r1.bin", "r2.bin"] {
        let got = get(&via_redirect(name), first(), dir.path()).await;
        assert_eq!(got, Ok(1 << 20), "{name}: {got:?}");
    }
    let seen = proxy.seen();
    assert!(
        seen.iter().all(|r| r.target == PROXIED && r.ok),
        "only the hop that gave no answer, through the proxy: {seen:?}"
    );
    assert!(!seen.is_empty(), "the proxy carried it: {seen:?}");
    mdm_engine::net::set_test_system_proxy(None);
}

/// MDM's own requests (`net::own_proxy`: the crash report's search, the server finder): with "No
/// proxy/socks" chosen and the browser's box unticked (`Direct`), nothing goes through a proxy,
/// as the page says; direct first, a noted server's request goes through the system's route
/// and another server's stays direct (#3461 review).
#[tokio::test]
async fn own_requests_follow_the_setting() {
    let _turn = TURN.lock().await;
    let lab = lab("").await;
    let proxy = naming_proxy().await;
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let port = lab.addr().port();
    let proxied = format!("http://{PROXIED}:{port}/gen/16K/own.bin?seed=7");
    let client = |setting: &Proxy| {
        mdm_engine::net::own_proxy(reqwest::Client::builder(), setting)
            .build()
            .unwrap()
    };

    let got = client(&Proxy::Direct).get(&proxied).send().await;
    assert!(got.is_err(), "no proxy at all: {got:?}");
    assert!(proxy.seen().is_empty(), "{:?}", proxy.seen());

    let own = client(&first());
    assert!(own.get(&proxied).send().await.is_err(), "direct first");
    assert!(proxy.seen().is_empty(), "{:?}", proxy.seen());
    assert!(mdm_engine::net::direct_failed(
        &first(),
        &proxied.parse().unwrap()
    ));
    let answer = own.get(&proxied).send().await.unwrap();
    assert!(answer.status().is_success());
    let direct = own
        .get(format!("http://127.0.0.1:{port}/gen/16K/d.bin?seed=7"))
        .send()
        .await
        .unwrap();
    assert!(direct.status().is_success());
    let seen = proxy.seen();
    assert_eq!(seen.len(), 1, "the noted server's request only: {seen:?}");
    assert_eq!(seen[0].target, PROXIED);
    mdm_engine::net::set_test_system_proxy(None);
}
