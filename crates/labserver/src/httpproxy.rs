//! An HTTP proxy for the tests (#2730), the kind a system's proxy setting names (Windows'
//! `ProxyServer`, a proxy program's port): `CONNECT host:port` tunnels and plain requests in
//! absolute form (`GET http://host:port/path`). It records every request's target and relays it.
//! A plain request goes on with `Connection: close`, so the client's next request (another server's,
//! maybe) comes on a connection of its own and is recorded too: a kept connection would be spliced
//! to the first request's server, its later requests unseen.
//! Names it is told of (`HttpProxyConfig::names`) go to their address, so a name nothing else can
//! look up shows the request came through it; others are looked up.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// One request the proxy was given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProxyRequest {
    /// `CONNECT`, or the plain request's method.
    pub method: String,
    /// The name or the address asked for.
    pub target: String,
    pub port: u16,
    /// Connected to it.
    pub ok: bool,
}

/// Who called with every request, as it is answered.
pub type OnRequest = Arc<dyn Fn(&ProxyRequest) + Send + Sync>;

#[derive(Clone, Default)]
pub struct HttpProxyConfig {
    /// Names the proxy knows the address of (`lab.test` → 127.0.0.1).
    pub names: Vec<(String, IpAddr)>,
    /// Ports the proxy sends to another address (`9` → `127.0.0.1:8080`): a port that refuses or
    /// never answers directly shows the request came through it.
    pub ports: Vec<(u16, SocketAddr)>,
    pub on_request: Option<OnRequest>,
}

pub struct HttpProxy {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<ProxyRequest>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for HttpProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl HttpProxy {
    pub async fn start(bind: SocketAddr, config: HttpProxyConfig) -> std::io::Result<HttpProxy> {
        let listener = TcpListener::bind(bind).await?;
        let addr = listener.local_addr()?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let config = Arc::new(config);
        let task = {
            let seen = seen.clone();
            tokio::spawn(async move {
                loop {
                    let conn = match listener.accept().await {
                        Ok((conn, _)) => conn,
                        Err(_) => {
                            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                            continue;
                        }
                    };
                    let (seen, config) = (seen.clone(), config.clone());
                    tokio::spawn(async move {
                        let _ = serve(conn, &config, &seen).await;
                    });
                }
            })
        };
        Ok(HttpProxy { addr, seen, task })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Its address as a proxy setting: `http://127.0.0.1:PORT`.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Every request so far, in order.
    pub fn seen(&self) -> Vec<ProxyRequest> {
        self.seen.lock().unwrap().clone()
    }
}

/// `host:port` (a bracketed IPv6 address too), the port `default` when it has none.
fn host_port(s: &str, default: u16) -> Option<(String, u16)> {
    if let Some(rest) = s.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => default,
        };
        return Some((host.to_owned(), port));
    }
    match s.rsplit_once(':') {
        Some((host, port)) => Some((host.to_owned(), port.parse().ok()?)),
        None => Some((s.to_owned(), default)),
    }
}

/// `head` (a request's, up to its blank line) with `Connection: close` instead of its own
/// `Connection` / `Proxy-Connection` lines.
fn closing(head: &str) -> String {
    let mut out = String::with_capacity(head.len() + 20);
    for line in head.split("\r\n").filter(|l| !l.is_empty()) {
        let name = line.split(':').next().unwrap_or_default().trim();
        if name.eq_ignore_ascii_case("connection") || name.eq_ignore_ascii_case("proxy-connection")
        {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    out
}

async fn serve(
    mut conn: TcpStream,
    config: &HttpProxyConfig,
    seen: &Mutex<Vec<ProxyRequest>>,
) -> std::io::Result<()> {
    // The request's head (up to its blank line); what came after it is kept.
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
        let n = conn.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let rest = buf[end..].to_vec();
    let mut first = head.lines().next().unwrap_or_default().split(' ');
    let (method, target) = (
        first.next().unwrap_or_default().to_owned(),
        first.next().unwrap_or_default().to_owned(),
    );
    let tunnel = method.eq_ignore_ascii_case("CONNECT");
    let place = if tunnel {
        host_port(&target, 443)
    } else {
        target
            .strip_prefix("http://")
            .map(|t| t.split('/').next().unwrap_or_default())
            .and_then(|a| host_port(a, 80))
    };
    let Some((host, port)) = place else {
        return conn
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
            .await;
    };
    let ip = config
        .names
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(&host))
        .map(|(_, ip)| *ip);
    let moved = config
        .ports
        .iter()
        .find(|(p, _)| *p == port)
        .map(|(_, to)| *to);
    let server = match (moved, ip) {
        (Some(to), _) => TcpStream::connect(to).await,
        (None, Some(ip)) => TcpStream::connect(SocketAddr::new(ip, port)).await,
        (None, None) => TcpStream::connect((host.as_str(), port)).await,
    };
    let request = ProxyRequest {
        method: method.clone(),
        target: host,
        port,
        ok: server.is_ok(),
    };
    if let Some(f) = &config.on_request {
        f(&request);
    }
    seen.lock().unwrap().push(request);
    let Ok(mut server) = server else {
        return conn
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
            .await;
    };
    if tunnel {
        conn.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await?;
    } else {
        // The request goes on as it came (the lab server reads its absolute form), but closed after
        // its answer: one request per connection, each recorded (see the module's notes).
        server.write_all(closing(&head).as_bytes()).await?;
    }
    server.write_all(&rest).await?;
    let _ = tokio::io::copy_bidirectional(&mut conn, &mut server).await;
    Ok(())
}
