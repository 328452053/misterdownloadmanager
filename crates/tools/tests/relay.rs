//! The helpers' relay (#35) against the lab server: what goes through it leaves from the adapter,
//! nothing goes while the adapter is down, and a route change closes what is open. 127.0.0.2
//! stands in for the adapter's address (bound even toward this computer, `loopback_too`), so the
//! lab server's log shows where each connection came from. Nothing leaves this computer.
//!
//! `real_helpers_go_through_the_relay` runs the real yt-dlp and ffmpeg (ignored; see it).

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mdm_engine::net::Binding;
use mdm_engine::{DnsChoice, Route};
use mdm_labserver::{Config, LabServer};
use mdm_tools::relay::Relay;

const TWO: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));

fn bound() -> Route {
    Route::Bound(Arc::new(Binding {
        label: "Lab adapter".into(),
        name: "lo".into(),
        index: 1,
        v4: Some(Ipv4Addr::new(127, 0, 0, 2)),
        v6: None,
        loopback_too: true,
    }))
}

fn relay(route: &Arc<Mutex<Route>>) -> Relay {
    let r = route.clone();
    Relay::start(Arc::new(move || {
        (r.lock().unwrap().clone(), DnsChoice::default())
    }))
    .unwrap()
}

/// `user:password` of a relay's address, as a Basic credential.
fn auth(relay: &Relay) -> String {
    use base64::Engine;
    let url = url::Url::parse(&relay.url()).unwrap();
    let pair = format!("{}:{}", url.username(), url.password().unwrap());
    format!(
        "Proxy-Authorization: Basic {}\r\n",
        base64::engine::general_purpose::STANDARD.encode(pair)
    )
}

/// Send `head` to the relay and read until it closes.
fn ask(relay: &Relay, head: &str) -> Vec<u8> {
    let mut s = TcpStream::connect(relay.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(head.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    out
}

fn lab() -> (tokio::runtime::Runtime, LabServer) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let lab = rt.block_on(LabServer::start(Config::default())).unwrap();
    (rt, lab)
}

fn lab_addr(lab: &LabServer) -> String {
    let u = url::Url::parse(&lab.url("/")).unwrap();
    format!("{}:{}", u.host_str().unwrap(), u.port().unwrap())
}

fn lab_port(lab: &LabServer) -> u16 {
    url::Url::parse(&lab.url("/")).unwrap().port().unwrap()
}

fn body(answer: &[u8]) -> &[u8] {
    let at = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    &answer[at + 4..]
}

#[test]
fn plain_and_tunnelled_requests_leave_from_the_adapter() {
    if cfg!(target_os = "macos") {
        // 127.0.0.2 only answers there once aliased.
        return;
    }
    let (_rt, lab) = lab();
    let at = lab_addr(&lab);
    let route = Arc::new(Mutex::new(bound()));
    let relay = relay(&route);

    // A plain http:// request, sent on with Connection: close.
    let plain = ask(
        &relay,
        &format!(
            "GET http://{at}/gen/64K/a.bin?seed=1 HTTP/1.1\r\nHost: {at}\r\n{}\
             Proxy-Connection: keep-alive\r\n\r\n",
            auth(&relay)
        ),
    );
    let text = String::from_utf8_lossy(&plain[..plain.len().min(400)]).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(text.contains("Connection: close") || text.contains("connection: close"));
    let mut want = vec![0; 64 * 1024];
    mdm_labserver::content::fill(1, 0, &mut want);
    assert_eq!(body(&plain), &want[..], "plain bytes");

    // A tunnel (what HTTPS takes), then a request inside it.
    let mut s = TcpStream::connect(relay.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(
        format!(
            "CONNECT {at} HTTP/1.1\r\nHost: {at}\r\n{}\r\n",
            auth(&relay)
        )
        .as_bytes(),
    )
    .unwrap();
    let mut first = [0u8; 39];
    s.read_exact(&mut first).unwrap();
    assert_eq!(&first[..], b"HTTP/1.1 200 Connection established\r\n\r\n");
    s.write_all(
        format!("GET /gen/32K/b.bin?seed=2 HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut tunnelled = Vec::new();
    let _ = s.read_to_end(&mut tunnelled);
    let mut want = vec![0; 32 * 1024];
    mdm_labserver::content::fill(2, 0, &mut want);
    assert_eq!(body(&tunnelled), &want[..], "tunnelled bytes");

    let log = lab.log();
    assert_eq!(log.len(), 2, "{log:?}");
    // Windows binds the address; Linux binds the device (`lo`), whose source is 127.0.0.1.
    if cfg!(windows) {
        let from: Vec<IpAddr> = log.iter().map(|e| e.peer.ip()).collect();
        assert!(from.iter().all(|ip| *ip == TWO), "{from:?}");
        for e in &log {
            println!(
                "#35: {} {} reached the lab from {}",
                e.method, e.path, e.peer
            );
        }
    }
    // The relay's password never reaches the server.
    assert!(log.iter().all(|e| e.authorization.is_none()));
}

/// #2730: with a fallback ("No proxy/socks", direct first), a server that answers directly is
/// reached directly, and one that gives no answer (a name nothing can look up but the test proxy)
/// through the fallback HTTP proxy, by CONNECT, for a tunnel and a plain request alike. Never
/// around an adapter.
#[test]
fn no_answer_directly_goes_through_the_fallback_proxy() {
    use mdm_labserver::httpproxy::{HttpProxy, HttpProxyConfig};
    use mdm_tools::relay::Fallback;
    use std::collections::HashSet;
    let (rt, lab) = lab();
    let port = lab_port(&lab);
    let proxy = rt
        .block_on(HttpProxy::start(
            "127.0.0.1:0".parse().unwrap(),
            HttpProxyConfig {
                names: vec![("mdm-proxied.invalid".into(), "127.0.0.1".parse().unwrap())],
                ..Default::default()
            },
        ))
        .unwrap();
    // The servers noted, as the engine's `net::direct_failed` keeps them; the proxy given.
    let noted: Arc<Mutex<HashSet<(String, u16)>>> = Arc::default();
    let given = Arc::new(Mutex::new(proxy.url()));
    let fallback = {
        let (n1, n2, n3) = (noted.clone(), noted.clone(), noted.clone());
        let (g1, g2) = (given.clone(), given.clone());
        Fallback {
            now: Arc::new(move |h: &str, p: u16| {
                n1.lock()
                    .unwrap()
                    .contains(&(h.to_owned(), p))
                    .then(|| g1.lock().unwrap().clone())
            }),
            failed: Arc::new(move |h: &str, p: u16| {
                n2.lock().unwrap().insert((h.to_owned(), p));
                Some(g2.lock().unwrap().clone())
            }),
            proxy_failed: Arc::new(move |h: &str, p: u16| {
                n3.lock().unwrap().remove(&(h.to_owned(), p));
            }),
        }
    };
    let route = Arc::new(Mutex::new(Route::Any));
    let r = route.clone();
    let relay = Relay::start_with(
        Arc::new(move || (r.lock().unwrap().clone(), DnsChoice::default())),
        Some(fallback),
    )
    .unwrap();
    let get = |at: &str, path: &str| {
        ask(
            &relay,
            &format!(
                "GET http://{at}{path} HTTP/1.1\r\nHost: {at}\r\n{}\r\n",
                auth(&relay)
            ),
        )
    };
    let mut want = vec![0; 64 * 1024];
    mdm_labserver::content::fill(3, 0, &mut want);

    // Answers directly: the proxy isn't asked.
    let direct = get(&lab_addr(&lab), "/gen/64K/a.bin?seed=3");
    assert_eq!(body(&direct), &want[..], "direct bytes");
    assert!(proxy.seen().is_empty(), "{:?}", proxy.seen());
    assert!(noted.lock().unwrap().is_empty());

    // No answer directly: through the proxy, a plain request as a plain proxied request (a
    // proxy may tunnel port 443 only), and the server noted.
    let at = format!("mdm-proxied.invalid:{port}");
    let proxied = get(&at, "/gen/64K/b.bin?seed=3");
    let text = String::from_utf8_lossy(&proxied[..proxied.len().min(200)]).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert_eq!(body(&proxied), &want[..], "bytes through the proxy");
    let seen = proxy.seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(
        (
            seen[0].method.as_str(),
            seen[0].target.as_str(),
            seen[0].port,
            seen[0].ok
        ),
        ("GET", "mdm-proxied.invalid", port, true)
    );
    assert!(
        noted
            .lock()
            .unwrap()
            .contains(&("mdm-proxied.invalid".into(), port))
    );

    // Noted: a tunnel to it goes through the proxy at once, with CONNECT.
    let tunnelled = ask(
        &relay,
        &format!(
            "CONNECT {at} HTTP/1.1\r\n{}\r\nGET /gen/64K/c.bin?seed=3 HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n",
            auth(&relay)
        ),
    );
    let text = String::from_utf8_lossy(&tunnelled[..tunnelled.len().min(200)]).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    // The relay's "200 Connection established", then the server's answer.
    assert_eq!(
        body(body(&tunnelled)),
        &want[..],
        "bytes through the tunnel"
    );
    let seen = proxy.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(seen[1].method, "CONNECT");

    // With an adapter chosen, never around it: the failure stands.
    *route.lock().unwrap() = bound();
    let held = get(&at, "/gen/64K/d.bin?seed=3");
    let text = String::from_utf8_lossy(&held[..held.len().min(200)]).to_string();
    assert!(text.starts_with("HTTP/1.1 502"), "{text}");
    assert_eq!(proxy.seen().len(), 2, "{:?}", proxy.seen());

    // A setup script's SOCKS route (`SOCKS5 host:port`, socks5h): the noted server through it,
    // the plain request as it came, a tunnel too; the SOCKS proxy is given the name.
    *route.lock().unwrap() = Route::Any;
    let socks = rt
        .block_on(mdm_labserver::socks::SocksServer::start(
            "127.0.0.1:0".parse().unwrap(),
            mdm_labserver::socks::SocksConfig {
                names: vec![("mdm-proxied.invalid".into(), "127.0.0.1".parse().unwrap())],
                ..Default::default()
            },
        ))
        .unwrap();
    *given.lock().unwrap() = format!("socks5h://{}", socks.addr());
    let by_socks = get(&at, "/gen/64K/s.bin?seed=3");
    let text = String::from_utf8_lossy(&by_socks[..by_socks.len().min(200)]).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert_eq!(body(&by_socks), &want[..], "bytes through the SOCKS proxy");
    let tunnelled = ask(
        &relay,
        &format!(
            "CONNECT {at} HTTP/1.1\r\n{}\r\nGET /gen/64K/t.bin?seed=3 HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n",
            auth(&relay)
        ),
    );
    assert_eq!(
        body(body(&tunnelled)),
        &want[..],
        "a tunnel through the SOCKS proxy"
    );
    let asked: Vec<_> = socks
        .seen()
        .into_iter()
        .map(|r| (r.version, r.target, r.port, r.by_name, r.ok))
        .collect();
    assert_eq!(
        asked,
        vec![(5, "mdm-proxied.invalid".to_owned(), port, true, true); 2]
    );

    // A proxy of a kind the relay can't use (SOCKS4) answers nothing here, but it isn't silent:
    // 502, and the note stays (the engine's downloads may use it).
    *given.lock().unwrap() = format!("socks4://{}", socks.addr());
    let unusable = get(&at, "/gen/64K/u.bin?seed=3");
    let text = String::from_utf8_lossy(&unusable[..unusable.len().min(200)]).to_string();
    assert!(text.starts_with("HTTP/1.1 502"), "{text}");
    assert!(
        noted
            .lock()
            .unwrap()
            .contains(&("mdm-proxied.invalid".into(), port)),
        "an unusable proxy keeps the note"
    );

    // A proxy that doesn't answer either (a proxy program that quit; a port bound and never
    // listened on, so no other test can take it meanwhile): 502, and the server's note dropped,
    // so its next try is direct.
    let dead = {
        let _in = rt.enter();
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        socket
    };
    let dead_at = dead.local_addr().unwrap();
    *given.lock().unwrap() = format!("http://{dead_at}");
    let failed = get(&at, "/gen/64K/e.bin?seed=3");
    let text = String::from_utf8_lossy(&failed[..failed.len().min(200)]).to_string();
    assert!(text.starts_with("HTTP/1.1 502"), "{text}");
    assert!(noted.lock().unwrap().is_empty(), "the note is dropped");
}

#[test]
fn nothing_goes_without_the_password_or_the_adapter() {
    let (_rt, lab) = lab();
    let at = lab_addr(&lab);
    let route = Arc::new(Mutex::new(bound()));
    let relay = relay(&route);

    let no_pass = ask(&relay, &format!("CONNECT {at} HTTP/1.1\r\n\r\n"));
    assert!(
        no_pass.starts_with(b"HTTP/1.1 407 "),
        "{}",
        String::from_utf8_lossy(&no_pass)
    );
    let wrong = ask(
        &relay,
        &format!("CONNECT {at} HTTP/1.1\r\nProxy-Authorization: Basic bWRtOm5vcGU=\r\n\r\n"),
    );
    assert!(wrong.starts_with(b"HTTP/1.1 407 "));
    // Not a proxy request (a web page asking 127.0.0.1): refused.
    let page = ask(
        &relay,
        &format!("GET / HTTP/1.1\r\nHost: {at}\r\n{}\r\n", auth(&relay)),
    );
    assert!(page.starts_with(b"HTTP/1.1 400 "));

    // The adapter disconnected (a VPN switched off): refused, saying why.
    *route.lock().unwrap() = Route::Down {
        label: "Lab adapter".into(),
    };
    for head in [
        format!("CONNECT {at} HTTP/1.1\r\n{}\r\n", auth(&relay)),
        format!(
            "GET http://{at}/gen/1K/x.bin HTTP/1.1\r\n{}\r\n",
            auth(&relay)
        ),
    ] {
        let down = String::from_utf8_lossy(&ask(&relay, &head)).to_string();
        assert!(
            down.starts_with("HTTP/1.1 502 the network adapter Lab adapter is not connected"),
            "{down}"
        );
    }
    // An address of a family the adapter has none of (IPv6, the adapter IPv4 only).
    *route.lock().unwrap() = bound();
    let v6 = String::from_utf8_lossy(&ask(
        &relay,
        &format!(
            "CONNECT [::1]:{} HTTP/1.1\r\n{}\r\n",
            lab_port(&lab),
            auth(&relay)
        ),
    ))
    .to_string();
    assert!(v6.starts_with("HTTP/1.1 502 "), "{v6}");
    assert!(lab.log().is_empty(), "nothing reached the server");
}

#[test]
fn a_route_change_closes_what_is_open() {
    if cfg!(target_os = "macos") {
        return;
    }
    // A server that accepts and never answers: the tunnel stays open until the relay closes it.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = server.local_addr().unwrap();
    let held = std::thread::spawn(move || {
        let (mut s, peer) = server.accept().unwrap();
        let mut buf = [0u8; 16];
        // Its end: the relay closed the connection.
        let n = s.read(&mut buf).unwrap_or(0);
        (peer, n)
    });
    let route = Arc::new(Mutex::new(bound()));
    let relay = relay(&route);
    let mut s = TcpStream::connect(relay.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(format!("CONNECT {at} HTTP/1.1\r\n{}\r\n", auth(&relay)).as_bytes())
        .unwrap();
    let mut first = [0u8; 39];
    s.read_exact(&mut first).unwrap();
    assert!(first.starts_with(b"HTTP/1.1 200"));
    std::thread::sleep(Duration::from_millis(200));
    // The adapter goes away.
    *route.lock().unwrap() = Route::Down {
        label: "Lab adapter".into(),
    };
    let t = Instant::now();
    relay.route_changed();
    let mut rest = Vec::new();
    let _ = s.read_to_end(&mut rest);
    let (peer, n) = held.join().unwrap();
    assert!(rest.is_empty() && n == 0);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    if cfg!(windows) {
        assert_eq!(peer.ip(), TWO);
    }
    println!(
        "#35: the tunnel closed {:?} after the route changed",
        t.elapsed()
    );
}

/// The real yt-dlp and ffmpeg, through `mdm_tools::proc` as the app starts them, against the lab
/// server. Ignored: it needs `MDM_TEST_YTDLP` (yt-dlp's program) and `MDM_TEST_FFMPEG` (ffmpeg's).
///
///   MDM_TEST_YTDLP=…\yt-dlp.exe MDM_TEST_FFMPEG=…\ffmpeg.exe cargo test -p mdm-tools --test relay -- --ignored --nocapture
#[test]
#[ignore]
fn real_helpers_go_through_the_relay() {
    use std::process::Stdio;
    let (Ok(ytdlp), Ok(ffmpeg)) = (
        std::env::var("MDM_TEST_YTDLP"),
        std::env::var("MDM_TEST_FFMPEG"),
    ) else {
        panic!("set MDM_TEST_YTDLP and MDM_TEST_FFMPEG");
    };
    let ffmpeg_dir = std::path::Path::new(&ffmpeg).parent().unwrap().to_owned();
    let (_rt, lab) = lab();
    let dir = tempfile::tempdir().unwrap();
    let ours = |what: &str, extra: &[&str]| -> Vec<String> {
        let mut ours: Vec<String> = vec![
            "--no-playlist".into(),
            "--ffmpeg-location".into(),
            ffmpeg_dir.to_string_lossy().into_owned(),
            // The lab's files are bytes, not media: nothing to fix up afterwards.
            "--fixup".into(),
            "never".into(),
            "-o".into(),
            dir.path()
                .join(format!("{what}.%(ext)s"))
                .to_string_lossy()
                .into_owned(),
        ];
        ours.extend(extra.iter().map(|s| s.to_string()));
        ours
    };
    let finish = |what: &str, cmd: Result<std::process::Command, mdm_tools::proc::ProcError>| {
        let mut cmd = match cmd {
            Ok(c) => c,
            Err(e) => return (false, format!("refused before starting: {e}")),
        };
        cmd.stdout(Stdio::null()).stderr(Stdio::piped());
        let out = cmd.output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        if std::env::var_os("MDM_TEST_VERBOSE").is_some() {
            println!(
                "===== {what}
{err}"
            );
        }
        for line in err.lines().filter(|l| {
            l.contains("ffmpeg command line") || l.contains("Protocol") || l.contains("filter")
        }) {
            println!("{what}: {line}");
        }
        let tail = err.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
        (out.status.success(), tail)
    };
    let run = |what: &str, url: &str, extra: &[&str]| {
        let cmd =
            mdm_tools::proc::ytdlp(std::path::Path::new(&ytdlp), &[], &ours(what, extra), url);
        finish(what, cmd)
    };
    // A looked-up page whose one format is `url` over `protocol` (what the app hands yt-dlp).
    let run_info = |what: &str, url: &str, protocol: &str| {
        let info = dir.path().join(format!("{what}.info.json"));
        let json = serde_json::json!({
            "id": what, "title": what, "extractor": "generic", "extractor_key": "Generic",
            "webpage_url": lab.url("/page"), "url": url, "ext": "mp4", "protocol": protocol,
        });
        std::fs::write(&info, json.to_string()).unwrap();
        let cmd = mdm_tools::proc::ytdlp_info(
            std::path::Path::new(&ytdlp),
            &[],
            &ours(what, &[]),
            &info,
            &lab.url("/page"),
        );
        finish(what, cmd)
    };
    let print_log = |label: &str| {
        let log = lab.log();
        println!("--- {label}: {} requests", log.len());
        for e in &log {
            println!(
                "  {} {} from {} ({})",
                e.method,
                e.path,
                e.peer,
                e.user_agent.as_deref().unwrap_or("-")
            );
        }
        log
    };

    // 1. Through the adapter: a progressive file (yt-dlp's own requests), and an HLS stream
    //    fetched by ffmpeg (`--downloader m3u8:ffmpeg`).
    mdm_tools::proc::set_route(bound());
    let (ok, why) = run("progressive", &lab.url("/gen/2M/clip.mp4"), &[]);
    println!("progressive: ok={ok} {why}");
    let (ok2, why2) = run(
        "hls",
        &lab.url("/hls/master.m3u8"),
        &["-v", "--downloader", "m3u8:ffmpeg", "-f", "bv*[height=360]"],
    );
    println!("hls by ffmpeg: ok={ok2} {why2}");
    let log = print_log("bound to 127.0.0.2");
    assert!(ok, "{why}");
    assert!(
        log.iter().any(|e| e.path.starts_with("/hls/360p/")),
        "ffmpeg fetched segments"
    );
    // The lab's HLS segments are real MPEG-TS (#236): ffmpeg remuxes them to the end, any
    // version (6.1, Ubuntu 24.04's, as 8.0).
    assert!(ok2, "{why2}");
    assert!(dir.path().join("hls.mp4").is_file(), "the stream saved");
    if cfg!(windows) {
        assert!(
            log.iter().all(|e| e.peer.ip() == TWO),
            "every request from the adapter"
        );
    }

    // 2. Formats over what can't go through the relay are refused, never handed to a program
    //    that ignores the proxy (rtmpdump, yt-dlp's own FTP, mpv): nothing may connect to the
    //    server that waits there.
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let at = other.local_addr().unwrap();
    for protocol in ["rtmp", "ftp", "rtsp", "mms"] {
        let (ok, why) = run_info(protocol, &format!("{protocol}://{at}/live/x"), protocol);
        println!("{protocol}: ok={ok} {why}");
        assert!(!ok);
    }
    assert!(other.accept().is_err(), "nothing connected to that server");

    // 3. gallery-dl (when `MDM_TEST_GALLERYDL` names it): a picture by its direct address.
    if let Ok(gdl) = std::env::var("MDM_TEST_GALLERYDL") {
        lab.clear_log();
        let ours = vec!["-D".into(), dir.path().to_string_lossy().into_owned()];
        let tool = mdm_tools::chosen::ask(
            mdm_tools::chosen::Helper::GalleryDl,
            std::path::Path::new(&gdl),
        )
        .expect("gallery-dl answers its version");
        let cmd = mdm_tools::proc::gallery_dl(&tool, &ours, &lab.url("/gen/64K/picture.jpg"));
        let (ok, why) = finish("gallery-dl", cmd);
        println!("gallery-dl: ok={ok} {why}");
        let log = print_log("gallery-dl bound to 127.0.0.2");
        assert!(ok && !log.is_empty(), "{why}");
        let saved = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().contains("picture"))
            .expect("the picture saved");
        assert_eq!(saved.metadata().unwrap().len(), 64 * 1024);
        if cfg!(windows) {
            assert!(log.iter().all(|e| e.peer.ip() == TWO));
        }
    }

    // 4. The adapter down: refused before yt-dlp starts.
    lab.clear_log();
    mdm_tools::proc::set_route(Route::Down {
        label: "Lab adapter".into(),
    });
    let (ok4, why4) = run("down", &lab.url("/gen/2M/clip2.mp4"), &[]);
    println!("down: ok={ok4} {why4}");
    assert!(!ok4 && why4.contains("not connected"));
    assert!(print_log("down").is_empty());
}
