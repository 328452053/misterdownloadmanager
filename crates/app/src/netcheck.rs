//! Why MDM can't reach a server while the browser can (#2545): when a connection fails, MDM
//! works out the cause on this computer and says it once, with the fix for the program that
//! causes it. Most often a security program blocks MDM (a new program to it), sometimes a proxy
//! or a DNS chosen in Options that doesn't answer, or a VPN in the way (#2525).
//!
//! When: a download's connection that fails (a server that can't be reached, refused, cut, timed
//! out, a name not found, a secure connection that failed), and MDM's own update check (a
//! connection MDM makes anyway, to a server that is up). A failure the system itself refused
//! (Windows' WSAEACCES 10013, Linux's and macOS' EPERM or EACCES on connect: a firewall or a
//! security program on this computer) is checked at once; any other kind waits until a second
//! server fails too, or the update check does, so one dead server never blames a security
//! program. The setup's self-check (#2544) can ask too: [`self_check`].
//!
//! What it looks at, all on this computer ([`gather`], read-only): the proxy in use (Options',
//! else the system's) and whether it answers (a connection to the proxy, the host MDM was
//! contacting anyway), the DNS chosen in Options and whether the system's finds the name instead,
//! a VPN adapter that is up, the security programs installed (Windows: Security Center; Linux:
//! OpenSnitch, ufw, firewalld, nftables; macOS: Little Snitch, LuLu) and the Windows Firewall
//! rules that block MDM's own program. Nothing is sent anywhere.
//!
//! What it says: the download's error line gets the cause in a few words ([`short`]); the first
//! failure of each cause in a run opens one notice ([`Notice`]) naming it, with the steps for
//! that program ([`steps`]: a table of known programs, their own menu names from their vendors'
//! help pages; a generic text otherwise) and, on Windows, buttons to open "Allow an app through
//! firewall" and to turn off a Windows Firewall rule that blocks MDM (an elevated copy of MDM,
//! `--firewall-unblock`, [`unblock_main`], which turns off only such rules).
//!
//! The pure parts (the failure's kind, the products' names, the diagnosis, the forced test
//! cases) are tested on every system. `MDM_TEST_NETCHECK` (tests and screenshots only) replaces
//! what [`gather`] reads with made-up facts ([`forced`]); `/show netcheck` opens the notice for
//! them.

use std::collections::{HashMap, HashSet};
use std::error::Error as StdError;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::Pos2;

use crate::dialogs::{Outcome, question};
use crate::i18n::{fmt, ltr, t};
use crate::winui::{self, ButtonKind, r};

/// How a connection failed, as far as a cause on this computer goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Symptom {
    /// The server's name wasn't found.
    NoName,
    /// The system itself refused to open the connection (Windows' WSAEACCES, 10013; EPERM or
    /// EACCES on Linux and macOS): a firewall or a security program on this computer.
    Blocked,
    /// Refused (nothing listening, or a firewall's reject on the way).
    Refused,
    /// Cut as it opened.
    Reset,
    /// No answer in time.
    TimedOut,
    /// No route.
    Unreachable,
    /// The secure connection failed (an antivirus or a proxy reading HTTPS).
    Secure,
}

impl Symptom {
    /// There is no doubt that something on this computer stopped the connection.
    pub fn sure(self) -> bool {
        self == Symptom::Blocked
    }
}

/// The kind of a download's failure, when it is a connection's.
pub fn of_engine(e: &mdm_engine::Error) -> Option<Symptom> {
    use mdm_engine::{Error as E, NetKind};
    match e {
        E::Http(h) if h.status().is_none() => {
            if chain_blocked(h) {
                return Some(Symptom::Blocked);
            }
            from_fault(mdm_engine::fault::of_http(h))
        }
        // FTP's: the system's words, with their "(os error N)".
        E::Net { kind, cause } => match kind {
            NetKind::Connect
                if os_code_in(cause).is_some_and(|c| blocked_code(c, cfg!(windows))) =>
            {
                Some(Symptom::Blocked)
            }
            NetKind::Connect => Some(Symptom::Unreachable),
            NetKind::Timeout => Some(Symptom::TimedOut),
            NetKind::Tls => Some(Symptom::Secure),
            NetKind::Lost => None,
        },
        _ => None,
    }
}

/// The kind of a failed request of MDM's own (the update check's reqwest error, the self-check).
pub fn of_causes(e: &(dyn StdError + 'static)) -> Option<Symptom> {
    if chain_blocked(e) {
        return Some(Symptom::Blocked);
    }
    match e.downcast_ref::<reqwest::Error>() {
        Some(h) if h.status().is_some() => None,
        Some(h) => from_fault(mdm_engine::fault::of_http(h)),
        None => from_fault(mdm_engine::fault::of_causes(e)),
    }
}

fn from_fault(f: mdm_engine::fault::Fault) -> Option<Symptom> {
    use mdm_engine::fault::Fault as F;
    Some(match f {
        F::NoSuchHost => Symptom::NoName,
        F::Refused => Symptom::Refused,
        F::Reset => Symptom::Reset,
        F::TimedOut => Symptom::TimedOut,
        F::Unreachable => Symptom::Unreachable,
        F::Secure => Symptom::Secure,
        F::Status(_) | F::CutShort | F::Other => return None,
    })
}

/// Whether an I/O error in `e`'s chain is the system refusing the connection itself.
fn chain_blocked(e: &(dyn StdError + 'static)) -> bool {
    let mut next = Some(e);
    while let Some(err) = next {
        if let Some(io) = err.downcast_ref::<io::Error>() {
            if io
                .raw_os_error()
                .is_some_and(|c| blocked_code(c, cfg!(windows)))
            {
                return true;
            }
            if io.get_ref().is_some_and(|inner| chain_blocked(inner)) {
                return true;
            }
        }
        next = err.source();
    }
    false
}

/// Whether the system error `code` on a connect is the system refusing it: WSAEACCES (10013) on
/// Windows, a firewall's or a security program's block (Windows Filtering Platform); EPERM (1)
/// or EACCES (13) on Linux and macOS, a packet filter's.
pub fn blocked_code(code: i32, windows: bool) -> bool {
    if windows {
        code == 10013
    } else {
        code == 1 || code == 13
    }
}

/// The number in an OS message's "(os error N)" tail (not translated: Rust's own words).
fn os_code_in(s: &str) -> Option<i32> {
    let at = s.rfind("(os error ")?;
    s[at + "(os error ".len()..]
        .split(')')
        .next()?
        .trim()
        .parse()
        .ok()
}

/// The security programs whose steps MDM knows (their vendors' own help pages: see [`steps`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Product {
    /// Windows' own: Windows Security, Windows Defender Firewall.
    WindowsSecurity,
    Avast,
    Avg,
    Kaspersky,
    Eset,
    Norton,
    Bitdefender,
    McAfee,
    /// 360 Total Security.
    Q360,
    LittleSnitch,
    LuLu,
    OpenSnitch,
    Ufw,
    Firewalld,
    Nftables,
}

impl Product {
    /// Which known program a name as the system lists it is ("Avast Premium Security", "ESET
    /// Security", "Windows Defender").
    pub fn recognize(name: &str) -> Option<Product> {
        let n = name.to_lowercase();
        let has = |w: &str| n.contains(w);
        let word = |w: &str| n.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
        Some(
            if has("windows defender") || has("microsoft defender") || has("windows firewall") {
                Product::WindowsSecurity
            } else if has("avast") {
                Product::Avast
            } else if word("avg") {
                Product::Avg
            } else if has("kaspersky") {
                Product::Kaspersky
            } else if word("eset") {
                Product::Eset
            } else if has("norton") {
                Product::Norton
            } else if has("bitdefender") {
                Product::Bitdefender
            } else if has("mcafee") {
                Product::McAfee
            } else if word("360") || has("qihoo") {
                Product::Q360
            } else if has("little snitch") {
                Product::LittleSnitch
            } else if word("lulu") {
                Product::LuLu
            } else if has("opensnitch") {
                Product::OpenSnitch
            } else if word("ufw") {
                Product::Ufw
            } else if has("firewalld") {
                Product::Firewalld
            } else if has("nftables") {
                Product::Nftables
            } else {
                return None;
            },
        )
    }

    /// Windows' own, not another vendor's.
    fn systems_own(self) -> bool {
        self == Product::WindowsSecurity
    }
}

/// A security program found on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its name as the system lists it (Security Center's "Avast Premium Security").
    pub name: String,
    pub product: Option<Product>,
    /// It filters programs' outgoing connections (a firewall that does, an application
    /// firewall, ufw with outgoing denied); false for an antivirus alone, or a firewall that
    /// filters only what comes in unless set otherwise (firewalld).
    pub outgoing: bool,
}

impl Found {
    pub fn new(name: &str, outgoing: bool) -> Found {
        Found {
            name: name.to_owned(),
            product: Product::recognize(name),
            outgoing,
        }
    }
}

/// The proxy MDM's connections go through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyFact {
    /// host:port.
    pub address: String,
    /// The system's (else Options').
    pub system: bool,
    /// It took a connection (Some(false): it didn't; None: not asked, or the system refused
    /// that connection too, which is no fault of the proxy's).
    pub answers: Option<bool>,
}

/// What [`gather`] found on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub proxy: Option<ProxyFact>,
    /// A VPN adapter that is up (its name).
    pub vpn: Option<String>,
    pub found: Vec<Found>,
    /// Enabled Windows Firewall rules that block MDM's program's outgoing connections.
    pub rules: Vec<String>,
    /// The DNS chosen in Options (its name), when not the system's.
    pub own_dns: Option<String>,
    /// The system's DNS finds the name the chosen one didn't.
    pub system_dns_finds: Option<bool>,
}

/// Why MDM couldn't connect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Windows Firewall rules block MDM's outgoing connections (their names).
    Rule { rules: Vec<String> },
    /// A security program blocks MDM (`found`: which, when known); `sure`: the system refused
    /// the connection itself, else it is the likely one.
    Security { found: Option<Found>, sure: bool },
    /// The proxy in use doesn't answer.
    Proxy { address: String, system: bool },
    /// The DNS chosen in Options doesn't answer, while the system's does.
    Dns { label: String },
    /// A VPN is connected and may be in the way.
    Vpn { adapter: String },
    /// A secure connection failed: an antivirus's HTTPS scanning, or a proxy, reads it.
    Intercepted { found: Option<Found> },
    /// No server's name is found.
    NoName,
}

impl Cause {
    /// One per cause and program: its notice shows once a run.
    pub fn key(&self) -> String {
        match self {
            Cause::Rule { .. } => "rule".into(),
            Cause::Security { found, .. } => {
                format!(
                    "security:{}",
                    found.as_ref().map_or("", |f| f.name.as_str())
                )
            }
            Cause::Proxy { address, .. } => format!("proxy:{address}"),
            Cause::Dns { label } => format!("dns:{label}"),
            Cause::Vpn { adapter } => format!("vpn:{adapter}"),
            Cause::Intercepted { found } => {
                format!("tls:{}", found.as_ref().map_or("", |f| f.name.as_str()))
            }
            Cause::NoName => "name".into(),
        }
    }
}

/// The cause of a failure of `symptom`, from what was found; None when nothing found explains it
/// (the server's own trouble, most likely).
pub fn diagnose(symptom: Symptom, f: &Facts) -> Option<Cause> {
    // Every connection goes to the proxy: one that doesn't answer is the cause, whatever the
    // failure looked like.
    if let Some(p) = &f.proxy
        && p.answers == Some(false)
    {
        return Some(Cause::Proxy {
            address: p.address.clone(),
            system: p.system,
        });
    }
    // Another vendor's program that filters outgoing connections, before Windows' own.
    let filter = f
        .found
        .iter()
        .filter(|x| x.outgoing)
        .min_by_key(|x| x.product.is_some_and(Product::systems_own));
    match symptom {
        Symptom::Blocked if !f.rules.is_empty() => Some(Cause::Rule {
            rules: f.rules.clone(),
        }),
        Symptom::Blocked => Some(Cause::Security {
            found: filter.cloned(),
            sure: true,
        }),
        Symptom::NoName => Some(match (&f.own_dns, f.system_dns_finds, &f.vpn) {
            (Some(label), Some(true), _) => Cause::Dns {
                label: label.clone(),
            },
            (_, _, Some(vpn)) => Cause::Vpn {
                adapter: vpn.clone(),
            },
            _ => Cause::NoName,
        }),
        Symptom::Refused | Symptom::Reset | Symptom::TimedOut | Symptom::Unreachable => {
            if !f.rules.is_empty() {
                Some(Cause::Rule {
                    rules: f.rules.clone(),
                })
            } else if let Some(x) = filter.filter(|x| !x.product.is_some_and(Product::systems_own))
            {
                Some(Cause::Security {
                    found: Some(x.clone()),
                    sure: false,
                })
            } else {
                f.vpn.as_ref().map(|v| Cause::Vpn { adapter: v.clone() })
            }
        }
        // An antivirus of another vendor reads HTTPS (its web shield); else a proxy may.
        Symptom::Secure => {
            match f
                .found
                .iter()
                .find(|x| x.product.is_none_or(|p| !p.systems_own()))
            {
                Some(x) => Some(Cause::Intercepted {
                    found: Some(x.clone()),
                }),
                None if f.proxy.is_some() => Some(Cause::Intercepted { found: None }),
                None => None,
            }
        }
    }
}

/// Whether a Windows Firewall rule blocks `exe`'s outgoing connections: on, outgoing, blocking,
/// and its program is `exe` (the same path once expanded: %ProgramFiles%…, any case). A rule for
/// every program isn't counted: it isn't about MDM, and it isn't MDM's to change.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn blocks_program(rule: &RuleSeen, exe: &Path) -> bool {
    rule.enabled && rule.outbound && rule.block && same_program(&rule.program, exe)
}

/// A Windows Firewall rule as [`blocks_program`] weighs it.
#[cfg(windows)]
pub use crate::win32::netcheck::Rule as RuleSeen;
#[cfg(not(windows))]
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSeen {
    pub name: String,
    pub enabled: bool,
    pub outbound: bool,
    pub block: bool,
    pub program: String,
}

/// Whether a firewall rule's program path is `exe`: environment variables (%ProgramFiles%,
/// %LOCALAPPDATA%…) expanded, `\` and `/` alike, any case.
pub fn same_program(program: &str, exe: &Path) -> bool {
    let program = program.trim().trim_matches('"');
    if program.is_empty() {
        return false;
    }
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    norm(&expand_vars(program, |n| std::env::var(n).ok())) == norm(&exe.to_string_lossy())
}

/// `%NAME%` replaced by `var(NAME)` (the environment's value; left as is when it has none).
fn expand_vars(s: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        let Some(len) = rest[a + 1..].find('%') else {
            break;
        };
        let name = &rest[a + 1..a + 1 + len];
        out.push_str(&rest[..a]);
        match var(name) {
            Some(v) if !name.is_empty() => out.push_str(&v),
            _ => out.push_str(&rest[a..a + len + 2]),
        }
        rest = &rest[a + len + 2..];
    }
    out.push_str(rest);
    out
}

/// ufw's state from its files (readable without root): None while it is off; else whether its
/// default for outgoing connections blocks them (`DEFAULT_OUTPUT_POLICY` "DROP" or "REJECT" in
/// /etc/default/ufw; `ENABLED=yes` in /etc/ufw/ufw.conf).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn ufw_blocks_out(conf: &str, defaults: &str) -> Option<bool> {
    let value = |text: &str, key: &str| {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .find_map(|l| l.strip_prefix(key)?.trim_start().strip_prefix('='))
            .map(|v| v.trim().trim_matches('"').to_ascii_uppercase())
    };
    if value(conf, "ENABLED").as_deref() != Some("YES") {
        return None;
    }
    Some(matches!(
        value(defaults, "DEFAULT_OUTPUT_POLICY").as_deref(),
        Some("DROP" | "REJECT")
    ))
}

/// Whether an nftables configuration has a chain on the output hook whose policy drops.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn nft_drops_output(conf: &str) -> bool {
    let text: String = conf
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    text.split("chain ")
        .skip(1)
        .any(|chain| chain.contains("hook output") && chain.contains("policy drop"))
}

/// Whether an adapter's name looks like a VPN's (WireGuard, OpenVPN's TAP and TUN, NordLynx,
/// Proton, Mullvad, Tailscale, ZeroTier, Cisco, Fortinet, GlobalProtect; Linux's tun and wg;
/// macOS' utun with an IPv4 address: the system's own utun adapters have only IPv6 link-local).
pub fn vpn_like(name: &str, has_v4: bool) -> bool {
    let n = name.to_lowercase();
    if n.starts_with("utun") {
        return has_v4;
    }
    [
        "vpn",
        "wireguard",
        "nordlynx",
        "proton",
        "mullvad",
        "tailscale",
        "zerotier",
        "openvpn",
        "tap-windows",
        "anyconnect",
        "fortinet",
        "globalprotect",
        "pangp",
        "wintun",
    ]
    .iter()
    .any(|w| n.contains(w))
        || ["tun", "tap", "wg", "ppp", "ipsec"].iter().any(|p| {
            n.strip_prefix(p)
                .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
        })
}

/// Reads what explains a failure of `symptom` contacting `url`, on this computer (read-only; at
/// most one connection, to the proxy MDM was going through). Blocking: a worker's thread only.
pub fn gather(url: &url::Url, symptom: Symptom) -> Facts {
    if let Some((_, facts)) = std::env::var("MDM_TEST_NETCHECK")
        .ok()
        .and_then(|s| forced(&s))
    {
        return facts;
    }
    let net = crate::settings::own_net();
    // "No proxy/socks" chosen with the browser's box (DirectFirst) is "Use system settings"'
    // proxy only for a server that gave no answer directly.
    let fallen_back =
        matches!(net.proxy, mdm_engine::Proxy::DirectFirst { .. }) && mdm_engine::net::noted(url);
    let proxy = match &mdm_engine::net::direct_first(&net.proxy, url) {
        // The system's setup script, as the fallback of "No proxy/socks" goes through it.
        mdm_engine::Proxy::Manual { url: p, .. } if fallen_back => host_port(p).map(|a| (a, true)),
        mdm_engine::Proxy::Manual { url: p, .. } => host_port(p).map(|a| (a, false)),
        // "No proxy/socks" (None, Direct) connects directly; a script decides per address.
        mdm_engine::Proxy::System => {
            mdm_engine::net::system_proxy(url).and_then(|p| host_port(&p).map(|a| (a, true)))
        }
        _ => None,
    }
    .map(|(address, system)| ProxyFact {
        answers: proxy_answers(&address),
        address,
        system,
    });
    let vpn = mdm_engine::net::adapters()
        .into_iter()
        .find(|a| (!a.v4.is_empty() || !a.v6.is_empty()) && vpn_like(&a.name, !a.v4.is_empty()))
        .map(|a| a.name);
    let own_dns = (!net.dns.is_system()).then(|| net.dns.label.clone());
    let system_dns_finds = (symptom == Symptom::NoName && own_dns.is_some()).then(|| {
        use std::net::ToSocketAddrs;
        url.host_str()
            .and_then(|h| (h, 443).to_socket_addrs().ok())
            .is_some_and(|mut a| a.next().is_some())
    });
    let exe = std::env::current_exe().unwrap_or_default();
    #[cfg(not(windows))]
    let _ = &exe;
    Facts {
        proxy,
        vpn,
        found: products(),
        #[cfg(windows)]
        rules: crate::win32::netcheck::block_rules(&exe),
        #[cfg(not(windows))]
        rules: Vec::new(),
        own_dns,
        system_dns_finds,
    }
}

/// The security programs installed, as the system lists them.
#[cfg(windows)]
fn products() -> Vec<Found> {
    crate::win32::netcheck::security_products()
        .iter()
        .map(|(n, fw)| Found::new(n, *fw))
        .collect()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn products() -> Vec<Found> {
    crate::unix::security_products()
        .iter()
        .map(|(n, out)| Found::new(n, *out))
        .collect()
}

/// Android: an app sees no other app's firewall (each runs in its own sandbox); the proxy, the
/// DNS and the VPN still count.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn products() -> Vec<Found> {
    Vec::new()
}

/// `host:port` of a proxy's address ("http://127.0.0.1:8080", "socks5://h:1080", "h:3128").
fn host_port(address: &str) -> Option<String> {
    let full = if address.contains("://") {
        address.to_owned()
    } else {
        format!("http://{address}")
    };
    let u = url::Url::parse(&full).ok()?;
    let port = u.port_or_known_default()?;
    Some(format!("{}:{port}", u.host_str()?))
}

/// Whether the proxy at `address` takes a connection (3 s). None when the system refused this
/// connection too: then it isn't the proxy that fails.
fn proxy_answers(address: &str) -> Option<bool> {
    use std::net::{TcpStream, ToSocketAddrs};
    let Some(at) = address.to_socket_addrs().ok().and_then(|mut a| a.next()) else {
        return Some(false);
    };
    match TcpStream::connect_timeout(&at, Duration::from_secs(3)) {
        Ok(_) => Some(true),
        Err(e)
            if e.raw_os_error()
                .is_some_and(|c| blocked_code(c, cfg!(windows))) =>
        {
            None
        }
        Err(_) => Some(false),
    }
}

/// `MDM_TEST_NETCHECK`'s made-up failure and facts (tests and screenshots only): `rule`
/// (a Windows Firewall rule blocks MDM), `blocked` (the system refused, no program known),
/// `product:<name>` (that security program blocks it, as Security Center names it), `maybe:<name>`
/// (no answer, that program installed), `proxy:<host:port>`, `vpn:<adapter>`, `dns:<name>`,
/// `name` (no name found), `tls:<name>` (a secure connection failed, that antivirus installed).
pub fn forced(spec: &str) -> Option<(Symptom, Facts)> {
    let (what, arg) = match spec.split_once(':') {
        Some((w, a)) => (w.trim(), a.trim()),
        None => (spec.trim(), ""),
    };
    let found = |outgoing| vec![Found::new(arg, outgoing)];
    Some(match what {
        "rule" => (
            Symptom::Blocked,
            Facts {
                rules: vec!["Block Mister Download Manager".into()],
                ..Facts::default()
            },
        ),
        "blocked" => (Symptom::Blocked, Facts::default()),
        "product" if !arg.is_empty() => (
            Symptom::Blocked,
            Facts {
                found: found(true),
                ..Facts::default()
            },
        ),
        "maybe" if !arg.is_empty() => (
            Symptom::TimedOut,
            Facts {
                found: found(true),
                ..Facts::default()
            },
        ),
        "proxy" if !arg.is_empty() => (
            Symptom::Refused,
            Facts {
                proxy: Some(ProxyFact {
                    address: arg.into(),
                    system: false,
                    answers: Some(false),
                }),
                ..Facts::default()
            },
        ),
        "vpn" if !arg.is_empty() => (
            Symptom::TimedOut,
            Facts {
                vpn: Some(arg.into()),
                ..Facts::default()
            },
        ),
        "dns" if !arg.is_empty() => (
            Symptom::NoName,
            Facts {
                own_dns: Some(arg.into()),
                system_dns_finds: Some(true),
                ..Facts::default()
            },
        ),
        "name" => (Symptom::NoName, Facts::default()),
        "tls" if !arg.is_empty() => (
            Symptom::Secure,
            Facts {
                found: found(false),
                ..Facts::default()
            },
        ),
        _ => return None,
    })
}

// ---- Words ------------------------------------------------------------------------------------

/// The program's display name for messages: the system's for a known one ("Avast Premium
/// Security"), else as found.
fn shown_name(f: &Found) -> String {
    ltr(&f.name)
}

/// The cause in a few words, for a download's error line ("… : Avast may be blocking MDM").
pub fn short(c: &Cause) -> String {
    match c {
        // i18n: added to a download's error (#2545): a Windows Firewall rule stops MDM's connections
        Cause::Rule { .. } => t("a Windows Firewall rule blocks MDM").to_owned(),
        Cause::Security {
            found: Some(f),
            sure: true,
        } => fmt(
            // i18n: added to a download's error (#2545): {program} = a security program (Avast, Kaspersky...) that stops MDM's connections
            t("{program} blocks MDM"),
            &[("program", &shown_name(f))],
        ),
        Cause::Security {
            found: Some(f),
            sure: false,
        } => fmt(
            // i18n: added to a download's error (#2545): {program} = a security program installed here (Avast, Kaspersky...) that is the likely reason
            t("{program} may be blocking MDM"),
            &[("program", &shown_name(f))],
        ),
        Cause::Security { found: None, .. } => {
            // i18n: added to a download's error (#2545): the system itself refused MDM's connection
            t("a firewall or security program blocks MDM").to_owned()
        }
        Cause::Proxy { address, .. } => fmt(
            // i18n: added to a download's error (#2545): {proxy} = the proxy's address (host:port)
            t("the proxy {proxy} doesn't answer"),
            &[("proxy", &ltr(address))],
        ),
        Cause::Dns { label } => fmt(
            // i18n: added to a download's error (#2545): {dns} = the DNS chosen in Options (Cloudflare (DNS over HTTPS)...)
            t("the DNS chosen in Options ({dns}) doesn't answer"),
            &[("dns", &ltr(label))],
        ),
        Cause::Vpn { adapter } => fmt(
            // i18n: added to a download's error (#2545): {vpn} = a VPN's network adapter (ProtonVPN, wg0...)
            t("the VPN {vpn} may be in the way"),
            &[("vpn", &ltr(adapter))],
        ),
        Cause::Intercepted { found: Some(f) } => fmt(
            // i18n: added to a download's error (#2545): {program} = an antivirus that may read secure (HTTPS) connections
            t("{program}'s HTTPS scanning may be in the way"),
            &[("program", &shown_name(f))],
        ),
        Cause::Intercepted { found: None } => {
            // i18n: added to a download's error (#2545): a proxy that reads secure (HTTPS) connections
            t("a proxy may be reading HTTPS").to_owned()
        }
        // i18n: added to a download's error (#2545): no server name is found (no connection, or the DNS)
        Cause::NoName => t("no server's name is found").to_owned(),
    }
}

/// A download's error line with the cause added.
pub fn with_cause(problem: &str, c: &Cause) -> String {
    fmt(
        // i18n: a download's error ({problem}, such as "cannot connect to the server") and its likely cause on this computer ({cause}, such as "Avast may be blocking MDM"), #2545
        t("{problem}: {cause}"),
        &[("problem", problem), ("cause", &short(c))],
    )
}

/// The notice's first line: the cause, in a sentence.
pub fn headline(c: &Cause) -> String {
    match c {
        Cause::Rule { rules } => fmt(
            // i18n: the network notice's headline (#2545): Windows Firewall rules ({rules}: their names) block MDM's outgoing connections
            t("A Windows Firewall rule blocks MDM's connections ({rules})."),
            &[("rules", &ltr(&rules.join(", ")))],
        ),
        Cause::Security {
            found: Some(f),
            sure: true,
        } => fmt(
            // i18n: the network notice's headline (#2545): {program} = the security program (Avast Premium Security...) that stops MDM's connections; the browser still connects
            t("{program} is blocking MDM's connections to the internet."),
            &[("program", &shown_name(f))],
        ),
        Cause::Security {
            found: Some(f),
            sure: false,
        } => fmt(
            // i18n: the network notice's headline (#2545): servers don't answer MDM, and {program} (a security program installed here) is the likely reason
            t("MDM gets no answer from servers, and {program} may be blocking it."),
            &[("program", &shown_name(f))],
        ),
        Cause::Security { found: None, .. } => {
            let text = if cfg!(windows) {
                // i18n: the network notice's headline (#2545): Windows itself refused MDM's connection (error 10013), as a security program's or a firewall's block does
                t(
                    "Windows refused MDM's connection: a security program or a firewall is blocking MDM.",
                )
            } else {
                // i18n: the network notice's headline (#2545) on Linux and macOS: the system itself refused MDM's connection, as a firewall's block does
                t("This computer refused MDM's connection: a firewall is blocking MDM.")
            };
            text.to_owned()
        }
        Cause::Proxy { address, system } => fmt(
            if *system {
                // i18n: the network notice's headline (#2545): {proxy} = the system's proxy (host:port) that every connection goes through
                t("MDM's connections go through the system's proxy {proxy}, which doesn't answer.")
            } else {
                // i18n: the network notice's headline (#2545): {proxy} = the proxy set in MDM's Options (host:port)
                t(
                    "MDM's connections go through the proxy {proxy} set in Options, which doesn't answer.",
                )
            },
            &[("proxy", &ltr(address))],
        ),
        Cause::Dns { label } => fmt(
            // i18n: the network notice's headline (#2545): {dns} = the DNS chosen in MDM's Options; the system's own DNS finds the server
            t("The DNS chosen in Options ({dns}) doesn't answer, while the system's does."),
            &[("dns", &ltr(label))],
        ),
        Cause::Vpn { adapter } => fmt(
            // i18n: the network notice's headline (#2545): {vpn} = a VPN's network adapter that is connected
            t("MDM gets no answer from servers while the VPN {vpn} is connected."),
            &[("vpn", &ltr(adapter))],
        ),
        Cause::Intercepted { found: Some(f) } => fmt(
            // i18n: the network notice's headline (#2545): secure (HTTPS) connections fail; {program} = an antivirus installed here, whose web or HTTPS scanning may cause it
            t("Secure connections fail: {program}'s HTTPS scanning may be reading them."),
            &[("program", &shown_name(f))],
        ),
        Cause::Intercepted { found: None } => {
            // i18n: the network notice's headline (#2545): secure (HTTPS) connections fail through the proxy in use
            t("Secure connections fail: the proxy in use may be reading them.").to_owned()
        }
        Cause::NoName => {
            // i18n: the network notice's headline (#2545): servers' names (such as github.com) can't be turned into addresses
            t("MDM can't find servers' addresses.").to_owned()
        }
    }
}

/// What to do about `c`, in steps; `program` is MDM's program file (shown where a step asks to
/// pick it).
pub fn steps(c: &Cause, program: &str) -> String {
    let program = ltr(program);
    let with = |s: &str| fmt(s, &[("program", &program)]);
    match c {
        Cause::Rule { .. } => with(t(
            // i18n: the network notice's steps (#2545) for a Windows Firewall rule that blocks MDM; Unblock is the notice's button; Windows Defender Firewall → Advanced settings → Outbound Rules are Windows' own names
            "Unblock turns off just that rule (Windows asks for permission). Or turn it off yourself: Windows Defender Firewall → Advanced settings → Outbound Rules.",
        )),
        Cause::Security { found, .. } => {
            product_steps(found.as_ref(), &program)
        }
        Cause::Proxy { system: true, .. } => t(
            // i18n: the network notice's steps (#2545) for the system's proxy that doesn't answer; Proxy / Socks is the tab of MDM's Options, "No proxy/socks" its choice
            "Start the proxy's program again, or turn the proxy off in the system's settings. Or choose \"No proxy/socks\" in Options → Proxy / Socks.",
        )
        .to_owned(),
        Cause::Proxy { system: false, .. } => t(
            // i18n: the network notice's steps (#2545) for the proxy set in MDM's Options that doesn't answer
            "Start the proxy's program again, or change the proxy in Options → Proxy / Socks.",
        )
        .to_owned(),
        Cause::Dns { .. } => t(
            // i18n: the network notice's steps (#2545) for the DNS chosen in MDM's Options that doesn't answer; Connection and DNS are names in MDM's Options
            "Choose the system's DNS, or another one, in Options → Connection → DNS.",
        )
        .to_owned(),
        Cause::Vpn { .. } => t(
            // i18n: the network notice's steps (#2545) when a VPN may be in the way; split tunneling = a VPN's setting for which programs go through it
            "Disconnect the VPN once and try again. If MDM connects then, let MDM through in the VPN's settings (its split tunneling or allowed apps).",
        )
        .to_owned(),
        Cause::Intercepted { found: Some(f) } => fmt(
            // i18n: the network notice's steps (#2545) when an antivirus's HTTPS scanning may break MDM's secure connections; {program} = the antivirus
            t("In {program}, add MDM ({program_file}) to the exceptions of its web or HTTPS scanning."),
            &[("program", &shown_name(f)), ("program_file", &program)],
        ),
        Cause::Intercepted { found: None } => t(
            // i18n: the network notice's steps (#2545) when the proxy may break MDM's secure connections
            "Turn the proxy off once and try again, or ask whoever runs it to let MDM through.",
        )
        .to_owned(),
        Cause::NoName => t(
            // i18n: the network notice's steps (#2545) when no server's name is found
            "Check the internet connection. A VPN, a proxy or a security program's web filter can also stop names from being found: turn it off once and try again.",
        )
        .to_owned(),
    }
}

/// The steps for the security program `found` (its vendor's own menu names, from its help
/// pages: Microsoft's "Allow an app through Windows Firewall", Avast's article 49, AVG's
/// Application Rules, Kaspersky's Application network rules, ESET's KB2843, Norton's Program
/// Control, Bitdefender's answer 13425, McAfee's Internet Connections for Programs, Objective-See's
/// LuLu page, Little Snitch's help); a generic text for one MDM doesn't know.
fn product_steps(found: Option<&Found>, program: &str) -> String {
    let with = |s: &str| fmt(s, &[("program", program)]);
    let windows = || {
        with(t(
            // i18n: the network notice's steps (#2545) for Windows' own firewall; Windows Security, Firewall & network protection, Allow an app through firewall, Change settings, Allow another app, Browse, Add, Private, Public are Windows' own names (use Windows' own translations); {program} = MDM's program file
            "In Windows Security, open Firewall & network protection → Allow an app through firewall → Change settings → Allow another app... → Browse, choose {program}, then Add, tick Private and Public, and OK.",
        ))
    };
    let Some(f) = found else {
        return if cfg!(windows) {
            fmt(
                // i18n: the network notice's steps (#2545) when no security program is known: {windows} = the steps for Windows' own firewall; {program} = MDM's program file
                t(
                    "Allow MDM ({program}) in your security program's firewall (its application rules or exceptions). {windows}",
                ),
                &[("program", program), ("windows", &windows())],
            )
        } else {
            with(t(
                // i18n: the network notice's steps (#2545) on Linux and macOS when the firewall isn't known; {program} = MDM's program file
                "Allow MDM's outgoing connections ({program}) in this computer's firewall, or ask whoever set it up.",
            ))
        };
    };
    let name = shown_name(f);
    let text = match f.product {
        Some(Product::WindowsSecurity) => return windows(),
        // i18n: the network notice's steps (#2545) for Avast; Protection, Firewall, Settings, View Firewall rules, Application rules, Apps, Blocked, Unblock are Avast's own names
        Some(Product::Avast) => t(
            "Open Avast → Protection → Firewall → Settings → View Firewall rules → Application rules, and let Mister Download Manager connect. If it is listed under Firewall → Apps → Blocked, choose Unblock.",
        ),
        // i18n: the network notice's steps (#2545) for AVG; Menu, Settings, Basic Protection, Enhanced Firewall, View Firewall Rules, Application Rules, More, Allow new app are AVG's own names; {program} = MDM's program file
        Some(Product::Avg) => t(
            "Open AVG → Menu → Settings → Basic Protection → Enhanced Firewall → View Firewall Rules → Application Rules → More → Allow new app, and choose {program}.",
        ),
        // i18n: the network notice's steps (#2545) for Kaspersky; Settings, Security settings, Firewall, Application rules, Details and rules, Allow are Kaspersky's own names
        Some(Product::Kaspersky) => t(
            "Open Kaspersky → Settings → Security settings → Firewall → Application rules, find Mister Download Manager, open Details and rules, and set its network rules to Allow.",
        ),
        // i18n: the network notice's steps (#2545) for ESET; Advanced setup, Protections, Network access protection, Firewall, Rules, Edit, Add, Allow, Out, Application are ESET's own names; {program} = MDM's program file
        Some(Product::Eset) => t(
            "Open ESET and press F5 (Advanced setup) → Protections → Network access protection → Firewall → Rules → Edit → Add: Action Allow, Direction Out, Application {program}, then OK.",
        ),
        // i18n: the network notice's steps (#2545) for Norton; Security, Advanced Security, Network, Smart Firewall, Program Control, Allow are Norton's own names
        Some(Product::Norton) => t(
            "Open Norton → Security → Advanced Security → Network → Smart Firewall → Program Control, choose Mister Download Manager and set its access to Allow.",
        ),
        // i18n: the network notice's steps (#2545) for Bitdefender; Protection, Firewall, Settings, Rules, Add rule, Browse, Allow, Outbound, Save are Bitdefender's own names; {program} = MDM's program file
        Some(Product::Bitdefender) => t(
            "Open Bitdefender → Protection → Firewall → Settings → Rules → Add rule: Browse to {program}, Permission Allow, direction Outbound, then Save.",
        ),
        // i18n: the network notice's steps (#2545) for McAfee; Firewall, Settings, Internet Connections for Programs, Add are McAfee's own names; {program} = MDM's program file
        Some(Product::McAfee) => t(
            "Open McAfee → Firewall → Settings → Internet Connections for Programs, and give Mister Download Manager full access (or Add {program}).",
        ),
        // i18n: the network notice's steps (#2545) for Little Snitch (macOS); Network Monitor and Allow are its own names
        Some(Product::LittleSnitch) => t(
            "In Little Snitch, allow Mister Download Manager: choose Allow for its connections in Network Monitor, or add a rule (+) for it with Allow.",
        ),
        // i18n: the network notice's steps (#2545) for LuLu (macOS); Rules, Show..., Edit Rule, Allow are LuLu's own names
        Some(Product::LuLu) => t(
            "Click LuLu's icon in the menu bar → Rules → Show..., find Mister Download Manager, and edit its rule (Edit Rule) to Allow.",
        ),
        // i18n: the network notice's steps (#2545) for OpenSnitch (Linux); {program} = MDM's program file
        Some(Product::OpenSnitch) => t(
            "In OpenSnitch, allow {program}: answer Allow when it asks, or change its rule for this program to allow.",
        ),
        // i18n: the network notice's steps (#2545) for ufw (Linux), whose default blocks outgoing connections; the commands stay as they are
        Some(Product::Ufw) => t(
            "ufw blocks outgoing connections here. In a terminal: sudo ufw allow out proto tcp to any port 80,443 (or sudo ufw default allow outgoing).",
        ),
        Some(Product::Q360 | Product::Firewalld | Product::Nftables) | None => {
            return fmt(
                // i18n: the network notice's steps (#2545) for a security program MDM has no steps for; {name} = its name; {program} = MDM's program file
                t(
                    "Open {name} and allow MDM ({program}) in its firewall's application rules (or exceptions).",
                ),
                &[("name", &name), ("program", program)],
            );
        }
    };
    with(text)
}

/// The words after the steps: the downloads that failed go on once it's fixed.
fn then_resume() -> &'static str {
    // i18n: the network notice's last line (#2545): the downloads that failed can be resumed once the cause is fixed
    t("Then resume the downloads that failed.")
}

// ---- The check, in the background ----------------------------------------------------------

/// How long a check's answer stands for the next failures of the same kind.
const FRESH: Duration = Duration::from_secs(120);
/// Downloads kept waiting for an answer.
const MOST_WAITING: usize = 200;

/// A cause found, the downloads it explains, and whether its notice is due (the first time this
/// run).
#[derive(Debug)]
pub struct Finding {
    pub cause: Cause,
    pub ids: Vec<u64>,
    pub show: bool,
}

struct Job {
    symptom: Symptom,
    slot: Arc<Mutex<Option<Option<Cause>>>>,
}

/// The network check across a run (App): failures come in ([`Watch::failed`]), causes go out
/// ([`Watch::poll`]).
#[derive(Default)]
pub struct Watch {
    job: Option<Job>,
    /// Answers by kind of failure: when, and the cause (None: nothing on this computer).
    answers: HashMap<Symptom, (Instant, Option<Cause>)>,
    /// Failures waiting for an answer: the download (None: MDM's own request), its kind and
    /// the address it contacted.
    waiting: Vec<(Option<u64>, Symptom, url::Url)>,
    /// Servers whose connection failed this run.
    hosts: HashSet<String>,
    /// MDM's own request (the update check) failed: the network, not a server, is in doubt.
    own_failed: bool,
    /// The causes whose notice showed this run.
    shown: HashSet<String>,
}

impl Watch {
    /// A connection of download `id` (None: MDM's own, the update check) to `url` failed so.
    pub fn failed(&mut self, id: Option<u64>, url: &url::Url, symptom: Symptom) {
        if let Some(h) = url.host_str() {
            self.hosts.insert(h.to_owned());
        }
        if id.is_none() {
            // #3335: said in the log, and kept for the next download that fails (no notice).
            tracing::info!(
                "network check: MDM's own request to {} failed ({symptom:?}); kept for the next download that fails",
                url.host_str().unwrap_or_default()
            );
        }
        self.own_failed |= id.is_none();
        self.waiting.push((id, symptom, url.clone()));
        if self.waiting.len() > MOST_WAITING {
            self.waiting.remove(0);
        }
    }

    /// Whether failures of `symptom` are worth a check: the system refused (sure), or more than
    /// one server failed, or MDM's own request did.
    fn worth(&self, symptom: Symptom) -> bool {
        symptom.sure() || self.own_failed || self.hosts.len() >= 2
    }

    /// The causes found since the last call; starts a check when one is due. `ctx` is woken when
    /// it ends.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<Finding> {
        if let Some(job) = &self.job {
            let done = job.slot.lock().ok().and_then(|mut s| s.take());
            if let Some(cause) = done {
                tracing::info!(
                    "network check: {:?} → {}",
                    job.symptom,
                    cause
                        .as_ref()
                        .map_or("nothing on this computer".into(), Cause::key)
                );
                self.answers.insert(job.symptom, (Instant::now(), cause));
                self.job = None;
            }
        }
        let mut out: Vec<Finding> = Vec::new();
        let mut keep = Vec::new();
        for (id, symptom, url) in std::mem::take(&mut self.waiting) {
            let answer = self
                .answers
                .get(&symptom)
                .filter(|(at, _)| at.elapsed() < FRESH);
            match answer {
                Some((_, cause)) if self.worth(symptom) => {
                    let Some(cause) = cause else { continue };
                    match out.iter_mut().find(|f| f.cause == *cause) {
                        Some(f) => f.ids.extend(id),
                        None => out.push(Finding {
                            cause: cause.clone(),
                            ids: id.into_iter().collect(),
                            show: false,
                        }),
                    }
                }
                _ => keep.push((id, symptom, url)),
            }
        }
        self.waiting = keep;
        // #3335: a notice is for the user's downloads. MDM's own request failing alone (the
        // update check at start, before the network is up) opens none: its cause stays for the
        // first download of the user's that fails, whose notice then shows.
        for f in &mut out {
            f.show = !f.ids.is_empty() && self.shown.insert(f.cause.key());
        }
        // A check runs for a download's failure only (MDM's own makes one worth it sooner).
        if self.job.is_none()
            && let Some((_, symptom, url)) = self.waiting.iter().find(|(id, s, _)| {
                id.is_some()
                    && self.worth(*s)
                    && self
                        .answers
                        .get(s)
                        .is_none_or(|(at, _)| at.elapsed() >= FRESH)
            })
        {
            self.job = Some(start(url.clone(), *symptom, ctx));
        }
        out
    }
}

/// A check on a thread of its own: [`gather`], then [`diagnose`].
fn start(url: url::Url, symptom: Symptom, ctx: &egui::Context) -> Job {
    let slot: Arc<Mutex<Option<Option<Cause>>>> = Arc::new(Mutex::new(None));
    let (out, ctx) = (slot.clone(), ctx.clone());
    let spawned = std::thread::Builder::new()
        .name("netcheck".into())
        .spawn(move || {
            let facts = gather(&url, symptom);
            tracing::info!(
                "network check facts: proxy {:?}, vpn {:?}, programs {:?}, {} blocking rule(s), own DNS {:?}",
                facts.proxy,
                facts.vpn,
                facts.found.iter().map(|f| &f.name).collect::<Vec<_>>(),
                facts.rules.len(),
                facts.own_dns
            );
            let cause = diagnose(symptom, &facts);
            if let Ok(mut s) = out.lock() {
                *s = Some(cause);
            }
            ctx.request_repaint();
        });
    if let Err(e) = spawned {
        tracing::warn!("network check: no thread for it: {e}");
        if let Ok(mut s) = slot.lock() {
            *s = Some(None);
        }
    }
    Job { symptom, slot }
}

/// Failures of MDM's own requests (the update check), noted where they happen for the window to
/// take ([`take_noted`]).
static NOTED: Mutex<Vec<(url::Url, Symptom)>> = Mutex::new(Vec::new());

/// MDM's own request to `url` failed with `e` (the update check): noted when it is a connection's
/// failure.
pub fn note(url: &str, e: &(dyn StdError + 'static)) {
    if let (Ok(url), Some(symptom)) = (url::Url::parse(url), of_causes(e)) {
        #[cfg(test)]
        EVER_NOTED.lock().unwrap().push(url.clone());
        if let Ok(mut noted) = NOTED.lock()
            && noted.len() < 16
        {
            noted.push((url, symptom));
        }
    }
}

/// Tests: every address [`note`] ever noted, which no window's tick takes away (`take_noted`
/// empties [`NOTED`], as the app's does).
#[cfg(test)]
static EVER_NOTED: Mutex<Vec<url::Url>> = Mutex::new(Vec::new());

/// Tests: whether [`note`] noted `url` at some point.
#[cfg(test)]
pub fn was_noted(url: &url::Url) -> bool {
    EVER_NOTED.lock().unwrap().contains(url)
}

/// The failures [`note`] noted since the last call.
pub fn take_noted() -> Vec<(url::Url, Symptom)> {
    NOTED
        .lock()
        .map(|mut n| std::mem::take(&mut *n))
        .unwrap_or_default()
}

// ---- The setup's self-check (#2544) ----------------------------------------------------------

/// What [`self_check`] found.
// Not called yet: the setup's `--self-check` (#2544) wires it in.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct SelfCheck {
    /// MDM reached its update server (any answer of the server's counts).
    pub connected: bool,
    /// The failure in the system's words (English, for a log), when it didn't.
    pub problem: Option<String>,
    /// Why, when this computer explains it.
    pub cause: Option<Cause>,
    /// The cause and its steps in the interface language ([`headline`], [`steps`]), for the
    /// setup's message.
    pub message: Option<String>,
}

/// The setup's self-check (#2544), not wired yet: one test connection to MDM's update server
/// (GitHub's API, the address the update check asks) through Options' proxy, DNS and network
/// adapter, and when it fails, the cause on this computer as a download's failure would get it.
/// Blocking (its own small runtime, about 20 s at most): call it from the self-check's thread,
/// never a window's. Nothing is sent but that one request.
///
/// To wire it in `--self-check`: call it after the other checks; `connected == false` with a
/// `message` is a problem to show (its words are ready); without a cause, a connection that
/// failed for no reason found here (offline, the server's trouble) is no reason to stop setup.
#[allow(dead_code)]
pub fn self_check() -> SelfCheck {
    let address = crate::help::LATEST;
    let failed = |problem: String, symptom: Option<Symptom>| {
        let url = url::Url::parse(address).expect("the update address is an address");
        let cause = symptom.and_then(|s| diagnose(s, &gather(&url, s)));
        let program = std::env::current_exe().unwrap_or_default();
        let message = cause.as_ref().map(|c| {
            format!(
                "{} {}",
                headline(c),
                steps(c, &program.display().to_string())
            )
        });
        SelfCheck {
            connected: false,
            problem: Some(problem),
            cause,
            message,
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => return failed(e.to_string(), None),
    };
    let net = mdm_engine::Options {
        connect_timeout: Duration::from_secs(15),
        read_timeout: Duration::from_secs(15),
        ..crate::settings::own_net()
    };
    let url = url::Url::parse(address).expect("the update address is an address");
    let client = match mdm_engine::http_client(&net, &url) {
        Ok(c) => c,
        Err(e) => return failed(e.to_string(), None),
    };
    let sent = runtime.block_on(async { client.get(url.as_str()).send().await });
    match sent {
        Ok(_) => SelfCheck {
            connected: true,
            problem: None,
            cause: None,
            message: None,
        },
        Err(e) => {
            let symptom = of_causes(&e);
            failed(e.to_string(), symptom)
        }
    }
}

// ---- The elevated helper (Windows) ------------------------------------------------------------

#[cfg_attr(not(windows), allow(dead_code))]
/// The switch an elevated copy of MDM starts with to turn off the Windows Firewall rules that
/// block its own outgoing connections ([`unblock_main`]).
pub const UNBLOCK: &str = "--firewall-unblock";

/// `--firewall-unblock`, started elevated by the notice's Unblock (Windows' admin prompt): turns
/// off every enabled Windows Firewall rule that blocks this very program's outgoing connections,
/// and nothing else. It takes no rule name or path from its command line: what it may change is
/// decided here, from its own program file, so no caller can make it weaken another rule. Exit
/// code 0 when done (none found counts), 2 when a rule couldn't be changed. Touches no data.
#[cfg(windows)]
pub fn unblock_main() -> std::process::ExitCode {
    let Ok(exe) = std::env::current_exe() else {
        return std::process::ExitCode::from(2);
    };
    match crate::win32::netcheck::disable_block_rules(&exe) {
        Ok(_) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::from(2),
    }
}

// ---- The notice ---------------------------------------------------------------------------

/// The notice's window id.
pub const ID: &str = "netcheck";
const W: f32 = 480.0;

/// Unblock's progress (Windows).
#[cfg_attr(not(windows), allow(dead_code))]
enum Unblocking {
    Not,
    Waiting(Arc<Mutex<Option<Result<(), String>>>>),
    Done,
    Failed(String),
}

/// The notice: the cause, its steps, and on Windows the buttons that help with it.
pub struct Notice {
    cause: Cause,
    headline: String,
    steps: String,
    unblocking: Unblocking,
}

impl Notice {
    pub fn new(cause: Cause) -> Notice {
        let program = std::env::current_exe().unwrap_or_default();
        let program = program.display().to_string();
        Notice {
            headline: headline(&cause),
            steps: format!("{} {}", steps(&cause, &program), then_resume()),
            cause,
            unblocking: Unblocking::Not,
        }
    }

    /// The text whole, for the phone's sheet (crate::dialogs::message).
    pub fn text(&self) -> String {
        format!("{}\n\n{}", self.headline, self.steps)
    }

    /// Unblock is offered: Windows Firewall rules block MDM.
    fn can_unblock(&self) -> bool {
        cfg!(windows) && matches!(self.cause, Cause::Rule { .. })
    }

    /// "Firewall settings" is offered: Windows' firewall is the one to change, or may be.
    fn can_open_firewall(&self) -> bool {
        cfg!(windows)
            && match &self.cause {
                Cause::Rule { .. } => true,
                Cause::Security { found, .. } => found
                    .as_ref()
                    .is_none_or(|f| f.product == Some(Product::WindowsSecurity)),
                _ => false,
            }
    }

    #[cfg(windows)]
    fn unblock(&mut self, ctx: &egui::Context) {
        let slot: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
        let (out, ctx) = (slot.clone(), ctx.clone());
        let _ = std::thread::Builder::new()
            .name("netcheck-unblock".into())
            .spawn(move || {
                let got = (|| {
                    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                    let code = crate::win32::run_elevated(&exe, UNBLOCK, false)?;
                    tracing::info!("network check: the unblock helper ended with {code}");
                    // What Windows Firewall says now, not what the helper said.
                    let left = crate::win32::netcheck::block_rules(&exe);
                    if left.is_empty() {
                        Ok(())
                    } else {
                        Err(left.join(", "))
                    }
                })();
                if let Ok(mut s) = out.lock() {
                    *s = Some(got);
                }
                ctx.request_repaint();
            });
        self.unblocking = Unblocking::Waiting(slot);
    }

    /// `Closed` when closed (OK, Escape, its title bar's button).
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<()> {
        if let Unblocking::Waiting(slot) = &self.unblocking
            && let Some(got) = slot.lock().ok().and_then(|mut s| s.take())
        {
            self.unblocking = match got {
                Ok(()) => Unblocking::Done,
                Err(why) => Unblocking::Failed(why),
            };
        }
        let status = match &self.unblocking {
            Unblocking::Not => None,
            // i18n: the network notice (#2545) while Windows asks for permission to turn off the firewall rule that blocks MDM
            Unblocking::Waiting(_) => Some(t("Waiting for Windows' permission...").to_owned()),
            // i18n: the network notice (#2545) once the Windows Firewall rule that blocked MDM is off
            Unblocking::Done => Some(t("The rule is off: MDM can connect again.").to_owned()),
            Unblocking::Failed(why) if why == "cancelled" => {
                // i18n: the network notice (#2545): the user answered No to Windows' permission prompt
                Some(t("The rule wasn't changed: Windows' permission was not given.").to_owned())
            }
            Unblocking::Failed(why) => Some(fmt(
                // i18n: the network notice (#2545): the firewall rule couldn't be turned off; {reason} = why (the system's words, or the rules still on)
                t("The rule wasn't changed ({reason})."),
                &[("reason", &ltr(why))],
            )),
        };
        let extra = crate::dialogs::grow_extra(ctx, ID);
        let busy = matches!(self.unblocking, Unblocking::Waiting(_));
        let (unblock, firewall) = (
            self.can_unblock() && !matches!(self.unblocking, Unblocking::Done),
            self.can_open_firewall(),
        );
        let (headline, steps) = (&self.headline, &self.steps);
        let mut pressed: Option<u8> = None;
        let out: Outcome<()> = question(
            ctx,
            ID,
            // i18n: the window's title (#2545): why MDM can't connect to servers, and what to do
            "Why MDM can't connect",
            [W, 112.0 + extra],
            false,
            winui::BG(),
            |ui, o: Pos2| {
                let p = ui.painter().clone();
                let right = o.x + W - 14.0;
                // The headline in bold, then the steps; the window grows with them.
                let bold = winui::tahoma_bold();
                let lines = winui::wrap_lines_font(&p, bold.clone(), headline, right - o.x - 14.0);
                let mut y = 24.0;
                for line in &lines {
                    winui::text_font(&p, bold.clone(), o.x + 14.0, o.y + y, line, winui::TEXT());
                    y += 15.0;
                }
                winui::readable(
                    ui,
                    r(o, 14.0, 10.0, W - 28.0, y - 10.0),
                    (ID, "headline"),
                    headline,
                );
                y += 6.0;
                let n = winui::readable_paragraph(
                    ui,
                    &p,
                    o.x + 14.0,
                    o.y + y,
                    steps,
                    winui::TEXT(),
                    right,
                    14.0,
                    (ID, "steps"),
                );
                y += 14.0 * n as f32;
                if let Some(status) = &status {
                    y += 6.0;
                    let n = winui::readable_paragraph(
                        ui,
                        &p,
                        o.x + 14.0,
                        o.y + y,
                        status,
                        winui::MUTED(),
                        right,
                        14.0,
                        (ID, "status"),
                    );
                    y += 14.0 * n as f32;
                }
                // As planned: one line of headline, two of steps, no status (y = 24 + 15 + 6 +
                // 28 = 73); the buttons 12 px under the text.
                let need = y - 14.0 + 12.0;
                crate::dialogs::grow_px(ui.ctx(), ID, need - 71.0);
                let by = 71.0 + extra + 6.0;
                let names = [
                    // i18n: the network notice's button (#2545): turns off the Windows Firewall rule that blocks MDM (Windows asks for permission)
                    "Unblock",
                    // i18n: the network notice's button (#2545): opens Windows' "Allow an app through Windows Firewall" page
                    "Firewall settings",
                    "OK",
                ];
                let shown = [unblock, firewall, true];
                let labels: Vec<(&str, f32)> = names
                    .iter()
                    .zip(shown)
                    .filter(|(_, on)| *on)
                    .map(|(n, _)| (*n, 80.0))
                    .collect();
                let at = winui::buttons_to_right(&p, W - 14.0, 8.0, &labels, 200.0);
                for (k, ((label, _), (x, w))) in labels.iter().zip(&at).enumerate() {
                    let last = k + 1 == labels.len();
                    let kind = if last {
                        ButtonKind::Default
                    } else {
                        ButtonKind::Normal
                    };
                    let disabled = busy && *label == "Unblock";
                    let resp = winui::button(ui, r(o, *x, by, *w, 23.0), label, kind, false, None);
                    if resp.clicked() && !disabled {
                        pressed = Some(match *label {
                            "Unblock" => 1,
                            "Firewall settings" => 2,
                            _ => 0,
                        });
                    }
                }
                if winui::enter_pressed(ui) || winui::escape_pressed(ui) {
                    pressed = Some(0);
                }
                Outcome::Open
            },
        );
        if !matches!(out, Outcome::Open) {
            return Outcome::Closed;
        }
        match pressed {
            Some(0) => Outcome::Closed,
            #[cfg(windows)]
            Some(1) => {
                self.unblock(ctx);
                Outcome::Open
            }
            #[cfg(windows)]
            Some(2) => {
                crate::win32::netcheck::open_allowed_apps();
                Outcome::Open
            }
            _ => Outcome::Open,
        }
    }
}

/// The notice `/show netcheck` opens: for `MDM_TEST_NETCHECK`'s made-up facts ([`forced`]), else
/// Avast blocking MDM.
pub fn shown_for_test() -> Notice {
    let (symptom, facts) = std::env::var("MDM_TEST_NETCHECK")
        .ok()
        .and_then(|s| forced(&s))
        .unwrap_or_else(|| forced("product:Avast Premium Security").expect("a known case"));
    let cause = diagnose(symptom, &facts).unwrap_or(Cause::NoName);
    Notice::new(cause)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, outgoing: bool) -> Found {
        Found::new(name, outgoing)
    }

    /// The system refusing a connection is told from its error code, on each system.
    #[test]
    fn blocked_codes() {
        assert!(blocked_code(10013, true));
        assert!(!blocked_code(10061, true)); // refused
        assert!(!blocked_code(1, true));
        assert!(blocked_code(1, false)); // EPERM
        assert!(blocked_code(13, false)); // EACCES
        assert!(!blocked_code(111, false)); // ECONNREFUSED
        assert_eq!(
            os_code_in(
                "An attempt was made to access a socket in a way forbidden by its access permissions. (os error 10013)"
            ),
            Some(10013)
        );
        assert_eq!(os_code_in("no code"), None);
        let own = if cfg!(windows) { 10013 } else { 1 };
        let io = io::Error::from_raw_os_error(own);
        assert_eq!(of_causes(&io), Some(Symptom::Blocked));
        let wrapped = io::Error::other(io::Error::from_raw_os_error(own));
        assert_eq!(of_causes(&wrapped), Some(Symptom::Blocked));
        let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
        assert_eq!(of_causes(&refused), Some(Symptom::Refused));
        let ftp = mdm_engine::Error::Net {
            kind: mdm_engine::NetKind::Connect,
            cause: format!("denied (os error {own})"),
        };
        assert_eq!(of_engine(&ftp), Some(Symptom::Blocked));
        let lost = mdm_engine::Error::Net {
            kind: mdm_engine::NetKind::Lost,
            cause: String::new(),
        };
        assert_eq!(of_engine(&lost), None);
        assert_eq!(of_engine(&mdm_engine::Error::DiskFull), None);
    }

    /// The table of known programs: each vendor's names as Security Center and the systems list
    /// them, and none taken for another.
    #[test]
    fn products_are_recognized() {
        use Product as P;
        for (name, product) in [
            ("Windows Defender", Some(P::WindowsSecurity)),
            ("Microsoft Defender Antivirus", Some(P::WindowsSecurity)),
            ("Avast Premium Security", Some(P::Avast)),
            ("Avast Free Antivirus", Some(P::Avast)),
            ("AVG Internet Security", Some(P::Avg)),
            ("AVG AntiVirus FREE", Some(P::Avg)),
            ("Kaspersky Premium", Some(P::Kaspersky)),
            ("Kaspersky Internet Security", Some(P::Kaspersky)),
            ("ESET Security", Some(P::Eset)),
            ("ESET Smart Security Premium", Some(P::Eset)),
            ("Norton 360", Some(P::Norton)),
            ("Norton Security", Some(P::Norton)),
            ("Bitdefender Total Security", Some(P::Bitdefender)),
            ("McAfee VirusScan", Some(P::McAfee)),
            ("360 Total Security", Some(P::Q360)),
            ("Little Snitch", Some(P::LittleSnitch)),
            ("LuLu", Some(P::LuLu)),
            ("OpenSnitch", Some(P::OpenSnitch)),
            ("ufw", Some(P::Ufw)),
            ("firewalld", Some(P::Firewalld)),
            ("nftables", Some(P::Nftables)),
            ("Malwarebytes", None),
            // Words that only contain a vendor's letters aren't it.
            ("Savgard Protect", None),
            ("Preset Shield", None),
            ("Tallulah AV", None),
        ] {
            assert_eq!(Product::recognize(name), product, "{name}");
        }
    }

    /// Every known program has its own steps, and the generic text names the program found.
    #[test]
    fn every_product_has_steps() {
        let program = r"C:\Programs\MDM\misterdownloadmanager.exe";
        let mut seen = HashSet::new();
        for name in [
            "Avast Premium Security",
            "AVG Internet Security",
            "Kaspersky Premium",
            "ESET Security",
            "Norton 360",
            "Bitdefender Total Security",
            "McAfee Total Protection",
            "Little Snitch",
            "LuLu",
            "OpenSnitch",
            "ufw",
            "Windows Defender",
        ] {
            let f = found(name, true);
            let s = product_steps(Some(&f), program);
            assert!(!s.contains('{'), "{name}: {s}");
            assert!(seen.insert(s.clone()), "{name}'s steps are another's: {s}");
        }
        let other = product_steps(Some(&found("Malwarebytes", true)), program);
        assert!(other.contains("Malwarebytes") && other.contains("misterdownloadmanager.exe"));
        let q = product_steps(Some(&found("360 Total Security", true)), program);
        assert!(q.contains("360 Total Security"), "{q}");
        assert!(!product_steps(None, program).is_empty());
    }

    #[test]
    fn diagnosis() {
        let none = Facts::default();
        // The system refused: a rule for MDM first, then the program that filters, else generic.
        let rule = Facts {
            rules: vec!["Block it".into()],
            found: vec![found("Avast Premium Security", true)],
            ..Facts::default()
        };
        assert!(matches!(
            diagnose(Symptom::Blocked, &rule),
            Some(Cause::Rule { .. })
        ));
        let avast = Facts {
            found: vec![
                found("Windows Defender", false),
                found("Avast Premium Security", true),
            ],
            ..Facts::default()
        };
        match diagnose(Symptom::Blocked, &avast) {
            Some(Cause::Security {
                found: Some(f),
                sure: true,
            }) => assert_eq!(f.product, Some(Product::Avast)),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            diagnose(Symptom::Blocked, &none),
            Some(Cause::Security {
                found: None,
                sure: true
            })
        );
        // No answer: a program that filters outgoing connections is the likely one; an
        // antivirus alone, or Windows' own, isn't blamed.
        match diagnose(Symptom::TimedOut, &avast) {
            Some(Cause::Security {
                found: Some(f),
                sure: false,
            }) => assert_eq!(f.product, Some(Product::Avast)),
            other => panic!("{other:?}"),
        }
        let only_av = Facts {
            found: vec![
                found("Windows Defender", true),
                found("Avast Free Antivirus", false),
            ],
            ..Facts::default()
        };
        assert_eq!(diagnose(Symptom::TimedOut, &only_av), None);
        assert_eq!(diagnose(Symptom::Refused, &none), None);
        // A proxy that doesn't answer explains any failure; one that answers, none.
        let proxy = |answers| Facts {
            proxy: Some(ProxyFact {
                address: "127.0.0.1:8080".into(),
                system: true,
                answers,
            }),
            ..Facts::default()
        };
        assert!(matches!(
            diagnose(Symptom::Refused, &proxy(Some(false))),
            Some(Cause::Proxy { system: true, .. })
        ));
        assert_eq!(diagnose(Symptom::Refused, &proxy(Some(true))), None);
        assert_eq!(diagnose(Symptom::Refused, &proxy(None)), None);
        // A VPN that is up.
        let vpn = Facts {
            vpn: Some("ProtonVPN".into()),
            ..Facts::default()
        };
        assert!(matches!(
            diagnose(Symptom::Reset, &vpn),
            Some(Cause::Vpn { .. })
        ));
        assert!(matches!(
            diagnose(Symptom::NoName, &vpn),
            Some(Cause::Vpn { .. })
        ));
        // Names: Options' DNS when the system's finds them; else no names at all.
        let dns = Facts {
            own_dns: Some("Cloudflare (DNS over HTTPS)".into()),
            system_dns_finds: Some(true),
            ..Facts::default()
        };
        assert!(matches!(
            diagnose(Symptom::NoName, &dns),
            Some(Cause::Dns { .. })
        ));
        assert_eq!(diagnose(Symptom::NoName, &none), Some(Cause::NoName));
        // A secure connection: another vendor's antivirus reading HTTPS; Windows' own isn't.
        assert!(matches!(
            diagnose(Symptom::Secure, &only_av),
            Some(Cause::Intercepted { found: Some(_) })
        ));
        let defender = Facts {
            found: vec![found("Windows Defender", false)],
            ..Facts::default()
        };
        assert_eq!(diagnose(Symptom::Secure, &defender), None);
    }

    /// A rule counts only when it is on, outgoing, blocking and for MDM's own program.
    #[test]
    fn rules_for_this_program() {
        let exe = Path::new(r"C:\Program Files\Mister Download Manager\misterdownloadmanager.exe");
        let rule = |program: &str, enabled, outbound, block| RuleSeen {
            name: "r".into(),
            enabled,
            outbound,
            block,
            program: program.into(),
        };
        let path = r"c:\program files\mister download manager\MisterDownloadManager.exe";
        assert!(blocks_program(&rule(path, true, true, true), exe));
        assert!(!blocks_program(&rule(path, false, true, true), exe));
        assert!(!blocks_program(&rule(path, true, false, true), exe));
        assert!(!blocks_program(&rule(path, true, true, false), exe));
        assert!(!blocks_program(&rule("", true, true, true), exe));
        assert!(!blocks_program(
            &rule(r"C:\Program Files\Other\other.exe", true, true, true),
            exe
        ));
        let vars = |n: &str| (n == "ProgramFiles").then(|| r"C:\Program Files".to_owned());
        assert_eq!(
            expand_vars(r"%ProgramFiles%\Mister Download Manager\x.exe", vars),
            r"C:\Program Files\Mister Download Manager\x.exe"
        );
        assert_eq!(expand_vars(r"%NotSet%\a", vars), r"%NotSet%\a");
        assert_eq!(expand_vars("50% off", vars), "50% off");
    }

    #[test]
    fn linux_firewall_files() {
        let on = "# comment\nENABLED=yes\nLOGLEVEL=low\n";
        let off = "ENABLED=no\n";
        let deny = "DEFAULT_INPUT_POLICY=\"DROP\"\nDEFAULT_OUTPUT_POLICY=\"DROP\"\n";
        let allow = "DEFAULT_OUTPUT_POLICY=\"ACCEPT\"\n";
        assert_eq!(ufw_blocks_out(on, deny), Some(true));
        assert_eq!(ufw_blocks_out(on, allow), Some(false));
        assert_eq!(ufw_blocks_out(off, deny), None);
        assert!(nft_drops_output(
            "table inet filter {\n chain input { type filter hook input priority 0; policy drop; }\n chain output {\n  type filter hook output priority 0; policy drop;\n }\n}"
        ));
        assert!(!nft_drops_output(
            "table inet filter {\n chain input { type filter hook input priority 0; policy drop; }\n chain output { type filter hook output priority 0; policy accept; }\n}"
        ));
        assert!(!nft_drops_output(
            "# chain output { hook output; policy drop; }"
        ));
    }

    #[test]
    fn vpn_adapters() {
        for name in [
            "ProtonVPN",
            "NordLynx",
            "wg0",
            "tun0",
            "WireGuard Tunnel",
            "Mullvad",
            "tailscale0",
            "ppp0",
        ] {
            assert!(vpn_like(name, true), "{name}");
        }
        assert!(vpn_like("utun4", true));
        assert!(!vpn_like("utun0", false));
        for name in [
            "Ethernet",
            "Wi-Fi",
            "eth0",
            "wlan0",
            "en0",
            "tunnel-ish",
            "wgx",
            "Laptop",
        ] {
            assert!(!vpn_like(name, true), "{name}");
        }
    }

    #[test]
    fn forced_cases_and_their_words() {
        let program = "/opt/mdm/misterdownloadmanager";
        for spec in [
            "rule",
            "blocked",
            "product:Avast Premium Security",
            "maybe:ESET Security",
            "proxy:127.0.0.1:8080",
            "vpn:ProtonVPN",
            "dns:Cloudflare",
            "name",
            "tls:Kaspersky Premium",
        ] {
            let (symptom, facts) = forced(spec).unwrap_or_else(|| panic!("{spec}"));
            let cause = diagnose(symptom, &facts).unwrap_or_else(|| panic!("{spec}: no cause"));
            for text in [short(&cause), headline(&cause), steps(&cause, program)] {
                assert!(!text.is_empty() && !text.contains('{'), "{spec}: {text}");
            }
        }
        assert!(forced("product:").is_none());
        assert!(forced("nonsense").is_none());
    }

    /// One failure of an unsure kind blames nothing; a second server's, or MDM's own, does; a
    /// refusal by the system at once. Each cause's notice once.
    #[test]
    fn checks_wait_for_a_pattern_and_notices_show_once() {
        let ctx = egui::Context::default();
        let a = url::Url::parse("https://a.example/f").unwrap();
        let b = url::Url::parse("https://b.example/f").unwrap();
        let mut w = Watch::default();
        w.failed(Some(1), &a, Symptom::TimedOut);
        assert!(w.poll(&ctx).is_empty());
        assert!(w.job.is_none(), "one server's failure starts no check");
        // The answer a check would give, as if it had run.
        let cause = Cause::Vpn {
            adapter: "wg0".into(),
        };
        w.answers
            .insert(Symptom::TimedOut, (Instant::now(), Some(cause.clone())));
        w.failed(Some(2), &b, Symptom::TimedOut);
        let found = w.poll(&ctx);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ids, vec![1, 2]);
        assert!(found[0].show);
        w.failed(Some(3), &b, Symptom::TimedOut);
        let again = w.poll(&ctx);
        assert_eq!(again[0].ids, vec![3]);
        assert!(!again[0].show, "its notice showed already");
        // The system's refusal is checked at once.
        let mut w = Watch::default();
        w.failed(Some(9), &a, Symptom::Blocked);
        assert!(w.worth(Symptom::Blocked) && !w.worth(Symptom::Refused));
    }

    /// #3335: MDM's own request failing at start (the update check with no internet yet) and no
    /// download of the user's: no notice opens, and no check runs for it alone. The cause waits
    /// for the user's first download that fails, whose notice then shows.
    #[test]
    fn own_request_failing_alone_opens_no_notice() {
        let ctx = egui::Context::default();
        let feed = url::Url::parse("https://api.github.com/repos/x/y/releases/latest").unwrap();
        // A check's answer for that kind of failure, as if one had run.
        let answer = || (Instant::now(), Some(Cause::NoName));
        // Nothing but the update check failed: no notice, and no check started for it.
        let mut w = Watch::default();
        w.failed(None, &feed, Symptom::NoName);
        w.answers.insert(Symptom::NoName, answer());
        let found = w.poll(&ctx);
        assert!(
            found.iter().all(|f| !f.show),
            "a notice for MDM's own request alone: {found:?}"
        );
        // The user's download fails the same way: its notice shows, once.
        let file = url::Url::parse("https://files.example/a.bin").unwrap();
        w.failed(Some(7), &file, Symptom::NoName);
        let found = w.poll(&ctx);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].ids, vec![7]);
        assert!(found[0].show, "the download's failure opens the notice");
        // With no answer yet, the update check's failure alone starts no check.
        let mut w = Watch::default();
        w.failed(None, &feed, Symptom::NoName);
        w.poll(&ctx);
        assert!(
            w.job.is_none(),
            "a check started for the update check alone"
        );
    }

    /// The real queries, read-only, on this computer: `cargo test -p mdm-app --lib
    /// netcheck::tests::this_computer -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn this_computer() {
        let url = url::Url::parse("https://api.github.com/").unwrap();
        let started = Instant::now();
        let facts = gather(&url, Symptom::Blocked);
        println!("{facts:#?}\n({} ms)", started.elapsed().as_millis());
        println!("blocked → {:?}", diagnose(Symptom::Blocked, &facts));
        println!("timed out → {:?}", diagnose(Symptom::TimedOut, &facts));
    }
}
