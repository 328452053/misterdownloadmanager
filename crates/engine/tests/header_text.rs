//! Header values with letters beyond ASCII (a cookie, a Referer, a User-Agent, a site rule's
//! header, a request's own, a resume's ETag) reach the server byte for byte, on MDM's own
//! connection and on the browser-like one.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mdm_engine::ruleheaders::RuleHeaders;
use mdm_engine::state::{ResumeState, Validators, state_path};
use mdm_engine::{Destination, Download, Options, Request};
use reqwest::header::{HeaderMap, HeaderValue};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const SIZE: usize = 256 << 10;
const ETAG: &str = "\"versi\u{f3}n-\u{fc}\"";

/// A server on 127.0.0.1 that gives a file by ranges and keeps each request's head as its bytes
/// (the lab server's log keeps ASCII values only).
struct Server {
    port: u16,
    heads: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Server {
    async fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heads: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let kept = heads.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, kept.clone()));
            }
        });
        Server { port, heads }
    }

    fn url(&self) -> url::Url {
        format!("http://127.0.0.1:{}/f.bin", self.port)
            .parse()
            .unwrap()
    }

    /// The values header `name` had, one for each request (None: it had none).
    fn sent(&self, name: &str) -> Vec<Option<String>> {
        let heads = self.heads.lock().unwrap();
        heads.iter().map(|h| value(h, name)).collect()
    }
}

/// Header `name` in a request's head, its bytes read as UTF-8.
fn value(head: &[u8], name: &str) -> Option<String> {
    head.split(|b| *b == b'\n').skip(1).find_map(|line| {
        let colon = line.iter().position(|b| *b == b':')?;
        line[..colon]
            .eq_ignore_ascii_case(name.as_bytes())
            .then(|| {
                String::from_utf8_lossy(&line[colon + 1..])
                    .trim()
                    .to_owned()
            })
    })
}

async fn answer(mut stream: TcpStream, kept: Arc<Mutex<Vec<Vec<u8>>>>) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read_u8().await {
            Ok(b) => head.push(b),
            Err(_) => return,
        }
    }
    kept.lock().unwrap().push(head.clone());
    let range = value(&head, "range").and_then(|r| {
        let (from, to) = r.strip_prefix("bytes=")?.split_once('-')?;
        let to = to.parse().map_or(SIZE - 1, |t: usize| t.min(SIZE - 1));
        Some((from.parse::<usize>().ok()?, to))
    });
    let (status, from, to) = match range {
        Some((from, to)) => ("206 Partial Content", from, to),
        None => ("200 OK", 0, SIZE - 1),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nETag: {ETAG}\r\nAccept-Ranges: bytes\r\n\
         Content-Type: application/octet-stream\r\nContent-Length: {}\r\n\
         Content-Range: bytes {from}-{to}/{SIZE}\r\nConnection: close\r\n\r\n",
        to + 1 - from
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&vec![7; to + 1 - from]).await;
    let _ = stream.shutdown().await;
}

/// `text` as the bytes a browser sends for it.
fn bytes(text: &str) -> HeaderValue {
    HeaderValue::from_bytes(text.as_bytes()).unwrap()
}

fn opts() -> Options {
    Options {
        max_connections: 1,
        max_retries: 0,
        retry_delay: Duration::from_millis(50),
        ..Options::default()
    }
}

async fn download(server: &Server, headers: HeaderMap, opts: Options) {
    let dir = tempfile::tempdir().unwrap();
    let request = Request {
        url: server.url(),
        headers,
        dest: Destination::Dir(dir.path().to_owned()),
    };
    let done = Download::start(request, opts).wait().await;
    assert_eq!(done.expect("downloaded").size, SIZE as u64);
}

/// Each request `server` saw had `name: want`.
fn each_sent(server: &Server, name: &str, want: &str, how: &str) {
    let sent = server.sent(name);
    assert!(!sent.is_empty(), "{how}: nothing was asked");
    for got in sent {
        assert_eq!(got.as_deref(), Some(want), "{how}: {name}");
    }
}

#[tokio::test]
async fn a_downloads_headers_go_as_they_came() {
    let ways: &[bool] = if mdm_engine::browserlike::AVAILABLE {
        &[false, true]
    } else {
        &[false]
    };
    for browser_first in ways {
        let how = format!("browser-like {browser_first}");
        let server = Server::start().await;
        let mut headers = HeaderMap::new();
        headers.insert("cookie", bytes("name=Jos\u{e9}"));
        headers.insert("referer", bytes("https://site.test/caf\u{e9}"));
        headers.insert("x-own", bytes("\u{645}\u{644}\u{641}"));
        let mut opts = Options {
            browser_first: *browser_first,
            rule_headers: Some(RuleHeaders::new(|_| {
                let mut h = HeaderMap::new();
                h.insert("x-rule", bytes("\u{159}\u{ed}zen\u{ed}"));
                h
            })),
            ..opts()
        };
        opts.speak_as("Agent/1 (Z\u{fc}rich)".into());
        download(&server, headers, opts).await;
        each_sent(&server, "cookie", "name=Jos\u{e9}", &how);
        each_sent(&server, "referer", "https://site.test/caf\u{e9}", &how);
        each_sent(&server, "user-agent", "Agent/1 (Z\u{fc}rich)", &how);
        each_sent(&server, "x-own", "\u{645}\u{644}\u{641}", &how);
        each_sent(&server, "x-rule", "\u{159}\u{ed}zen\u{ed}", &how);
    }
}

/// A resume state that holds such an ETag asks with it (`If-Range`).
#[tokio::test]
async fn a_resumes_etag_goes_as_it_was_kept() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("f.bin");
    let validators = Validators {
        etag: Some(ETAG.into()),
        etag_host: Some("127.0.0.1".into()),
        ..Validators::default()
    };
    let (url, size) = (server.url(), SIZE as u64);
    let mut saved = ResumeState::new(url.clone(), url, dest.clone(), size, validators);
    saved.segments = vec![mdm_engine::planner::SavedSegment {
        start: 0,
        cursor: 64 << 10,
        end: size,
    }];
    std::fs::write(mdm_engine::naming::part_path(&dest), vec![7; SIZE]).unwrap();
    let state = state_path(&dest);
    saved.write(&state).unwrap();
    let resumed = Download::resume(state, HeaderMap::new(), opts()).unwrap();
    resumed.wait().await.expect("resumed");
    each_sent(&server, "if-range", ETAG, "resume");
}
