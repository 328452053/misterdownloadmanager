//! Options → Proxy / Socks → Network adapter (#35): every connection MDM opens goes out through
//! the chosen adapter (a VPN's, usually), or not at all.
//!
//! A socket bound to the adapter before it connects can't leave through another one: the
//! operating system refuses to send its packets elsewhere. Binding therefore *is* the kill
//! switch, and it fails closed: when the adapter is gone, has lost its address, or has no route
//! to a server, the connection fails instead of taking the normal one.
//!
//! - **Windows** binds the adapter's own address (`local_address`). From Vista on, Windows uses
//!   the strong host model: a packet with an adapter's source address only leaves through that
//!   adapter. hyper (under reqwest) binds one address only, so a client bound to an IPv4 address
//!   must never be handed an IPv6 one (it would bind `[::]` and take the normal route): the
//!   resolver keeps only the bound family, and IP literals in addresses, proxies and redirects are
//!   checked ([`Binding::allows`]).
//! - **Linux** binds the device (`SO_BINDTODEVICE`, allowed without privileges since Linux 5.7).
//!   An address alone would not be enough there: Linux routes by destination (weak host model), so
//!   a packet with the VPN's address could still leave through the Ethernet adapter.
//! - **macOS** binds the interface index (`IP_BOUND_IF` / `IPV6_BOUND_IF`).
//!
//! Connections to this computer itself (127.0.0.0/8, ::1) are never bound: they don't leave it,
//! and binding them fails. A proxy on this computer therefore carries downloads unbound; where
//! its traffic goes is up to it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// How MDM's connections leave this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Route {
    /// No adapter chosen: the system decides (the default).
    #[default]
    Any,
    /// Through this adapter only.
    Bound(Arc<Binding>),
    /// An adapter is chosen but it isn't there or has no address: nothing may connect.
    Down { label: String },
}

/// The chosen adapter as it is now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Binding {
    /// Its name as the system shows it ("Ethernet", "ProtonVPN", "wg0"), for messages.
    pub label: String,
    /// The system's name for it: what Linux binds (`wg0`).
    pub name: String,
    /// Its interface index: what macOS binds.
    pub index: u32,
    pub v4: Option<Ipv4Addr>,
    pub v6: Option<Ipv6Addr>,
    /// Tests only: bind connections to this computer too (they are otherwise left unbound).
    #[doc(hidden)]
    pub loopback_too: bool,
}

impl Route {
    pub fn is_any(&self) -> bool {
        matches!(self, Route::Any)
    }

    /// The adapter's name, when one is chosen.
    pub fn label(&self) -> Option<&str> {
        match self {
            Route::Any => None,
            Route::Bound(b) => Some(&b.label),
            Route::Down { label } => Some(label),
        }
    }

    /// Whether a connection to `ip` may be opened (bound, or to this computer); else why not.
    pub fn check(&self, ip: IpAddr) -> Result<(), NetError> {
        match self {
            Route::Any => Ok(()),
            Route::Down { label } => Err(NetError::Down {
                label: label.clone(),
            }),
            Route::Bound(b) if b.allows(ip) => Ok(()),
            Route::Bound(b) => Err(NetError::Family {
                label: b.label.clone(),
                ip,
            }),
        }
    }

    /// `ips` without the addresses this route can't reach (the other IP family).
    pub fn keep(&self, ips: Vec<IpAddr>) -> Vec<IpAddr> {
        match self {
            Route::Bound(b) => ips.into_iter().filter(|ip| b.allows(*ip)).collect(),
            _ => ips,
        }
    }
}

impl Binding {
    /// Whether a connection to `dst` can go through this adapter: a connection to this computer
    /// always can (it isn't bound); otherwise the adapter needs an address of `dst`'s family.
    /// On Windows only the family that is bound counts (see the module's notes).
    pub fn allows(&self, dst: IpAddr) -> bool {
        if self.exempt(dst) {
            return true;
        }
        if cfg!(windows) {
            return self
                .windows_local()
                .is_some_and(|l| l.is_ipv4() == dst.is_ipv4());
        }
        match dst {
            IpAddr::V4(_) => self.v4.is_some(),
            IpAddr::V6(_) => self.v6.is_some(),
        }
    }

    /// A connection to this computer, left unbound.
    fn exempt(&self, dst: IpAddr) -> bool {
        dst.is_loopback() && !self.loopback_too
    }

    /// The one address a Windows client binds: IPv4 when the adapter has one.
    pub(crate) fn windows_local(&self) -> Option<IpAddr> {
        self.v4.map(IpAddr::V4).or(self.v6.map(IpAddr::V6))
    }

    /// Bind `socket` (not yet connected) so that it can only reach `dst` through this adapter.
    fn pin(&self, socket: &socket2::Socket, dst: SocketAddr) -> std::io::Result<()> {
        // Windows: the strong host model makes the source address enough.
        #[cfg(windows)]
        {
            let local = match dst {
                SocketAddr::V4(_) => self.v4.map(IpAddr::V4),
                SocketAddr::V6(_) => self.v6.map(IpAddr::V6),
            }
            .ok_or_else(|| std::io::Error::other("no address of that family"))?;
            socket.bind(&SocketAddr::new(local, 0).into())
        }
        // Linux: the device itself (an address alone would not hold, see the module's notes).
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let _ = dst;
            socket.bind_device(Some(self.name.as_bytes()))
        }
        // macOS: the interface by index.
        #[cfg(target_os = "macos")]
        {
            let index = std::num::NonZeroU32::new(self.index)
                .ok_or_else(|| std::io::Error::other("no interface index"))?;
            match dst {
                SocketAddr::V4(_) => socket.bind_device_by_index_v4(Some(index)),
                SocketAddr::V6(_) => socket.bind_device_by_index_v6(Some(index)),
            }
        }
        // Elsewhere there is no way to hold a socket to an adapter that MDM knows of: refuse.
        #[cfg(not(any(
            windows,
            target_os = "linux",
            target_os = "android",
            target_os = "macos"
        )))]
        {
            let _ = (socket, dst);
            Err(std::io::Error::other(
                "binding to an adapter isn't supported on this system",
            ))
        }
    }
}

/// Why a connection was not opened.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NetError {
    #[error("the network adapter {label} is not connected")]
    Down { label: String },
    #[error("{ip} can't be reached through {label}: it has no address of that kind (IPv4 or IPv6)")]
    Family { label: String, ip: IpAddr },
    /// A server on this computer redirected elsewhere: that connection would not be bound.
    #[error(
        "a server on this computer sent the download elsewhere, which would not go through {label}"
    )]
    Unbound { label: String },
    /// `what` can't be held to an adapter yet: refused rather than sent around it.
    #[error("{what} can't go through a chosen network adapter ({label}) yet")]
    NotSupported { label: String, what: String },
}

/// Whether `url` may be fetched through `route`: an IP address in it must be of a family the
/// adapter can reach (a host name is checked by the resolver).
pub fn check_url(route: &Route, url: &url::Url) -> Result<(), NetError> {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => route.check(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => route.check(IpAddr::V6(ip)),
        _ => match route {
            Route::Down { label } => Err(NetError::Down {
                label: label.clone(),
            }),
            _ => Ok(()),
        },
    }
}

/// The system's proxy for `url`; None: straight to the server.
///
/// On Windows, Windows' own settings only (Settings → Network → Proxy: the manual proxy and the
/// addresses it skips), as browsers and other download managers read them. The `HTTP_PROXY`,
/// `HTTPS_PROXY` and `ALL_PROXY` variables are left out there: one left behind by a proxy that
/// no longer runs turned every download away while the browser downloaded the same files
/// (#2228). On Linux and macOS, those variables and macOS' settings, as reqwest reads them.
pub fn system_proxy(url: &url::Url) -> Option<String> {
    let uri: http::Uri = url.as_str().parse().ok()?;
    let matcher = match test_system_proxy() {
        TestProxy::Set(Some(server)) => hyper_util::client::proxy::matcher::Matcher::builder()
            .http(server.clone())
            .https(server)
            .build(),
        TestProxy::Set(None) => return None,
        TestProxy::Unread | TestProxy::Systems => system_matcher(),
    };
    matcher.intercept(&uri).map(|i| i.uri().to_string())
}

/// The system's proxy as a test sets it instead of the system's own settings, so a test never
/// changes the computer's settings: [`set_test_system_proxy`] in a test, or
/// `MDM_TEST_SYSTEM_PROXY=http://127.0.0.1:PORT` (read once; `none`: no proxy at all) for a test
/// copy of MDM.
#[derive(Clone)]
enum TestProxy {
    Unread,
    /// The system's own settings.
    Systems,
    /// This proxy (None: none at all).
    Set(Option<String>),
}

static TEST_SYSTEM_PROXY: std::sync::RwLock<TestProxy> = std::sync::RwLock::new(TestProxy::Unread);

fn test_system_proxy() -> TestProxy {
    let now = TEST_SYSTEM_PROXY.read().unwrap().clone();
    if !matches!(now, TestProxy::Unread) {
        return now;
    }
    let read = match std::env::var("MDM_TEST_SYSTEM_PROXY") {
        Ok(s) if s.trim().eq_ignore_ascii_case("none") => TestProxy::Set(None),
        Ok(s) if !s.trim().is_empty() => TestProxy::Set(Some(s.trim().to_owned())),
        _ => TestProxy::Systems,
    };
    *TEST_SYSTEM_PROXY.write().unwrap() = read.clone();
    read
}

/// Tests: the system's proxy is `server` (None: none at all), whatever the computer's settings.
#[doc(hidden)]
pub fn set_test_system_proxy(server: Option<&str>) {
    *TEST_SYSTEM_PROXY.write().unwrap() = TestProxy::Set(server.map(str::to_owned));
}

/// Tests: the system's proxy is the computer's own again (or `MDM_TEST_SYSTEM_PROXY`'s), after
/// [`set_test_system_proxy`].
#[doc(hidden)]
pub fn clear_test_system_proxy() {
    *TEST_SYSTEM_PROXY.write().unwrap() = TestProxy::Unread;
}

/// How long a server that got no answer directly goes through the system's proxy at once,
/// under "No proxy/socks", direct first ([`Proxy::DirectFirst`](crate::Proxy::DirectFirst)).
const DIRECT_FAILED_FOR: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// [`DIRECT_FAILED_FOR`], or a test's shorter time ([`set_test_direct_failed_for`]), in ms.
static DIRECT_FAILED_FOR_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(DIRECT_FAILED_FOR.as_millis() as u64);

fn direct_failed_for() -> std::time::Duration {
    static FROM_ENV: std::sync::Once = std::sync::Once::new();
    FROM_ENV.call_once(|| {
        if let Some(ms) = std::env::var("MDM_TEST_DIRECT_FAILED_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
        {
            DIRECT_FAILED_FOR_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
        }
    });
    std::time::Duration::from_millis(
        DIRECT_FAILED_FOR_MS.load(std::sync::atomic::Ordering::Relaxed),
    )
}

/// Tests: how long a server that got no answer directly goes through the system's proxy (a
/// shortened clock). `MDM_TEST_DIRECT_FAILED_MS` does the same for a test copy of MDM.
#[doc(hidden)]
pub fn set_test_direct_failed_for(time: std::time::Duration) {
    DIRECT_FAILED_FOR_MS.store(
        time.as_millis() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// The servers (`host:port`) that got no answer directly, and when (#2730).
static DIRECT_FAILED: std::sync::Mutex<Vec<(String, std::time::Instant)>> =
    std::sync::Mutex::new(Vec::new());

fn server_key(url: &url::Url) -> Option<String> {
    Some(format!(
        "{}:{}",
        url.host_str()?
            .trim_matches(['[', ']'])
            .to_ascii_lowercase(),
        url.port_or_known_default()?
    ))
}

/// What "Use system settings" is for a [`Proxy::DirectFirst`](crate::Proxy::DirectFirst)
/// setting: the system's setup script when it has one (`Proxy::Pac`), else its proxy settings
/// (`Proxy::System`). None: another setting.
fn systems_choice(proxy: &crate::Proxy) -> Option<crate::Proxy> {
    match proxy {
        crate::Proxy::DirectFirst {
            script: Some(script),
        } => Some(crate::Proxy::Pac {
            script: script.clone(),
        }),
        crate::Proxy::DirectFirst { script: None } => Some(crate::Proxy::System),
        _ => None,
    }
}

/// The proxy `choice` (the system's settings, or its setup script) gives `url`: a script's
/// first proxy (a `DIRECT` before it says to try directly first, which was done); its settings'
/// when the script doesn't run. None: straight to the server.
fn through(choice: &crate::Proxy, url: &url::Url) -> Option<String> {
    match choice {
        crate::Proxy::Pac { script } => match crate::pac::routes(script, url) {
            Ok(routes) => routes.into_iter().find_map(|r| match r {
                crate::pac::Route::Proxy(p) => Some(p),
                crate::pac::Route::Direct => None,
            }),
            Err(_) => system_proxy(url),
        },
        _ => system_proxy(url),
    }
}

/// The proxy `url` would be tried through under `proxy` once it got no answer directly:
/// "Use system settings"' proxy for it, its setup script included (#2730). None: none, or not
/// "No proxy/socks", direct first.
pub fn fallback_proxy(proxy: &crate::Proxy, url: &url::Url) -> Option<String> {
    through(&systems_choice(proxy)?, url)
}

/// `url`'s server got no answer directly under [`Proxy::DirectFirst`](crate::Proxy::DirectFirst)
/// (#2730): its connections go through the system's proxy for a while
/// ([`DIRECT_FAILED_FOR`]). Whether there is a system's proxy for it to go through (else nothing
/// is noted, and the failure stands).
pub fn direct_failed(proxy: &crate::Proxy, url: &url::Url) -> bool {
    let (Some(key), Some(_)) = (server_key(url), fallback_proxy(proxy, url)) else {
        return false;
    };
    let mut failed = DIRECT_FAILED.lock().unwrap();
    let keep = direct_failed_for();
    failed.retain(|(k, at)| *k != key && at.elapsed() < keep);
    failed.push((key, std::time::Instant::now()));
    true
}

/// `url`'s server gave no answer through the system's proxy either (a proxy program that has
/// quit leaves the setting on): its note is dropped, so its next try is direct again rather
/// than stuck on a proxy that doesn't answer (#2730).
pub fn proxy_failed(url: &url::Url) {
    if let Some(key) = server_key(url) {
        DIRECT_FAILED.lock().unwrap().retain(|(k, _)| *k != key);
    }
}

/// Whether `url`'s server got no answer directly a moment ago ([`direct_failed`]).
pub fn noted(url: &url::Url) -> bool {
    let keep = direct_failed_for();
    server_key(url).is_some_and(|key| {
        DIRECT_FAILED
            .lock()
            .unwrap()
            .iter()
            .any(|(k, at)| *k == key && at.elapsed() < keep)
    })
}

/// The proxy `url` goes through now under `proxy`: "Use system settings"' route for it when
/// `proxy` is "No proxy/socks", direct first, and its server gave no answer directly a moment ago
/// ([`direct_failed`]); else none (#2730). Asked for each request, so each redirect's hop and each
/// server is decided by its own address.
pub fn fallback_now(proxy: &crate::Proxy, url: &url::Url) -> Option<String> {
    if !noted(url) {
        return None;
    }
    fallback_proxy(proxy, url)
}

/// The proxy a client for `url` uses under `proxy`: [`Proxy::DirectFirst`](crate::Proxy) is
/// "Use system settings" for a server that got no answer directly a moment ago
/// ([`direct_failed`]), else no proxy; any other setting is itself. With a setup script, its
/// proxy for `url` (a `DIRECT` before it was the direct try), as one proxy for the client.
pub fn direct_first(proxy: &crate::Proxy, url: &url::Url) -> crate::Proxy {
    match systems_choice(proxy) {
        None => proxy.clone(),
        Some(crate::Proxy::System) if noted(url) => crate::Proxy::System,
        Some(choice) if noted(url) => match through(&choice, url) {
            Some(through) => crate::Proxy::Manual {
                url: through,
                login: None,
                http: true,
                https: true,
            },
            None => crate::Proxy::None,
        },
        Some(_) => crate::Proxy::None,
    }
}

/// `builder` for MDM's own requests outside the downloads' clients (#2730): under "No
/// proxy/socks", direct first, each request directly, or through "Use system settings"' route
/// when its server gave no answer directly a moment ago ([`fallback_now`], each redirect's hop by
/// its own address); under "No proxy/socks" with the browser's box unticked (`Direct`), no proxy
/// at all; under any other setting the system's proxy, as these requests always went.
pub fn own_proxy(builder: reqwest::ClientBuilder, proxy: &crate::Proxy) -> reqwest::ClientBuilder {
    match proxy {
        crate::Proxy::DirectFirst { .. } => {
            let setting = proxy.clone();
            builder
                .no_proxy()
                .proxy(reqwest::Proxy::custom(move |u| fallback_now(&setting, u)))
        }
        crate::Proxy::Direct => builder.no_proxy(),
        _ => with_system_proxy(builder),
    }
}

/// The address of the request that got no answer in `e`, when the error says it (#2730: the
/// server to try through the proxy, which may be a service's rather than the file's).
pub fn no_answer_at(e: &crate::Error) -> Option<url::Url> {
    match e {
        crate::Error::Http(h) => h.url().cloned(),
        _ => None,
    }
}

/// Whether `e` says the server gave no answer at all: its name not found, the connection
/// refused, cut, unreachable or not answered in time (what a proxy may get around, #2730).
pub fn no_answer(e: &crate::Error) -> bool {
    crate::fault::of_engine(e).is_some_and(gives_no_answer)
}

/// Whether a failure of kind `f` is a server that gave no answer at all ([`no_answer`]).
pub fn gives_no_answer(f: crate::fault::Fault) -> bool {
    use crate::fault::Fault as F;
    matches!(
        f,
        F::NoSuchHost | F::Refused | F::Reset | F::Unreachable | F::TimedOut
    )
}

#[cfg(not(windows))]
fn system_matcher() -> hyper_util::client::proxy::matcher::Matcher {
    hyper_util::client::proxy::matcher::Matcher::from_system()
}

#[cfg(windows)]
fn system_matcher() -> hyper_util::client::proxy::matcher::Matcher {
    let settings = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok();
    let get = |name: &str| settings.as_ref()?.get_string(name).ok();
    let on = settings
        .as_ref()
        .and_then(|s| s.get_u32("ProxyEnable").ok())
        .is_some_and(|v| v != 0);
    windows_matcher(
        on.then(|| get("ProxyServer")).flatten().as_deref(),
        get("ProxyOverride").as_deref(),
    )
}

/// The matcher for Windows' manual proxy: `server` is its `ProxyServer` value (None: off) and
/// `bypass` its `ProxyOverride`, read as hyper-util reads them, the environment left out.
#[cfg(any(windows, test))]
fn windows_matcher(
    server: Option<&str>,
    bypass: Option<&str>,
) -> hyper_util::client::proxy::matcher::Matcher {
    let builder = hyper_util::client::proxy::matcher::Matcher::builder();
    let Some(server) = server.map(str::trim).filter(|s| !s.is_empty()) else {
        return builder.build();
    };
    builder
        .http(server.to_owned())
        .https(server.to_owned())
        .no(bypass.map(windows_bypass).unwrap_or_default())
        .build()
}

/// Windows' `ProxyOverride` (`a.example;*.b.example;10.*;<local>`) as a `NO_PROXY` list: `*.`
/// dropped (a domain covers its names), `10.*` made `10.0.0.0/8`.
#[cfg(any(windows, test))]
fn windows_bypass(value: &str) -> String {
    let cidr = |entry: &str| -> Option<String> {
        let parts: Vec<&str> = entry.split('.').collect();
        let wild = parts.iter().position(|p| *p == "*")?;
        if wild == 0 || wild > 3 || parts[wild..].iter().any(|p| *p != "*") {
            return None;
        }
        let mut octets = [0u8; 4];
        for (i, p) in parts[..wild].iter().enumerate() {
            octets[i] = p.parse().ok()?;
        }
        let [a, b, c, d] = octets;
        Some(format!("{a}.{b}.{c}.{d}/{}", wild * 8))
    };
    value
        .split(';')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(|e| cidr(e).unwrap_or_else(|| e.to_owned()))
        .collect::<Vec<_>>()
        .join(",")
        .replace("*.", "")
}

/// `builder` going through the system's proxy as [`system_proxy`] finds it, for every address
/// the client asks (its redirects too). On Linux and macOS that is reqwest's default; on
/// Windows reqwest's default would take the environment's variables too (#2228).
pub fn with_system_proxy(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    #[cfg(windows)]
    {
        builder
            .no_proxy()
            .proxy(reqwest::Proxy::custom(system_proxy))
    }
    // A test's system proxy (`set_test_system_proxy`) is the one there too.
    #[cfg(not(windows))]
    {
        if matches!(test_system_proxy(), TestProxy::Set(_)) {
            builder
                .no_proxy()
                .proxy(reqwest::Proxy::custom(system_proxy))
        } else {
            builder
        }
    }
}

/// `builder` with its connections held to `route`: a reqwest client anywhere in MDM goes through
/// this. `Route::Down` refuses to build one. `to_this_computer`: every connection the client
/// makes goes to this computer (a local server, or a proxy on it), which isn't bound. On a
/// system without certificates, its secure connections fail saying so (crate::tls, #264).
pub fn bind_client(
    builder: reqwest::ClientBuilder,
    route: &Route,
    to_this_computer: bool,
) -> Result<reqwest::ClientBuilder, NetError> {
    let builder = crate::tls::configure(builder);
    bind_route(builder, route, to_this_computer)
}

/// Bind `builder` to `route` without altering its TLS configuration.
pub(crate) fn bind_route(
    builder: reqwest::ClientBuilder,
    route: &Route,
    to_this_computer: bool,
) -> Result<reqwest::ClientBuilder, NetError> {
    match route {
        Route::Any => Ok(builder),
        Route::Down { label } => Err(NetError::Down {
            label: label.clone(),
        }),
        Route::Bound(_) if to_this_computer => Ok(builder),
        Route::Bound(b) => {
            #[cfg(windows)]
            {
                Ok(builder.local_address(b.windows_local()))
            }
            #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
            {
                Ok(builder.interface(&b.name))
            }
            #[cfg(not(any(
                windows,
                target_os = "linux",
                target_os = "android",
                target_os = "macos"
            )))]
            {
                let _ = builder;
                Err(NetError::Down {
                    label: b.label.clone(),
                })
            }
        }
    }
}

/// A client builder for MDM's own requests to `url`'s server (release lists, the update check),
/// with the chosen DNS and adapter as downloads have them, and the system's proxy
/// ([`with_system_proxy`]); under "No proxy/socks", direct first (`proxy`), directly first
/// ([`own_proxy`], #2730). With an adapter chosen, the system's proxy is looked up now and
/// checked; one on this computer carries the requests unbound.
pub fn client_builder(
    dns: &crate::dns::DnsChoice,
    route: &Route,
    url: &str,
    proxy: &crate::Proxy,
) -> Result<reqwest::ClientBuilder, NetError> {
    let builder = reqwest::Client::builder().dns_resolver(crate::dns::client_resolver(dns, route));
    if route.is_any() {
        return Ok(own_proxy(builder, proxy));
    }
    let url = url::Url::parse(url).map_err(|_| NetError::Down {
        label: route.label().unwrap_or_default().to_owned(),
    })?;
    check_url(route, &url)?;
    let (builder, local) = match system_proxy(&url) {
        Some(p) => {
            let host = url::Url::parse(&p)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
                route.check(ip)?;
            }
            match reqwest::Proxy::all(&p) {
                Ok(proxy) => (builder.no_proxy().proxy(proxy), is_this_computer(&host)),
                Err(_) => (builder.no_proxy(), false),
            }
        }
        None => (builder.no_proxy(), false),
    };
    bind_client(
        builder,
        route,
        local || is_this_computer(url.host_str().unwrap_or("")),
    )
}

/// A TCP connection to `addr` through `route` (FTP, DNS, the address race).
pub async fn tcp_connect(
    route: &Route,
    addr: SocketAddr,
) -> std::io::Result<tokio::net::TcpStream> {
    let refused = |e: NetError| std::io::Error::new(std::io::ErrorKind::NetworkUnreachable, e);
    route.check(addr.ip()).map_err(refused)?;
    let b = match route {
        Route::Bound(b) if !b.exempt(addr.ip()) => b,
        _ => return tokio::net::TcpStream::connect(addr).await,
    };
    let socket = socket2::Socket::new(
        socket2::Domain::for_address(addr),
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    b.pin(&socket, addr)?;
    socket.set_nonblocking(true)?;
    let socket = tokio::net::TcpSocket::from_std_stream(socket.into());
    socket.connect(addr).await
}

/// [`tcp_connect`] for code without a runtime (a reachability check), within `timeout`.
pub fn tcp_connect_blocking(
    route: &Route,
    addr: SocketAddr,
    timeout: Duration,
) -> std::io::Result<std::net::TcpStream> {
    let refused = |e: NetError| std::io::Error::new(std::io::ErrorKind::NetworkUnreachable, e);
    route.check(addr.ip()).map_err(refused)?;
    let socket = socket2::Socket::new(
        socket2::Domain::for_address(addr),
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    if let Route::Bound(b) = route
        && !b.exempt(addr.ip())
    {
        b.pin(&socket, addr)?;
    }
    socket.connect_timeout(&addr.into(), timeout)?;
    Ok(socket.into())
}

/// An adapter of this computer, as [`adapters`] lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// Windows: the name shown in Network Connections ("Ethernet", "ProtonVPN"); Linux and
    /// macOS: the interface's name ("wg0", "utun4").
    pub name: String,
    pub index: u32,
    /// Its addresses that can reach other computers (no link-local 169.254.x.x or fe80::).
    pub v4: Vec<Ipv4Addr>,
    pub v6: Vec<Ipv6Addr>,
    /// Link-local addresses (only a computer on the same cable answers them).
    pub local_only: Vec<IpAddr>,
}

/// The computer's network adapters (this computer's own loopback left out), in the system's
/// order. Adapters without any address are listed too: a VPN that is off.
pub fn adapters() -> Vec<Adapter> {
    use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
    let mut out: Vec<Adapter> = Vec::new();
    for nic in NetworkInterface::show().unwrap_or_default() {
        if nic.internal {
            continue;
        }
        // Linux lists an interface once per address: gather them.
        let at = match out.iter().position(|a| a.name == nic.name) {
            Some(i) => i,
            None => {
                out.push(Adapter {
                    name: nic.name.clone(),
                    index: nic.index,
                    v4: Vec::new(),
                    v6: Vec::new(),
                    local_only: Vec::new(),
                });
                out.len() - 1
            }
        };
        let a = &mut out[at];
        for addr in &nic.addr {
            match addr {
                Addr::V4(v) if v.ip.is_loopback() || v.ip.is_unspecified() => {}
                Addr::V4(v) if v.ip.is_link_local() => a.local_only.push(IpAddr::V4(v.ip)),
                Addr::V4(v) => a.v4.push(v.ip),
                Addr::V6(v) if v.ip.is_loopback() || v.ip.is_unspecified() => {}
                Addr::V6(v) if v.ip.is_unicast_link_local() => a.local_only.push(IpAddr::V6(v.ip)),
                Addr::V6(v) => a.v6.push(v.ip),
            }
        }
    }
    out
}

/// The route for the adapter chosen as `choice`: "" is any; else an adapter's name (any case),
/// or one of its addresses (that address is bound, even a link-local one). A choice that isn't
/// there, or has no address, is `Down`: it never becomes `Any`.
pub fn route_for(choice: &str, adapters: &[Adapter]) -> Route {
    let choice = choice.trim();
    if choice.is_empty() {
        return Route::Any;
    }
    let down = || Route::Down {
        label: choice.to_owned(),
    };
    if let Ok(ip) = choice.parse::<IpAddr>() {
        let Some(a) = adapters.iter().find(|a| {
            a.v4.iter().any(|v| IpAddr::V4(*v) == ip)
                || a.v6.iter().any(|v| IpAddr::V6(*v) == ip)
                || a.local_only.contains(&ip)
        }) else {
            return down();
        };
        let (v4, v6) = match ip {
            IpAddr::V4(v) => (Some(v), None),
            IpAddr::V6(v) => (None, Some(v)),
        };
        return Route::Bound(Arc::new(Binding {
            label: format!("{} ({ip})", a.name),
            name: a.name.clone(),
            index: a.index,
            v4,
            v6,
            loopback_too: false,
        }));
    }
    let Some(a) = adapters
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(choice))
    else {
        return down();
    };
    if a.v4.is_empty() && a.v6.is_empty() {
        return Route::Down {
            label: a.name.clone(),
        };
    }
    Route::Bound(Arc::new(Binding {
        label: a.name.clone(),
        name: a.name.clone(),
        index: a.index,
        v4: a.v4.first().copied(),
        // Prefer a global address to a unique-local one (fd00::/8, used inside VPNs too).
        v6: a
            .v6
            .iter()
            .find(|v| !v.is_unique_local())
            .or(a.v6.first())
            .copied(),
        loopback_too: false,
    }))
}

/// Whether a host (from a URL or a proxy address) is this computer.
pub fn is_this_computer(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The system's answer to "which of my addresses would a connection to `dst` leave from",
/// installed by the app (Windows: GetBestRoute2, in its win32.rs).
static SOURCE: OnceLock<fn(IpAddr) -> Option<IpAddr>> = OnceLock::new();

/// Install the system's source-address lookup (see [`source_address`]).
pub fn set_source_lookup(f: fn(IpAddr) -> Option<IpAddr>) {
    let _ = SOURCE.set(f);
}

/// The address a connection to `dst` would leave from (PAC's `myIpAddress`). Nothing is sent, and
/// on Windows no socket is opened: a UDP socket there is a listening socket to the firewall, which
/// would ask the user about MDM.
pub fn source_address(dst: IpAddr) -> Option<IpAddr> {
    if let Some(f) = SOURCE.get() {
        return f(dst);
    }
    // Linux and macOS: a UDP socket "connected" to `dst` (no packet goes out; their firewalls
    // don't ask about it) tells the system's choice.
    #[cfg(not(windows))]
    {
        let unspecified: SocketAddr = match dst {
            IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
        };
        if let Ok(ip) = std::net::UdpSocket::bind(unspecified)
            .and_then(|s| s.connect((dst, 9)).map(|_| s))
            .and_then(|s| s.local_addr())
            .map(|a| a.ip())
        {
            return Some(ip);
        }
    }
    // Windows without the lookup installed (the engine alone): the first adapter's address.
    adapters().into_iter().find_map(|a| match dst {
        IpAddr::V4(_) => a.v4.first().copied().map(IpAddr::V4),
        IpAddr::V6(_) => a.v6.first().copied().map(IpAddr::V6),
    })
}

/// How long the race and DNS connections may take to connect.
pub(crate) const CONNECT: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    /// #2228: Windows' manual proxy and the addresses it skips, as Windows writes them; nothing
    /// when it is off.
    #[test]
    fn windows_proxy_settings_are_read_as_windows_writes_them() {
        let goes = |m: &hyper_util::client::proxy::matcher::Matcher, url: &str| {
            m.intercept(&url.parse().unwrap())
                .map(|i| i.uri().to_string())
        };
        let off = windows_matcher(None, Some("*.example"));
        assert_eq!(goes(&off, "https://files.example.org/a.zip"), None);
        let on = windows_matcher(
            Some("127.0.0.1:7890"),
            Some("*.intranet.example;10.*;192.168.1.*;<local>"),
        );
        assert_eq!(
            goes(&on, "https://files.example.org/a.zip").as_deref(),
            Some("http://127.0.0.1:7890/")
        );
        assert_eq!(
            goes(&on, "http://files.example.org/a.zip").as_deref(),
            Some("http://127.0.0.1:7890/")
        );
        for skipped in [
            "https://wiki.intranet.example/a",
            "http://10.1.2.3/a",
            "http://192.168.1.20/a",
        ] {
            assert_eq!(goes(&on, skipped), None, "{skipped}");
        }
        assert_eq!(
            windows_bypass("*.a.example; 10.*;b.example;"),
            "a.example,10.0.0.0/8,b.example"
        );
    }

    fn nic(name: &str, v4: &[&str], v6: &[&str], local: &[&str]) -> Adapter {
        Adapter {
            name: name.into(),
            index: 7,
            v4: v4.iter().map(|s| s.parse().unwrap()).collect(),
            v6: v6.iter().map(|s| s.parse().unwrap()).collect(),
            local_only: local.iter().map(|s| s.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn a_missing_or_addressless_adapter_is_down_never_any() {
        let list = [
            nic("Ethernet", &["192.168.1.11"], &[], &["fe80::1"]),
            nic("ProtonVPN", &[], &[], &[]),
        ];
        assert_eq!(route_for("", &list), Route::Any);
        assert!(matches!(route_for("WireGuard", &list), Route::Down { .. }));
        assert!(matches!(route_for("ProtonVPN", &list), Route::Down { .. }));
        assert!(matches!(route_for("10.9.9.9", &list), Route::Down { .. }));
        let Route::Bound(b) = route_for("ethernet", &list) else {
            panic!("Ethernet is up");
        };
        assert_eq!(b.v4, Some("192.168.1.11".parse().unwrap()));
        assert_eq!(b.v6, None);
        // An address picks its adapter, even a link-local one.
        let Route::Bound(b) = route_for("fe80::1", &list) else {
            panic!("fe80::1 is Ethernet's");
        };
        assert_eq!((b.v4, b.v6), (None, Some("fe80::1".parse().unwrap())));
    }

    #[test]
    fn only_the_bound_family_is_reached_and_this_computer_always() {
        let b = Binding {
            label: "VPN".into(),
            v4: Some("10.8.0.2".parse().unwrap()),
            ..Default::default()
        };
        let route = Route::Bound(Arc::new(b.clone()));
        assert!(b.allows("93.184.216.34".parse().unwrap()));
        assert!(!b.allows("2606:2800::1".parse().unwrap()));
        assert!(b.allows("::1".parse().unwrap()));
        assert!(b.allows("127.0.0.1".parse().unwrap()));
        let kept = route.keep(vec![
            "2606:2800::1".parse().unwrap(),
            "1.2.3.4".parse().unwrap(),
        ]);
        assert_eq!(kept, vec!["1.2.3.4".parse::<IpAddr>().unwrap()]);
        assert!(matches!(
            route.check("2606:2800::1".parse().unwrap()),
            Err(NetError::Family { .. })
        ));
        let down = Route::Down {
            label: "VPN".into(),
        };
        assert!(matches!(
            down.check("127.0.0.1".parse().unwrap()),
            Err(NetError::Down { .. })
        ));
        assert!(is_this_computer("[::1]") && is_this_computer("LOCALHOST"));
        assert!(!is_this_computer("192.168.1.1"));
    }

    #[tokio::test]
    async fn a_bound_connection_leaves_from_the_adapter() {
        // 127.0.0.2 answers on Windows and Linux; macOS only has 127.0.0.1 unless aliased.
        if cfg!(target_os = "macos") {
            return;
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let route = Route::Bound(Arc::new(Binding {
            label: "test".into(),
            name: "lo".into(),
            index: 1,
            v4: Some(Ipv4Addr::new(127, 0, 0, 2)),
            v6: None,
            loopback_too: true,
        }));
        let (conn, accepted) = tokio::join!(tcp_connect(&route, addr), listener.accept());
        let conn = conn.unwrap();
        let (_, peer) = accepted.unwrap();
        if cfg!(windows) {
            assert_eq!(peer.ip(), IpAddr::from([127, 0, 0, 2]));
        }
        assert_eq!(conn.peer_addr().unwrap(), addr);
        // The adapter is gone: nothing connects.
        let down = Route::Down {
            label: "test".into(),
        };
        let err = tcp_connect(&down, addr).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NetworkUnreachable);
    }
}
