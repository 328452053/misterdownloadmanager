//! "No proxy/socks" with "Use proxy/socks from a browser's request if there are download errors"
//! (#2730, `Proxy::DirectFirst`): direct first, always; the system's proxy only for a server that
//! gave no answer directly. Its own binary: the system's proxy is set for this whole process
//! (`net::set_test_system_proxy`), never the computer's.

use mdm_engine::{Destination, Download, Options, Proxy, Request};
use mdm_labserver::httpproxy::{HttpProxy, HttpProxyConfig};
use mdm_labserver::{Config, Faults, LabServer, content};

/// A name nothing can look up but the test proxy, which knows it as 127.0.0.1.
const PROXIED: &str = "mdm-proxied.invalid";

/// `url` downloaded into `dir` under `proxy`: its size, its bytes checked; else the error.
async fn get(url: String, proxy: Proxy, dir: &std::path::Path) -> Result<u64, String> {
    let d = Download::start(
        Request {
            url: url.parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(dir.to_owned()),
        },
        Options {
            proxy,
            retry_delay: std::time::Duration::from_millis(50),
            ..Options::default()
        },
    );
    match d.wait().await {
        Ok(o) => {
            let body = std::fs::read(&o.path).unwrap();
            let mut want = vec![0; body.len()];
            content::fill(7, 0, &mut want);
            assert!(body == want, "the file's bytes are the server's");
            Ok(o.size)
        }
        Err(e) => Err(e.to_string()),
    }
}

#[tokio::test]
async fn direct_first_then_the_systems_proxy() {
    let lab = LabServer::start(Config {
        faults: Faults::parse("").unwrap(),
        ..Config::default()
    })
    .await
    .unwrap();
    let proxy = HttpProxy::start(
        "127.0.0.1:0".parse().unwrap(),
        HttpProxyConfig {
            names: vec![(PROXIED.into(), "127.0.0.1".parse().unwrap())],
            on_request: None,
        },
    )
    .await
    .unwrap();
    let port = lab.addr().port();
    let direct = lab.url("/gen/2M/a.bin?seed=7");
    let proxied = format!("http://{PROXIED}:{port}/gen/2M/b.bin?seed=7");
    let dir = tempfile::tempdir().unwrap();

    // A system's proxy is set, and the server answers directly: straight to it, the proxy
    // never asked (on main, "No proxy" with the box ticked took the system's proxy at once).
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let got = get(direct.clone(), Proxy::DirectFirst, dir.path()).await;
    assert_eq!(got, Ok(2 << 20), "direct: {got:?}");
    assert!(
        proxy.seen().is_empty(),
        "the proxy was asked: {:?}",
        proxy.seen()
    );

    // Plain "No proxy/socks" (the box unticked): no answer directly fails, the proxy never asked.
    let got = get(proxied.clone(), Proxy::None, dir.path()).await;
    assert!(got.is_err(), "no proxy at all: {got:?}");
    assert!(
        proxy.seen().is_empty(),
        "the proxy was asked: {:?}",
        proxy.seen()
    );

    // Direct first, with no system's proxy to go through: the failure stands.
    mdm_engine::net::set_test_system_proxy(None);
    let got = get(proxied.clone(), Proxy::DirectFirst, dir.path()).await;
    assert!(got.is_err(), "no system's proxy: {got:?}");

    // Direct first, no answer directly (the name isn't found), a system's proxy: through it.
    mdm_engine::net::set_test_system_proxy(Some(&proxy.url()));
    let got = get(proxied.clone(), Proxy::DirectFirst, dir.path()).await;
    assert_eq!(got, Ok(2 << 20), "through the proxy: {got:?}");
    let seen = proxy.seen();
    assert!(
        !seen.is_empty() && seen.iter().all(|r| r.target == PROXIED && r.ok),
        "the proxy carried it: {seen:?}"
    );

    // The same server's next download goes through the proxy at once; another server still
    // directly.
    let before = proxy.seen().len();
    let got = get(
        format!("http://{PROXIED}:{port}/gen/2M/c.bin?seed=7"),
        Proxy::DirectFirst,
        dir.path(),
    )
    .await;
    assert_eq!(got, Ok(2 << 20), "again: {got:?}");
    assert!(
        proxy.seen().len() > before,
        "the proxy carried the next one"
    );
    let before = proxy.seen().len();
    let got = get(
        lab.url("/gen/2M/d.bin?seed=7"),
        Proxy::DirectFirst,
        dir.path(),
    )
    .await;
    assert_eq!(got, Ok(2 << 20), "another server: {got:?}");
    assert_eq!(
        proxy.seen().len(),
        before,
        "another server went through the proxy"
    );
}
