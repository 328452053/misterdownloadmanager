//! The helpers through the chosen network adapter (#35). yt-dlp, gallery-dl and the ffmpeg that
//! yt-dlp starts can't be held to an adapter themselves: yt-dlp's `--source-address` was seen not
//! to hold on Windows (#108: given an address without a route, it still connected from the
//! Ethernet adapter's), an address alone doesn't hold on Linux (it routes by destination, the weak
//! host model), and none of them can bind a device or an interface. So while an adapter is chosen
//! they are given this proxy (`--proxy`, and `HTTP_PROXY`… for what they start), and it opens
//! their connections through [`mdm_engine::net`], bound as MDM's own are, with the chosen DNS. The
//! same code holds them on Windows, Linux and macOS, IPv4 and IPv6: the binding is the engine's.
//!
//! - It listens on 127.0.0.1 only, on a port the system picks (no firewall asks about a socket
//!   that only this computer can reach), and wants a password of its own (Basic proxy
//!   authentication), so no other program uses it.
//! - It takes `CONNECT host:port` (HTTPS and anything else tunnelled) and plain `http://`
//!   requests (absolute form, sent on with `Connection: close`). Nothing else.
//! - It fails closed: while the adapter is down, or a host has no address of a family the adapter
//!   has, the helper is answered `502` with the reason and nothing is sent. When the route
//!   changes, every open connection is closed at once ([`Relay::route_changed`]); the app stops
//!   the downloads too, and starts them again through the new route.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use mdm_engine::{DnsChoice, Route};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// A request's or a response's head may be at most this long.
const HEAD_MAX: usize = 64 * 1024;
/// A helper that connected has this long to send its request.
const HEAD_TIME: Duration = Duration::from_secs(30);
/// How long each of a server's addresses may take to connect.
const CONNECT_TIME: Duration = Duration::from_secs(10);
/// The user name in the relay's address (any is taken: the password is what counts).
const USER: &str = "mdm";

/// Where a relay's connections go, read for each one: the network adapter's route and the DNS.
pub type Net = Arc<dyn Fn() -> (Route, DnsChoice) + Send + Sync>;

/// "No proxy/socks", direct first (#2730): the HTTP proxy (`http://host:port`) a connection to
/// `host:port` goes through instead of directly, read for each one. Only while no adapter holds
/// the connections.
#[derive(Clone)]
pub struct Fallback {
    /// The proxy now, without a direct try: its server gave no answer directly a moment ago.
    pub now: ProxyFor,
    /// The server gave no answer directly: it is noted, and the proxy to try (None: none, and
    /// the failure stands).
    pub failed: ProxyFor,
    /// The proxy gave no answer either: the server's note is dropped.
    pub proxy_failed: ForServer,
}

/// For a server (host, port): the proxy to go through, if any.
pub type ProxyFor = Arc<dyn Fn(&str, u16) -> Option<String> + Send + Sync>;

/// Something done for a server (host, port).
pub type ForServer = Arc<dyn Fn(&str, u16) + Send + Sync>;

/// A running relay; it stops when dropped.
pub struct Relay {
    addr: SocketAddr,
    secret: String,
    changed: watch::Sender<u64>,
    _rt: tokio::runtime::Runtime,
}

struct Inner {
    secret: String,
    net: Net,
    fallback: Option<Fallback>,
    changed: watch::Receiver<u64>,
}

impl Relay {
    /// A relay on 127.0.0.1 whose connections go through `net`, on a runtime of its own (the
    /// helpers are started from threads without one).
    pub fn start(net: Net) -> io::Result<Relay> {
        Relay::start_with(net, None)
    }

    /// [`Relay::start`], with a proxy that a connection getting no answer directly is tried
    /// through ([`Fallback`]).
    pub fn start_with(net: Net, fallback: Option<Fallback>) -> io::Result<Relay> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let mut bytes = [0u8; 18];
        aws_lc_rs::rand::fill(&mut bytes).map_err(|_| io::Error::other("no random numbers"))?;
        let secret = hex::encode(bytes);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("mdm-relay")
            .enable_all()
            .build()?;
        let listener = {
            let _in = rt.enter();
            TcpListener::from_std(listener)?
        };
        let (changed, rx) = watch::channel(0);
        let inner = Arc::new(Inner {
            secret: secret.clone(),
            net,
            fallback,
            changed: rx,
        });
        rt.spawn(accept(listener, inner));
        Ok(Relay {
            addr,
            secret,
            changed,
            _rt: rt,
        })
    }

    /// The proxy address to give a helper, its password in it.
    pub fn url(&self) -> String {
        format!("http://{USER}:{}@{}", self.secret, self.addr)
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The route changed: every open connection closes now (it was opened through the old one).
    pub fn route_changed(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }
}

async fn accept(listener: TcpListener, inner: Arc<Inner>) {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) if peer.ip().is_loopback() => {
                let inner = inner.clone();
                tokio::spawn(async move {
                    let _ = serve(stream, inner).await;
                });
            }
            Ok(_) => {}
            // Out of sockets for a moment: try again shortly.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

/// One helper's connection: its request, then the server's connection through the route, then
/// the bytes both ways until either side ends or the route changes.
async fn serve(mut client: TcpStream, inner: Arc<Inner>) -> io::Result<()> {
    let _ = client.set_nodelay(true);
    let mut changed = inner.changed.clone();
    changed.mark_unchanged();
    let mut buf = Vec::new();
    let head = match tokio::time::timeout(HEAD_TIME, read_head(&mut client, &mut buf)).await {
        Ok(Ok(Some(head))) => head,
        _ => return Ok(()),
    };
    let Some(req) = Request::parse(&head) else {
        return reply(&mut client, 400, "Bad Request").await;
    };
    if !req.authorized(&inner.secret) {
        return client
            .write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\n\
                  Proxy-Authenticate: Basic realm=\"MDM\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
    }
    let Some(target) = req.target() else {
        return reply(&mut client, 400, "Bad Request").await;
    };
    let (route, dns) = (inner.net)();
    // "No proxy/socks", direct first (#2730): never around a chosen adapter.
    let fallback = inner.fallback.as_ref().filter(|_| route.is_any());
    let (host, port) = (target.host.as_str(), target.port);
    let asked = &target;
    let through = |proxy: String| async move {
        let got = via(&proxy, asked).await;
        // Only a proxy that gave no answer at all drops the server's note (see `ProxyError`).
        if let Err(ProxyError::Silent(_)) = &got
            && let Some(f) = fallback
        {
            (f.proxy_failed)(host, port);
        }
        got.map_err(|e| e.why().to_owned())
    };
    // A server that gave no answer directly a moment ago goes through the proxy at once.
    let now = fallback.and_then(|f| (f.now)(host, port));
    let direct = now.is_none();
    let (mut server, forward_head) = match now {
        Some(proxy) => match through(proxy).await {
            Ok(s) => s,
            Err(why) => return reply(&mut client, 502, &why).await,
        },
        None => match open(&route, &dns, host, port).await {
            Ok(s) => (s, target.forward.clone()),
            // No answer directly: through the proxy, when there is one.
            Err(why) => match fallback.and_then(|f| (f.failed)(host, port)) {
                Some(proxy) => match through(proxy).await {
                    Ok(s) => s,
                    Err(also) => {
                        return reply(&mut client, 502, &format!("{why}; {also}")).await;
                    }
                },
                None => return reply(&mut client, 502, &why).await,
            },
        },
    };
    let _ = server.set_nodelay(true);
    let forward = match &forward_head {
        None => {
            client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await?;
            false
        }
        Some(head) => {
            server.write_all(head).await?;
            true
        }
    };
    // A direct connection the server cut before a byte of its answer (a reset where a network
    // drops what it filters, as TLS begins): its server is noted, so the helper's next try goes
    // through the proxy (#2730).
    let cut_early = {
        let fallback = fallback.filter(|_| direct).cloned();
        let (host, port) = (host.to_owned(), port);
        move |e: &io::Error| {
            if let Some(f) = &fallback
                && matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                )
            {
                let _ = (f.failed)(&host, port);
            }
        }
    };
    // What the helper sent after its head (the start of a body, or of TLS).
    server.write_all(&buf).await?;
    let (mut cr, mut cw) = client.into_split();
    let (mut sr, mut sw) = server.into_split();
    let up = async move {
        let _ = tokio::io::copy(&mut cr, &mut sw).await;
        let _ = sw.shutdown().await;
        // The helper is done sending; the answer may still be on its way.
        std::future::pending::<()>().await
    };
    let down = async move {
        if forward && let Err(e) = pass_response_head(&mut sr, &mut cw).await {
            cut_early(&e);
            return Err(e);
        }
        let mut first = vec![0u8; 16 * 1024];
        let n = match sr.read(&mut first).await {
            Ok(n) => n,
            Err(e) => {
                if !forward {
                    cut_early(&e);
                }
                return Err(e);
            }
        };
        cw.write_all(&first[..n]).await?;
        if n > 0 {
            tokio::io::copy(&mut sr, &mut cw).await?;
        }
        cw.shutdown().await
    };
    tokio::select! {
        _ = up => {}
        _ = down => {}
        // The route changed (or the relay stopped): this connection was held to the old one.
        _ = changed.changed() => {}
    }
    Ok(())
}

/// A connection to `host:port` through `route`, its name looked up with `dns` (as downloads'
/// are); else why not, for the helper's error.
async fn open(route: &Route, dns: &DnsChoice, host: &str, port: u16) -> Result<TcpStream, String> {
    let ips = mdm_engine::dns::lookup(dns, host, port, &[], route)
        .await
        .map_err(|e| e.to_string())?;
    let mut why = format!("{host} has no address");
    for ip in ips {
        let addr = SocketAddr::new(ip, port);
        match tokio::time::timeout(CONNECT_TIME, mdm_engine::net::tcp_connect(route, addr)).await {
            Ok(Ok(s)) => return Ok(s),
            Ok(Err(e)) => why = e.to_string(),
            Err(_) => why = format!("{addr} didn't answer"),
        }
    }
    Err(why)
}

/// Why a try through the system's proxy failed: the proxy gave no answer at all (`Silent`: a
/// proxy program that has quit), or it answered, or it is of a kind the relay can't use
/// (`Other`). Only a silent proxy drops its server's note (#2730): a proxy that works for MDM's
/// own downloads but not here mustn't send them back to a direct try that has no answer.
#[derive(Debug)]
enum ProxyError {
    Silent(String),
    Other(String),
}

impl ProxyError {
    fn why(&self) -> &str {
        match self {
            ProxyError::Silent(w) | ProxyError::Other(w) => w,
        }
    }
}

/// A connection to `target` through the system's proxy `proxy` (#2730), and the head to send
/// first (None: a tunnel, answered `200 Connection established`). An HTTP proxy tunnels a
/// `CONNECT` and takes a plain request in absolute form; a SOCKS5 proxy (`socks5://`,
/// `socks5h://`: a setup script's `SOCKS` / `SOCKS5`) connects to the name, and the plain request
/// goes on as it came.
async fn via(proxy: &str, target: &Target) -> Result<(TcpStream, Option<Vec<u8>>), ProxyError> {
    let at = url::Url::parse(proxy)
        .map_err(|_| ProxyError::Other(format!("the system's proxy {proxy} can't be read")))?;
    match at.scheme() {
        "http" => match &target.proxied {
            None => Ok((tunnel(&at, proxy, &target.host, target.port).await?, None)),
            Some(head) => Ok((connect_proxy(&at, proxy).await?, Some(head.clone()))),
        },
        "socks5" | "socks5h" => Ok((
            socks5(&at, proxy, &target.host, target.port).await?,
            target.forward.clone(),
        )),
        _ => Err(ProxyError::Other(format!(
            "the system's proxy {proxy} is of a kind video pages and galleries can't use"
        ))),
    }
}

/// A connection to the proxy at `at` (`proxy` as the setting says it, for the messages).
async fn connect_proxy(at: &url::Url, proxy: &str) -> Result<TcpStream, ProxyError> {
    let (Some(host), Some(port)) = (at.host_str(), at.port_or_known_default()) else {
        return Err(ProxyError::Other(format!(
            "the system's proxy {proxy} has no address"
        )));
    };
    let host = host.trim_matches(['[', ']']);
    tokio::time::timeout(CONNECT_TIME, TcpStream::connect((host, port)))
        .await
        .map_err(|_| ProxyError::Silent(format!("the system's proxy {proxy} didn't answer")))?
        .map_err(|e| ProxyError::Silent(format!("the system's proxy {proxy}: {e}")))
}

/// A tunnel to `host:port` through the HTTP proxy at `at`: its `CONNECT` answered with 200;
/// else why not.
async fn tunnel(
    at: &url::Url,
    proxy: &str,
    host: &str,
    port: u16,
) -> Result<TcpStream, ProxyError> {
    let mut s = connect_proxy(at, proxy).await?;
    let silent = |_| ProxyError::Silent(format!("the system's proxy {proxy} didn't answer"));
    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    s.write_all(format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n").as_bytes())
        .await
        .map_err(silent)?;
    let mut buf = Vec::new();
    let head = tokio::time::timeout(HEAD_TIME, read_head(&mut s, &mut buf))
        .await
        .map_err(|_| ProxyError::Silent(format!("the system's proxy {proxy} didn't answer")))?
        .map_err(silent)?
        .ok_or_else(|| {
            ProxyError::Silent(format!("the system's proxy {proxy} closed the connection"))
        })?;
    let status = std::str::from_utf8(&head)
        .ok()
        .and_then(|h| h.split(' ').nth(1))
        .unwrap_or_default()
        .to_owned();
    if status != "200" || !buf.is_empty() {
        return Err(ProxyError::Other(format!(
            "the system's proxy {proxy} answered {status}"
        )));
    }
    Ok(s)
}

/// A connection to `host:port` through the SOCKS5 proxy at `at` (RFC 1928; its user name and
/// password, RFC 1929, when the setting has them): the proxy is given the name to look up.
async fn socks5(
    at: &url::Url,
    proxy: &str,
    host: &str,
    port: u16,
) -> Result<TcpStream, ProxyError> {
    let mut s = connect_proxy(at, proxy).await?;
    let silent = || ProxyError::Silent(format!("the system's proxy {proxy} didn't answer"));
    let refused = |what: &str| ProxyError::Other(format!("the system's proxy {proxy} {what}"));
    let decode = |v: &str| {
        percent_encoding::percent_decode_str(v)
            .decode_utf8_lossy()
            .into_owned()
    };
    let login = (!at.username().is_empty()).then(|| {
        (
            decode(at.username()),
            decode(at.password().unwrap_or_default()),
        )
    });
    let hello = async {
        s.write_all(if login.is_some() {
            &[5, 2, 0, 2][..]
        } else {
            &[5, 1, 0][..]
        })
        .await?;
        let mut chosen = [0u8; 2];
        s.read_exact(&mut chosen).await?;
        Ok::<_, io::Error>(chosen)
    };
    let chosen = tokio::time::timeout(HEAD_TIME, hello)
        .await
        .map_err(|_| silent())?
        .map_err(|_| silent())?;
    match (chosen, &login) {
        ([5, 0], _) => {}
        ([5, 2], Some((user, pass))) if user.len() < 256 && pass.len() < 256 => {
            let mut m = vec![1, user.len() as u8];
            m.extend_from_slice(user.as_bytes());
            m.push(pass.len() as u8);
            m.extend_from_slice(pass.as_bytes());
            let mut ok = [0u8; 2];
            let sent = async {
                s.write_all(&m).await?;
                s.read_exact(&mut ok).await
            };
            tokio::time::timeout(HEAD_TIME, sent)
                .await
                .map_err(|_| silent())?
                .map_err(|_| silent())?;
            if ok[1] != 0 {
                return Err(refused("refused the login"));
            }
        }
        _ => return Err(refused("asks for a way to log in MDM doesn't have")),
    }
    let mut ask = vec![5, 1, 0];
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ask.push(1);
            ask.extend_from_slice(&ip.octets());
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            ask.push(4);
            ask.extend_from_slice(&ip.octets());
        }
        Err(_) if host.len() < 256 => {
            ask.push(3);
            ask.push(host.len() as u8);
            ask.extend_from_slice(host.as_bytes());
        }
        Err(_) => return Err(refused("can't be given a name this long")),
    }
    ask.extend_from_slice(&port.to_be_bytes());
    let answer = async {
        s.write_all(&ask).await?;
        let mut head = [0u8; 4];
        s.read_exact(&mut head).await?;
        // The address it bound: skipped.
        let rest = match head[3] {
            1 => 4 + 2,
            4 => 16 + 2,
            3 => {
                let mut n = [0u8; 1];
                s.read_exact(&mut n).await?;
                n[0] as usize + 2
            }
            _ => 0,
        };
        let mut skip = vec![0u8; rest];
        s.read_exact(&mut skip).await?;
        Ok::<_, io::Error>(head)
    };
    let head = tokio::time::timeout(HEAD_TIME, answer)
        .await
        .map_err(|_| silent())?
        .map_err(|_| silent())?;
    if head[0] != 5 || head[1] != 0 {
        return Err(refused(&format!(
            "couldn't reach {host}:{port} (SOCKS {})",
            head[1]
        )));
    }
    Ok(s)
}

/// An answer of the relay's own, then the connection closes. `why` becomes the reason phrase,
/// which is what yt-dlp shows ("Tunnel connection failed: 502 the network adapter … is not
/// connected").
async fn reply(client: &mut TcpStream, code: u16, why: &str) -> io::Result<()> {
    let why: String = why
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    let text = format!(
        "HTTP/1.1 {code} {why}\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{why}",
        why.len()
    );
    client.write_all(text.as_bytes()).await?;
    client.shutdown().await
}

/// The next head (up to and with its blank line) from `r`; what came after it stays in `buf`.
/// None: the stream ended first.
async fn read_head<R: AsyncRead + Unpin>(
    r: &mut R,
    buf: &mut Vec<u8>,
) -> io::Result<Option<Vec<u8>>> {
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = buf.split_off(end + 4);
            return Ok(Some(std::mem::replace(buf, rest)));
        }
        if buf.len() > HEAD_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "head too long"));
        }
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// A plain request's answer: its head goes to the helper with `Connection: close` (so the helper
/// doesn't send its next request, maybe for another server, down this connection), interim
/// answers (`100 Continue`) as they are, then the rest as it comes.
async fn pass_response_head<R, W>(sr: &mut R, cw: &mut W) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf = Vec::new();
    loop {
        let Some(head) = read_head(sr, &mut buf).await? else {
            break;
        };
        let code = std::str::from_utf8(&head)
            .ok()
            .and_then(|h| h.split(' ').nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(0);
        if (100..200).contains(&code) && code != 101 {
            cw.write_all(&head).await?;
            continue;
        }
        if code == 101 {
            cw.write_all(&head).await?;
        } else {
            cw.write_all(&closing(&head)).await?;
        }
        break;
    }
    cw.write_all(&buf).await
}

/// `head` without its connection headers, ending with `Connection: close`.
fn closing(head: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.trim_end_matches("\r\n").split("\r\n");
    let mut out = String::new();
    out.push_str(lines.next().unwrap_or_default());
    out.push_str("\r\n");
    for line in lines {
        let name = line.split(':').next().unwrap_or_default().trim();
        if ["connection", "keep-alive", "proxy-connection"]
            .iter()
            .any(|h| name.eq_ignore_ascii_case(h))
        {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    out.into_bytes()
}

/// A helper's request head.
struct Request {
    method: String,
    target: String,
    version: String,
    headers: Vec<(String, String)>,
}

/// Where a request goes: a tunnel (`forward` None) or a plain request sent on with this head;
/// `proxied`, that request's head for an HTTP proxy (absolute form).
struct Target {
    host: String,
    port: u16,
    forward: Option<Vec<u8>>,
    proxied: Option<Vec<u8>>,
}

impl Request {
    fn parse(head: &[u8]) -> Option<Request> {
        let text = std::str::from_utf8(head).ok()?;
        let mut lines = text.trim_end_matches("\r\n").split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target, version) = (first.next()?, first.next()?, first.next()?);
        if first.next().is_some() || !version.starts_with("HTTP/1.") {
            return None;
        }
        let mut headers = Vec::new();
        for line in lines {
            let (name, value) = line.split_once(':')?;
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
        Some(Request {
            method: method.to_owned(),
            target: target.to_owned(),
            version: version.to_owned(),
            headers,
        })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Whether it carries the relay's password (any user name).
    fn authorized(&self, secret: &str) -> bool {
        use base64::Engine;
        let Some(given) = self
            .header("proxy-authorization")
            .and_then(|v| v.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("basic"))
            .and_then(|(_, b64)| base64::engine::general_purpose::STANDARD.decode(b64).ok())
        else {
            return false;
        };
        let Some(at) = given.iter().position(|b| *b == b':') else {
            return false;
        };
        let pass = &given[at + 1..];
        // The same time for every wrong password of the right length.
        pass.len() == secret.len()
            && pass
                .iter()
                .zip(secret.as_bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    }

    /// Where it goes: `CONNECT host:port`, or an absolute `http://` address. Nothing else.
    fn target(&self) -> Option<Target> {
        if self.method.eq_ignore_ascii_case("CONNECT") {
            let (host, port) = split_host_port(&self.target)?;
            return Some(Target {
                host,
                port,
                forward: None,
                proxied: None,
            });
        }
        let url = url::Url::parse(&self.target).ok()?;
        if url.scheme() != "http" {
            return None;
        }
        let host = url.host_str()?.trim_matches(['[', ']']).to_owned();
        let port = url.port_or_known_default()?;
        let mut path = url.path().to_owned();
        if let Some(q) = url.query() {
            path.push('?');
            path.push_str(q);
        }
        let mut head = String::new();
        let mut has_host = false;
        for (name, value) in &self.headers {
            if [
                "proxy-authorization",
                "proxy-connection",
                "connection",
                "keep-alive",
            ]
            .iter()
            .any(|h| name.eq_ignore_ascii_case(h))
            {
                continue;
            }
            has_host |= name.eq_ignore_ascii_case("host");
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if !has_host {
            let authority = &url[url::Position::BeforeHost..url::Position::AfterPort];
            head.push_str(&format!("Host: {authority}\r\n"));
        }
        head.push_str("Connection: close\r\n\r\n");
        let mut absolute = url.clone();
        let _ = absolute.set_username("");
        let _ = absolute.set_password(None);
        absolute.set_fragment(None);
        Some(Target {
            host,
            port,
            forward: Some(
                format!("{} {path} {}\r\n{head}", self.method, self.version).into_bytes(),
            ),
            proxied: Some(
                format!("{} {absolute} {}\r\n{head}", self.method, self.version).into_bytes(),
            ),
        })
    }
}

/// `host:port` or `[v6]:port`; the port is required.
fn split_host_port(s: &str) -> Option<(String, u16)> {
    let (host, port) = s.rsplit_once(':')?;
    let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
    let host = host.trim_matches(['[', ']']);
    if host.is_empty() || host.contains(['/', ' ', '@']) {
        return None;
    }
    Some((host.to_owned(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_read_and_rewritten() {
        let r = Request::parse(
            b"GET http://files.test:8080/a/b?c=1 HTTP/1.1\r\nHost: files.test:8080\r\n\
              Proxy-Authorization: Basic bWRtOnNlY3JldA==\r\nProxy-Connection: keep-alive\r\n\
              Connection: keep-alive\r\nRange: bytes=0-\r\n\r\n",
        )
        .unwrap();
        assert!(r.authorized("secret"));
        assert!(!r.authorized("secreT"));
        assert!(!r.authorized("secre"));
        let t = r.target().unwrap();
        assert_eq!((t.host.as_str(), t.port), ("files.test", 8080));
        let head = String::from_utf8(t.forward.unwrap()).unwrap();
        assert_eq!(
            head,
            "GET /a/b?c=1 HTTP/1.1\r\nHost: files.test:8080\r\nRange: bytes=0-\r\n\
             Connection: close\r\n\r\n",
            "the password never goes on"
        );
        let c = Request::parse(b"CONNECT [2001:db8::1]:443 HTTP/1.1\r\n\r\n").unwrap();
        let t = c.target().unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.forward),
            ("2001:db8::1", 443, None)
        );
        assert!(!c.authorized("secret"), "no password, no relay");
        // Only CONNECT and absolute http:// addresses.
        for bad in [
            &b"GET /index.html HTTP/1.1\r\n\r\n"[..],
            b"GET https://x.test/ HTTP/1.1\r\n\r\n",
            b"GET ftp://x.test/f HTTP/1.1\r\n\r\n",
            b"CONNECT x.test HTTP/1.1\r\n\r\n",
            b"CONNECT x.test:0 HTTP/1.1\r\n\r\n",
        ] {
            assert!(
                Request::parse(bad).and_then(|r| r.target()).is_none(),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        assert!(Request::parse(b"GET / HTTP/2\r\n\r\n").is_none());
    }

    #[test]
    fn answers_say_connection_close() {
        let h = closing(b"HTTP/1.1 200 OK\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\nContent-Length: 3\r\n\r\n");
        assert_eq!(
            String::from_utf8(h).unwrap(),
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n"
        );
    }
}
