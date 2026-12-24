//! The app and its monitor over a TCP connection on 127.0.0.1, where Windows has no Unix domain
//! sockets (#2649). minidumper meets on an `AF_UNIX` socket, which Windows has only from Windows 10
//! 1803: on Windows 7 and 8.x (the Windows 7 build, docs/windows-7.md) and on Windows 10 before 1803
//! its monitor can't listen ("os error 10047", an address family the system doesn't support), and
//! the session went without crash reports. There the monitor listens on 127.0.0.1 instead, with
//! minidumper's own messages and dump requests, so everything above the connection (the app's
//! [`crate::client::Reporter`], the monitor's handler) is the same.
//!
//! - **Where:** the monitor listens on 127.0.0.1 (never another address: nothing outside the
//!   computer can reach it, and Windows' firewall never asks) on a port the system picks, and
//!   writes `<port> <secret>` to the port file beside the socket's path (in the user's own temp
//!   folder, [`port_file`]); the app reads it there.
//! - **Who:** the secret is 32 random bytes the monitor made, which only the user's own programs
//!   can read from their temp folder. A connection must send it first, within
//!   [`HELLO_WITHIN`], or it is closed unheard: another user's program on the same computer (any
//!   program can connect to 127.0.0.1) can't send it messages or ask for dumps.
//! - **What:** a dump is written only of the app the monitor watches (`--parent`): a request
//!   naming another process is answered, and nothing is written.
//!
//! Where Windows has Unix domain sockets (Windows 10 1803 and later, Linux, macOS) the monitor
//! uses minidumper's socket, as before: this is only taken where that socket can't be opened,
//! or where the build has none (Windows 7's), or `MDM_TEST_CRASH_LOOPBACK=1` asks for it (tests).
//!
//! The messages are minidumper's (its `Header`: a kind and a length, then the body; a dump
//! request is the crashed thread's `EXCEPTION_POINTERS` address, process, thread and exception
//! code, and the monitor writes the dump with minidump-writer as minidumper's server does), so
//! the two connections behave alike: one that asked for a dump stays open after it, since the app
//! may live on (a freeze), and what it says next comes over it (#3407).

use std::io::{IoSlice, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use minidumper::{Error, LoopAction, ServerHandler};

/// The testing variable that takes this connection where Unix domain sockets work too.
pub const TEST_VAR: &str = "MDM_TEST_CRASH_LOOPBACK";

/// minidumper's message kinds (its `ipc.rs`): the same numbers, so the messages read the same.
const CRASH: u32 = 0;
const CRASH_ACK: u32 = 1;
const PING: u32 = 2;
const PONG: u32 = 3;
/// The app's own kinds (`send_message`) come after minidumper's.
const USER: u32 = 4;

/// What a connection sends first: this, then the secret.
const MAGIC: &[u8; 8] = b"MDMCRSH1";
const SECRET: usize = 32;
/// The monitor's answer to a right secret.
const WELCOME: u8 = 1;
/// How long a connection may take to send its secret, and the app to hear the answer.
const HELLO_WITHIN: Duration = Duration::from_secs(3);
/// The largest message read: the app's are a few kB (its log's last lines, 24 kB); more is no
/// message of the app's.
const MAX_MESSAGE: u32 = 4 << 20;
/// A dump request: `EXCEPTION_POINTERS` (as 64 bits on both processors), process, thread, code.
const DUMP_REQUEST: usize = 8 + 4 + 4 + 4;

/// Windows' WSAEAFNOSUPPORT: the system has no such address family (no `AF_UNIX`).
const NO_UNIX_SOCKETS: i32 = 10047;

/// Is this connection the one to use from the start: the Windows 7 build (Windows 7 and 8.x
/// have no Unix domain sockets at all), or a test asking for it. Elsewhere it is taken only
/// when the socket can't be opened ([`unsupported`]). (This crate's own unit tests check the
/// socket in the Windows 7 build too, on the newer Windows CI runs them on.)
pub fn forced() -> bool {
    (cfg!(target_vendor = "win7") && !cfg!(test))
        || std::env::var_os(TEST_VAR).is_some_and(|v| v == "1")
}

/// Did minidumper's socket fail because this Windows has no Unix domain sockets?
pub fn unsupported(e: &Error) -> bool {
    matches!(e, Error::Io(io) if io.raw_os_error() == Some(NO_UNIX_SOCKETS))
}

/// The port file for the socket at `socket`: beside it, in the user's own temp folder.
pub fn port_file(socket: &Path) -> PathBuf {
    socket.with_extension("port")
}

fn header(kind: u32, size: u32) -> [u8; 8] {
    let mut h = [0u8; 8];
    h[..4].copy_from_slice(&kind.to_ne_bytes());
    h[4..].copy_from_slice(&size.to_ne_bytes());
    h
}

fn read_header(stream: &mut impl Read) -> std::io::Result<(u32, u32)> {
    let mut h = [0u8; 8];
    stream.read_exact(&mut h)?;
    let word = |i: usize| u32::from_ne_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
    Ok((word(0), word(4)))
}

fn protocol(what: &'static str) -> Error {
    Error::ProtocolError(what)
}

/// The port file's text: the port, and the secret in hex.
fn port_text(port: u16, secret: &[u8; SECRET]) -> String {
    let hex: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    format!("{port} {hex}\n")
}

/// The port file's port and secret; None for anything else (a file being replaced, another
/// program's).
fn parse_port_text(text: &str) -> Option<(u16, [u8; SECRET])> {
    let mut words = text.split_whitespace();
    let port = words.next()?.parse::<u16>().ok().filter(|p| *p != 0)?;
    let hex = words.next()?.as_bytes();
    if hex.len() != SECRET * 2 || words.next().is_some() {
        return None;
    }
    let mut secret = [0u8; SECRET];
    for (i, pair) in hex.chunks(2).enumerate() {
        let s = std::str::from_utf8(pair).ok()?;
        secret[i] = u8::from_str_radix(s, 16).ok()?;
    }
    Some((port, secret))
}

/// Compared without stopping at the first difference.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The app's side of the connection: minidumper's `Client` calls, over TCP.
pub struct Client {
    stream: TcpStream,
}

impl Client {
    /// Connect to the monitor whose socket would be `socket`, by its port file. The file not
    /// there yet, or nothing listening yet, is the monitor starting (`NotFound`,
    /// `ConnectionRefused`: the app tries again); a monitor that doesn't take the secret
    /// closes the connection.
    pub fn connect(socket: &Path) -> Result<Client, Error> {
        let not_yet = || std::io::Error::from(std::io::ErrorKind::NotFound);
        let text = std::fs::read_to_string(port_file(socket))?;
        let (port, secret) = parse_port_text(&text).ok_or_else(not_yet)?;
        let mut stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
        let _ = stream.set_nodelay(true);
        let mut hello = [0u8; MAGIC.len() + SECRET];
        hello[..MAGIC.len()].copy_from_slice(MAGIC);
        hello[MAGIC.len()..].copy_from_slice(&secret);
        stream.write_all(&hello)?;
        stream.set_read_timeout(Some(HELLO_WITHIN))?;
        let mut answer = [0u8; 1];
        stream.read_exact(&mut answer)?;
        if answer[0] != WELCOME {
            return Err(protocol("the monitor didn't take the connection"));
        }
        // A dump takes the time it takes; the answers after it are waited for as minidumper
        // waits for its own.
        stream.set_read_timeout(None)?;
        Ok(Client { stream })
    }

    /// One message: its header and body in one send, as minidumper sends its own (messages
    /// from several threads don't mix).
    fn send(&self, kind: u32, body: &[u8]) -> Result<(), Error> {
        let size = u32::try_from(body.len()).map_err(|_| protocol("message too large"))?;
        let h = header(kind, size);
        let mut bufs = [IoSlice::new(&h), IoSlice::new(body)];
        let mut bufs = &mut bufs[..];
        let mut stream = &self.stream;
        while !bufs.is_empty() {
            let n = stream.write_vectored(bufs)?;
            if n == 0 {
                return Err(Error::Io(std::io::ErrorKind::WriteZero.into()));
            }
            IoSlice::advance_slices(&mut bufs, n);
        }
        Ok(())
    }

    fn answer(&self, want: u32, what: &'static str) -> Result<(), Error> {
        let mut stream = &self.stream;
        let (kind, _) = read_header(&mut stream)?;
        if kind == want {
            Ok(())
        } else {
            Err(protocol(what))
        }
    }

    /// minidumper's `send_message`.
    pub fn send_message(&self, kind: u32, buf: impl AsRef<[u8]>) -> Result<(), Error> {
        let kind = kind
            .checked_add(USER)
            .ok_or_else(|| protocol("message kind"))?;
        self.send(kind, buf.as_ref())
    }

    /// minidumper's `ping`: answered once the monitor has read everything sent before it.
    pub fn ping(&self) -> Result<(), Error> {
        self.send(PING, &[])?;
        self.answer(PONG, "received invalid response to ping")
    }

    /// minidumper's `request_dump`: the monitor writes this process's dump at `context`, and
    /// answers when it is done. Nothing allocated: a crash handler calls it.
    pub fn request_dump(&self, context: &crash_handler::CrashContext) -> Result<(), Error> {
        let mut req = [0u8; DUMP_REQUEST];
        req[..8].copy_from_slice(&(context.exception_pointers as usize as u64).to_le_bytes());
        req[8..12].copy_from_slice(&context.process_id.to_le_bytes());
        req[12..16].copy_from_slice(&context.thread_id.to_le_bytes());
        req[16..20].copy_from_slice(&context.exception_code.to_le_bytes());
        self.send(CRASH, &req)?;
        self.answer(CRASH_ACK, "received invalid response to crash")
    }
}

/// A dump request as the app sent it.
#[derive(Debug, PartialEq, Eq)]
struct DumpRequest {
    exception_pointers: u64,
    process_id: u32,
    thread_id: u32,
    exception_code: i32,
}

impl DumpRequest {
    fn read(b: &[u8]) -> Option<DumpRequest> {
        let b: &[u8; DUMP_REQUEST] = b.try_into().ok()?;
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let mut ptr = [0u8; 8];
        ptr.copy_from_slice(&b[..8]);
        Some(DumpRequest {
            exception_pointers: u64::from_le_bytes(ptr),
            process_id: u32_at(8),
            thread_id: u32_at(12),
            exception_code: u32_at(16) as i32,
        })
    }
}

/// What the connections share.
struct Shared {
    handler: Box<dyn ServerHandler>,
    secret: [u8; SECRET],
    /// The app's process: the only one whose dump is written.
    parent: Option<u32>,
    /// The port file: gone once the app has left (the handler may end the process at once).
    file: PathBuf,
    clients: AtomicUsize,
    done: AtomicBool,
    exit: mpsc::Sender<()>,
}

impl Shared {
    fn exit(&self) {
        self.done.store(true, Ordering::Release);
        let _ = self.exit.send(());
    }
}

/// Listen on 127.0.0.1 for the app of the socket `socket` (its port file beside it) and serve
/// it with `handler` until the handler says to stop, as minidumper's `Server::run` does. Only
/// `parent`'s dumps are written (None: any process's, for tests of this module alone).
pub fn serve(
    socket: &Path,
    parent: Option<u32>,
    handler: Box<dyn ServerHandler>,
) -> Result<(), String> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .map_err(|e| format!("no port on 127.0.0.1: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut secret = [0u8; SECRET];
    getrandom::fill(&mut secret).map_err(|e| format!("no random secret: {e}"))?;
    // Written whole, then put in place: the app never reads half of it.
    let file = port_file(socket);
    sweep_old_port_files(&file);
    let staging = file.with_extension(format!("port-{}", std::process::id()));
    std::fs::write(&staging, port_text(port, &secret))
        .and_then(|()| std::fs::rename(&staging, &file))
        .map_err(|e| {
            let _ = std::fs::remove_file(&staging);
            format!("the port file {}: {e}", file.display())
        })?;
    tracing::info!("crash monitor: listening on 127.0.0.1");
    let (exit, exited) = mpsc::channel();
    let shared = Arc::new(Shared {
        handler,
        secret,
        parent,
        file: file.clone(),
        clients: AtomicUsize::new(0),
        done: AtomicBool::new(false),
        exit,
    });
    let accepting = {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("crash monitor accept".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if shared.done.load(Ordering::Acquire) {
                        return;
                    }
                    match conn {
                        Ok(stream) => {
                            let shared = shared.clone();
                            let spawned = std::thread::Builder::new()
                                .name("crash monitor connection".into())
                                .spawn(move || connection(stream, &shared));
                            if let Err(e) = spawned {
                                tracing::error!("crash monitor: no thread for a connection: {e}");
                            }
                        }
                        Err(e) => tracing::warn!("crash monitor: a connection failed: {e}"),
                    }
                }
            })
            .map_err(|e| e.to_string())
    };
    let result = match accepting {
        Ok(_) => {
            let _ = exited.recv();
            // The accepting thread waits for a connection: one wakes it, and it ends.
            let _ = TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_secs(1),
            );
            Ok(())
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&file);
    result
}

/// How old a port file is when it can only be a monitor's that was ended before it could take
/// it away (the computer shutting down, a monitor killed): the app reads its port file within
/// its first minute only.
const STALE_PORT_FILE: Duration = Duration::from_secs(24 * 3600);

/// Remove other monitors' port files beside `file` older than [`STALE_PORT_FILE`].
fn sweep_old_port_files(file: &Path) {
    let Some(dir) = file.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        let ours = name.starts_with("mdm-crash-") && name.ends_with(".port");
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE_PORT_FILE);
        if ours && old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Serve one connection: its secret first, then its messages until it closes.
fn connection(mut stream: TcpStream, shared: &Shared) {
    let _ = stream.set_nodelay(true);
    let mut hello = [0u8; MAGIC.len() + SECRET];
    let heard = stream
        .set_read_timeout(Some(HELLO_WITHIN))
        .and_then(|()| stream.read_exact(&mut hello));
    let welcome = heard.is_ok()
        && same(&hello[..MAGIC.len()], MAGIC)
        && same(&hello[MAGIC.len()..], &shared.secret);
    if !welcome {
        tracing::warn!("crash monitor: a connection without the secret was closed");
        return;
    }
    if stream.write_all(&[WELCOME]).is_err() || stream.set_read_timeout(None).is_err() {
        return;
    }
    let handler = shared.handler.as_ref();
    let clients = shared.clients.fetch_add(1, Ordering::AcqRel) + 1;
    if handler.on_client_connected(clients) == LoopAction::Exit {
        shared.exit();
        return;
    }
    // This connection said something: it is the app's, not a try caught halfway.
    let mut spoke = false;
    while let Ok((kind, size)) = read_header(&mut stream) {
        if size > MAX_MESSAGE {
            tracing::warn!("crash monitor: a message of {size} bytes: the connection is closed");
            break;
        }
        let mut body = handler.message_alloc();
        body.resize(size as usize, 0);
        if stream.read_exact(&mut body).is_err() {
            break;
        }
        match kind {
            CRASH => {
                spoke = true;
                let action = dump(&body, shared);
                if stream.write_all(&header(CRASH_ACK, 0)).is_err() {
                    tracing::error!("crash monitor: the dump's answer wasn't sent");
                }
                if action == LoopAction::Exit {
                    shared.exit();
                    return;
                }
                // The connection goes on, as with minidumper's server: a frozen app that asked
                // for its dump lives on, and its recovery, a later crash and its clean close
                // still come over it (#3407). A crashed app's closes as its process ends.
            }
            PING => {
                if stream.write_all(&header(PONG, 0)).is_err() {
                    break;
                }
            }
            PONG => {}
            k if k >= USER => {
                spoke = true;
                handler.on_message(k - USER, body);
            }
            _ => {}
        }
    }
    drop(stream);
    let clients = shared.clients.fetch_sub(1, Ordering::AcqRel) - 1;
    // The app has left (it said something, and no other connection is open): its port file goes
    // now, before the handler hears it (the monitor's window may end the process right after).
    if spoke && clients == 0 {
        let _ = std::fs::remove_file(&shared.file);
    }
    if handler.on_client_disconnected(clients) == LoopAction::Exit {
        shared.exit();
    }
}

/// Write the dump a request asks for, as minidumper's server does, and tell the handler.
fn dump(body: &[u8], shared: &Shared) -> LoopAction {
    let Some(req) = DumpRequest::read(body) else {
        tracing::error!("crash monitor: a dump request of {} bytes", body.len());
        return LoopAction::Continue;
    };
    if shared.parent.is_some_and(|p| p != req.process_id) {
        tracing::error!(
            "crash monitor: a dump of process {} was asked for, not of the app's: refused",
            req.process_id
        );
        return LoopAction::Continue;
    }
    let handler = shared.handler.as_ref();
    let (mut file, path) = match handler.create_minidump_file() {
        Ok(f) => f,
        Err(e) => {
            tracing::error!("crash monitor: no file for the dump: {e}");
            return LoopAction::Continue;
        }
    };
    // The pointers are the app's, read by MiniDumpWriteDump from its memory (the app waits for
    // the answer, so they stay valid meanwhile), as with minidumper's own requests.
    let context = crash_handler::CrashContext {
        exception_pointers: req.exception_pointers as usize as *const _,
        process_id: req.process_id,
        thread_id: req.thread_id,
        exception_code: req.exception_code,
    };
    let result = minidump_writer::minidump_writer::MinidumpWriter::dump_crash_context(
        &context, None, &mut file,
    );
    handler.on_minidump_created(
        result
            .map(|()| minidumper::MinidumpBinary {
                file,
                path,
                contents: None,
            })
            .map_err(Error::from),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    /// What the handler heard, for the tests.
    #[derive(Default)]
    struct Heard {
        messages: Vec<(u32, Vec<u8>)>,
        connected: usize,
        disconnected: usize,
        dumps: usize,
    }

    struct Record(Arc<Mutex<Heard>>, PathBuf);

    impl ServerHandler for Record {
        fn create_minidump_file(&self) -> Result<(std::fs::File, PathBuf), std::io::Error> {
            let path = self.1.join("test.dmp");
            Ok((std::fs::File::create(&path)?, path))
        }
        fn on_minidump_created(
            &self,
            result: Result<minidumper::MinidumpBinary, Error>,
        ) -> LoopAction {
            if result.is_ok() {
                self.0.lock().unwrap().dumps += 1;
            }
            LoopAction::Continue
        }
        fn on_message(&self, kind: u32, buffer: Vec<u8>) {
            self.0.lock().unwrap().messages.push((kind, buffer));
        }
        fn on_client_connected(&self, _: usize) -> LoopAction {
            self.0.lock().unwrap().connected += 1;
            LoopAction::Continue
        }
        fn on_client_disconnected(&self, n: usize) -> LoopAction {
            self.0.lock().unwrap().disconnected += 1;
            if n == 0 {
                LoopAction::Exit
            } else {
                LoopAction::Continue
            }
        }
    }

    /// A monitor on a thread of its own, and a client once it listens.
    fn monitor(
        dir: &Path,
        parent: Option<u32>,
    ) -> (
        Arc<Mutex<Heard>>,
        PathBuf,
        std::thread::JoinHandle<Result<(), String>>,
    ) {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let socket = dir.join("mdm-crash-1.sock");
        let served = {
            let (socket, handler) = (
                socket.clone(),
                Box::new(Record(heard.clone(), dir.to_path_buf())),
            );
            std::thread::spawn(move || serve(&socket, parent, handler))
        };
        (heard, socket, served)
    }

    fn client(socket: &Path) -> Client {
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            match Client::connect(socket) {
                Ok(c) => return c,
                Err(e) if Instant::now() > limit => panic!("the monitor never listened: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    #[test]
    fn the_port_file_says_the_port_and_the_secret() {
        let secret: [u8; SECRET] = std::array::from_fn(|i| i as u8 * 7);
        let text = port_text(51234, &secret);
        assert_eq!(parse_port_text(&text), Some((51234, secret)));
        // Anything else is the monitor not there yet.
        assert_eq!(parse_port_text(""), None);
        assert_eq!(parse_port_text("51234"), None);
        assert_eq!(parse_port_text("0 00"), None);
        assert_eq!(parse_port_text(&text.replace(' ', " x")), None);
        assert_eq!(parse_port_text(&format!("{} extra", text.trim())), None);
    }

    /// Port files of monitors ended before they could take them away go once a day old; others'
    /// files, and fresh ones, stay.
    #[test]
    fn old_port_files_are_swept() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, age: Duration| {
            let p = dir.path().join(name);
            std::fs::write(&p, "1 2").unwrap();
            let when = std::time::SystemTime::now() - age;
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(when)
                .unwrap();
            p
        };
        let day = Duration::from_secs(24 * 3600);
        let stale = file("mdm-crash-11.port", day * 2);
        let fresh = file("mdm-crash-12.port", Duration::from_secs(60));
        let other = file("someone-else.port", day * 2);
        sweep_old_port_files(&dir.path().join("mdm-crash-13.port"));
        assert!(!stale.exists());
        assert!(fresh.exists());
        assert!(other.exists());
    }

    #[test]
    fn only_windows_without_unix_sockets_is_unsupported() {
        let raw = |n| Error::Io(std::io::Error::from_raw_os_error(n));
        assert!(unsupported(&raw(10047)));
        // #476's refusal (an invalid argument) is the system refusing a socket it has.
        assert!(!unsupported(&raw(10022)));
        assert!(!unsupported(&raw(2)));
    }

    #[test]
    fn a_dump_request_reads_back() {
        let req = DumpRequest {
            exception_pointers: 0x1234_5678_9abc,
            process_id: 42,
            thread_id: 7,
            exception_code: 0xC000_0005_u32 as i32,
        };
        let mut b = [0u8; DUMP_REQUEST];
        b[..8].copy_from_slice(&req.exception_pointers.to_le_bytes());
        b[8..12].copy_from_slice(&req.process_id.to_le_bytes());
        b[12..16].copy_from_slice(&req.thread_id.to_le_bytes());
        b[16..20].copy_from_slice(&req.exception_code.to_le_bytes());
        assert_eq!(DumpRequest::read(&b), Some(req));
        assert_eq!(DumpRequest::read(&b[..19]), None);
    }

    /// The app's messages reach the handler in order, a ping waits for them, and the app's
    /// leaving ends the monitor and takes its port file away.
    #[test]
    fn messages_and_leaving_go_through() {
        let dir = tempfile::tempdir().unwrap();
        let (heard, socket, served) = monitor(dir.path(), None);
        let app = client(&socket);
        app.send_message(1, b"{\"a\":1}").unwrap();
        app.send_message(7, vec![b'x'; 30_000]).unwrap();
        app.ping().unwrap();
        {
            let h = heard.lock().unwrap();
            assert_eq!(h.connected, 1);
            assert_eq!(h.messages.len(), 2);
            assert_eq!(h.messages[0], (1, b"{\"a\":1}".to_vec()));
            assert_eq!(h.messages[1].0, 7);
            assert_eq!(h.messages[1].1.len(), 30_000);
        }
        assert!(port_file(&socket).is_file());
        drop(app);
        served.join().unwrap().unwrap();
        assert_eq!(heard.lock().unwrap().disconnected, 1);
        assert!(!port_file(&socket).exists(), "the port file stayed behind");
    }

    /// A connection without the secret (any program can connect to 127.0.0.1) is closed
    /// unheard; the app's own is served after it.
    #[test]
    fn a_connection_without_the_secret_is_closed_unheard() {
        let dir = tempfile::tempdir().unwrap();
        let (heard, socket, served) = monitor(dir.path(), None);
        // Once it listens.
        drop(client_until_listening(&socket));
        let text = std::fs::read_to_string(port_file(&socket)).unwrap();
        let (port, mut secret) = parse_port_text(&text).unwrap();
        secret[0] ^= 1;
        let mut stranger = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stranger.write_all(MAGIC).unwrap();
        stranger.write_all(&secret).unwrap();
        // A message as if welcomed; the monitor closes the connection instead.
        let _ = stranger.write_all(&header(USER + 1, 2));
        let _ = stranger.write_all(b"{}");
        let mut answer = [0u8; 1];
        stranger
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        assert!(
            !matches!(stranger.read(&mut answer), Ok(1)),
            "the monitor welcomed a wrong secret"
        );
        let app = client(&socket);
        app.ping().unwrap();
        assert!(
            heard.lock().unwrap().messages.is_empty(),
            "the stranger's message was heard"
        );
        drop(app);
        served.join().unwrap().unwrap();
    }

    /// A plain connection, once the monitor listens: it sends no secret (the monitor closes it
    /// after [`HELLO_WITHIN`], never counting it as the app's).
    fn client_until_listening(socket: &Path) -> TcpStream {
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some((port, _)) = std::fs::read_to_string(port_file(socket))
                .ok()
                .and_then(|t| parse_port_text(&t))
                && let Ok(s) = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            {
                return s;
            }
            assert!(Instant::now() < limit, "the monitor never listened");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A dump asked for another process than the app's is refused: no dump, and the answer
    /// still comes (the asking thread doesn't hang).
    #[test]
    fn a_dump_of_another_process_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (heard, socket, served) = monitor(dir.path(), Some(std::process::id()));
        let app = client(&socket);
        let context = crash_handler::CrashContext {
            exception_pointers: std::ptr::null(),
            process_id: std::process::id().wrapping_add(4),
            thread_id: 1,
            exception_code: 0,
        };
        app.request_dump(&context).unwrap();
        assert_eq!(heard.lock().unwrap().dumps, 0);
        drop(app);
        served.join().unwrap().unwrap();
    }

    /// A dump of the app itself (here: this test's process, with no exception) is written.
    #[test]
    fn a_dump_of_the_app_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (heard, socket, served) = monitor(dir.path(), Some(std::process::id()));
        let app = client(&socket);
        let context = crash_handler::CrashContext {
            exception_pointers: std::ptr::null(),
            process_id: std::process::id(),
            thread_id: 0,
            exception_code: 0,
        };
        app.request_dump(&context).unwrap();
        assert_eq!(heard.lock().unwrap().dumps, 1);
        let size = std::fs::metadata(dir.path().join("test.dmp"))
            .unwrap()
            .len();
        assert!(size > 1000, "a dump of {size} bytes");
        drop(app);
        served.join().unwrap().unwrap();
    }
}
