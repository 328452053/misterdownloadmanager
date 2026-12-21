//! Crash and freeze reports, the app's side (mdm-crash has the rest). At start MDM launches its
//! monitor (itself with `--crash-monitor`), which writes a minidump when MDM:
//! - crashes natively (win32.rs / unix.rs catch it through crash-handler),
//! - panics (the hook here sends the message, then asks for the dump),
//! - or freezes: a watchdog thread sees a frame of the window run past [`FREEZE_AFTER`] and asks
//!   for a dump of every thread while MDM is still stuck (a deadlock, an endless loop). A frame
//!   is two timed stretches: the app's logic (commands and the clock, which egui runs alone while
//!   the main window is minimized) and its UI. The waits between frames aren't timed, nor, on
//!   macOS, the time a system Open or Save dialog is open ([`system_dialog`]) or the window
//!   thread is back in the system's event loop with a stretch open ([`loop_seen`]).
//!
//! The monitor then shows the report window (crashui.rs). Without a monitor (it couldn't start)
//! MDM runs on, and a panic still leaves a text report.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mdm_crash::client::Reporter;
use mdm_crash::protocol::{AppState, Busy, Freeze, Panic, Session};

/// A frame running this long is a freeze (Windows calls a window "Not responding" after 5 s).
pub const FREEZE_AFTER: Duration = Duration::from_secs(8);

/// A stretch of a frame running this long is logged (with what it was doing): the window
/// answered, but slowly enough to be felt (#1063 took seconds per frame before it froze).
const SLOW_FRAME: Duration = Duration::from_millis(500);

/// The first minute after the computer wakes is the computer's: its disk, its network and its
/// screen come back, and MDM's memory, given back while it waited in the notification area
/// (#72), is read back in. Two windows hidden there didn't answer for 16 and 23 s right after a
/// wake, and the separate monitor process couldn't even take their dump until the same moment
/// (#574, #613): most likely the computer wasn't running MDM yet. A frame stalled then is
/// logged, and reported only if it is still stuck [`FREEZE_AFTER`] past this.
const WAKE_GRACE: Duration = Duration::from_secs(60);

/// The first three minutes of a start with the session are the computer's too: everything else
/// the login starts (the system's own services, the other programs in the notification area,
/// their updates) wants the disk and the processor at the same time. A window started with
/// Windows didn't answer for 8 s a minute after its start, its thread ran 0.0 s of those 8, and
/// the snapshot found it back waiting for messages (#1126): the computer wasn't running MDM. A
/// frame stalled then is logged, and reported only if it is still stuck [`FREEZE_AFTER`] past
/// this (counted from MDM's start).
/// A first frame late then is taken for the busy login's, once (renderer.rs, #1205).
pub(crate) const LOGIN_GRACE: Duration = Duration::from_secs(180);

/// A stall while every window of MDM's is hidden (in the notification area or minimized to the
/// taskbar, nothing of MDM's on screen: [`out_of_sight`]) and its thread barely runs
/// ([`IDLE_SHARE`]) is the computer's for this long, counted from the stall's start. Windows that
/// started with the session or were closed to the notification area hours before stopped
/// answering for 8 s in one of the hidden window's small ticks, their thread running 0 ms of the
/// 8 with a few dozen page faults in the whole process, back 0.2 to 57 s later with no sleep in
/// between (#1126): the computer kept MDM waiting (most likely its memory, given back while
/// hidden (#72), read back from a busy or sleeping disk), and nobody could see the window stuck.
/// Windows minimized to the taskbar did the same (#1481, #1309). Logged, and reported only if it
/// is still stuck [`FREEZE_AFTER`] past this, or [`FREEZE_AFTER`] after a window was asked for
/// ([`asked`]).
const HIDDEN_GRACE: Duration = Duration::from_secs(60);

/// A stall in which the window thread barely ran ([`IDLE_SHARE`]) while the computer read at
/// least [`PAGED_IN`] of MDM's pages back from its disk is the computer's for this long, counted
/// from the stall's start, whether a window is on screen or not. Windows does that with the
/// memory it took from a program while it sat unused, or when another program needed it (and
/// MDM gives it back itself while out of sight, #72, #2446): the next frame that touches it
/// waits for the disk, page by page. #2196: a window that had sat 9 h without drawing ran 31 of
/// 8018 ms in 3774 page faults, stuck in a memory copy, and answered again 11 s later. A frame
/// the computer only had to page in is logged, and reported only if it is still stuck
/// [`FREEZE_AFTER`] past this.
const PAGING_GRACE: Duration = Duration::from_secs(60);

/// Pages read back from disk during a stall that make it the computer's ([`PAGING_GRACE`]),
/// with the window thread barely running: hard page faults on Windows (`win32::hard_faults`,
/// counted from the stall's first second on), page-ins on macOS, the window thread's major
/// faults on Linux. Measured on Windows 10: an idle MDM on screen had none in 8 s; shown again
/// after it gave its memory back and the computer wrote it out and dropped it from its cache
/// (as hours unused or another program's need do), its window read it back in 37 hard faults
/// (each reads several pages) and 1544 page faults in all, the order of #2196's 3774. On a busy
/// or sleeping disk each one waits; a stall of seconds needs only a few dozen.
const PAGED_IN: u64 = 20;

/// The window thread barely ran during a stall when it ran less than 1/IDLE_SHARE of it (5 %):
/// it waited on the computer (a disk, the memory it reads back). A thread that runs more is busy
/// with MDM's own work, and its stall is a freeze, hidden or not.
const IDLE_SHARE: u64 = 20;

/// A window asked for this long (ms) before a stall began is still waited for in it ([`asked`]).
const ASKED_BEFORE: u64 = 2_000;

static REPORTER: OnceLock<Arc<Reporter>> = OnceLock::new();
/// The session as sent, to send again when it learns more (what draws).
static SESSION: std::sync::Mutex<Option<Session>> = std::sync::Mutex::new(None);
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// When the current stretch of a frame started (ms since EPOCH, + 1); 0 between them.
static FRAME_START: AtomicU64 = AtomicU64::new(0);
/// The freeze watchdog's thread, and whether it is parked: between stretches it has nothing to
/// watch, and waits for the next one instead of waking twice a second (#3538, #3542).
static WATCHDOG: OnceLock<std::thread::Thread> = OnceLock::new();
static WATCHDOG_PARKED: AtomicBool = AtomicBool::new(false);
/// Which stretch that is ([`LOGIC`] or [`UI`]), for the log.
static PART: AtomicU8 = AtomicU8::new(UI);
const LOGIC: u8 = 0;
const UI: u8 = 1;
/// What the current stretch is doing ([`Step`]), for the log and the report.
static STEP: AtomicU8 = AtomicU8::new(Step::Start as u8);
/// A freeze was reported and the window hasn't answered since.
static FROZEN: AtomicBool = AtomicBool::new(false);
/// A stall in the computer's time was logged (not reported) and the window hasn't answered
/// since: the [`After`] it followed (as u8), 0 when none.
static GRACED: AtomicU8 = AtomicU8::new(0);
/// A panic was reported: later ones (a burst on worker threads) are logged, not dumped again.
static PANICKED: AtomicBool = AtomicBool::new(false);
/// Every window of MDM's is hidden: the main window in the notification area, no other open
/// ([`hidden`]).
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// When a window was last asked for from outside the window thread (ms since EPOCH, + 1); 0
/// before any ([`asked`]).
static ASKED: AtomicU64 = AtomicU64::new(0);
/// The window thread (the dump's id for it; 0 where it can't be known).
static UI_THREAD: OnceLock<u32> = OnceLock::new();
/// System dialogs open now (Open, Save, a folder: [`system_dialog`]).
static SYSTEM_DIALOGS: AtomicUsize = AtomicUsize::new(0);
/// When the last system dialog closed (ms since EPOCH, + 1); 0 before any closed.
static DIALOG_CLOSED: AtomicU64 = AtomicU64::new(0);
/// The window thread waits in the system's event loop now ([`loop_waits`], macOS): since when
/// (ms since EPOCH, + 1); 0 while it runs.
static LOOP_WAIT: AtomicU64 = AtomicU64::new(0);
/// When the window thread was last seen in the system's event loop's own work ([`loop_seen`],
/// macOS): ms since EPOCH, + 1; 0 before.
static LOOP_SEEN: AtomicU64 = AtomicU64::new(0);
/// When the computer last said it was going to sleep ([`power`]): ms since EPOCH, + 1; 0 before.
static SUSPENDING: AtomicU64 = AtomicU64::new(0);
/// When the computer last said it woke ([`power`]): ms since EPOCH, + 1; 0 before.
static RESUMED: AtomicU64 = AtomicU64::new(0);
/// Counts the changes to the two above, odd while one is made: the watchdog reads them as one.
static LOOP_SEQ: AtomicU64 = AtomicU64::new(0);
/// The run loop's observers are on (macOS, once: [`watch_loop`]).
#[cfg(target_os = "macos")]
static LOOP_WATCHED: AtomicBool = AtomicBool::new(false);

/// Whether a system dialog runs on the window thread. macOS's Open and Save panels do: rfd hands
/// them to the main thread, the window's, whatever thread asks for one, and AppKit runs them
/// there in a modal loop of their own until they close (#1192: a person choosing a file for 9 s
/// was reported as a freeze). Windows' dialog (IFileDialog) runs on the thread that asks for it,
/// and Linux's (the desktop portal, or zenity) is waited for on that thread too: the window thread
/// goes on drawing, and a frame stuck meanwhile is still a freeze there.
const DIALOG_ON_WINDOW_THREAD: bool = cfg!(target_os = "macos");

thread_local! {
    /// The windows drawn this frame and last frame (ids), for the log and the report.
    static WINDOWS: RefCell<(BTreeSet<String>, BTreeSet<String>)> =
        RefCell::new(Default::default());
}

fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Start the monitor and catch crashes, panics and freezes. Called on the window thread, after
/// this process became MDM's instance; `at_login` when the session started it (the startup
/// entry, #226): its first minutes are the computer's ([`LOGIN_GRACE`]).
pub fn start(data: &Path, session: Session, at_login: bool) {
    let _ = EPOCH.set(Instant::now());
    #[cfg(windows)]
    let _ = UI_THREAD.set(crate::win32::thread_id());
    #[cfg(unix)]
    let _ = UI_THREAD.set(crate::unix::thread_id());
    // macOS: the window thread's use is asked for by its Mach port instead ([`usage`]).
    #[cfg(target_os = "macos")]
    crate::unix::remember_window_thread();
    let Some(exe) = std::env::current_exe().ok() else {
        return;
    };
    let Some(reporter) = Reporter::start(&exe, data) else {
        return;
    };
    reporter.session(&session);
    if let Ok(mut s) = SESSION.lock() {
        *s = Some(session);
    }
    #[cfg(windows)]
    let attached = crate::win32::attach_crash_handler(reporter.clone());
    #[cfg(unix)]
    let attached = crate::unix::attach_crash_handler(reporter.clone());
    if !attached {
        tracing::warn!("crash reports: native crashes won't be caught");
    }
    let _ = REPORTER.set(reporter);
    hook_panics();
    if let Ok(thread) = std::thread::Builder::new()
        .name("freeze watchdog".into())
        .spawn(move || watchdog(at_login))
    {
        let _ = WATCHDOG.set(thread.thread().clone());
    }
    // The computer's sleep, as it announces it (Windows): its clocks show it only after the wake.
    #[cfg(windows)]
    let told = crate::win32::watch_power(power);
    #[cfg(unix)]
    let told = crate::unix::watch_power(power);
    if told {
        tracing::info!("the system tells MDM when the computer sleeps and wakes");
    }
    tracing::info!("crash reports on, connecting to the monitor");
}

/// The computer is about to sleep (`asleep`) or woke: from the system's own thread (win32.rs
/// `watch_power`), as the window thread may be the one stuck as it goes (#2537).
fn power(asleep: bool) {
    let at = now_ms() + 1;
    if asleep {
        SUSPENDING.store(at, Ordering::Release);
        tracing::info!("the computer is going to sleep");
    } else {
        RESUMED.store(at, Ordering::Release);
        tracing::info!("the computer woke (the system says)");
    }
}

/// What draws the windows, for the report (renderer.rs, once the window started).
pub fn renderer(detail: &str) {
    let (Some(r), Ok(mut s)) = (REPORTER.get(), SESSION.lock()) else {
        return;
    };
    if let Some(s) = s.as_mut() {
        s.renderer = detail.to_owned();
        r.session(s);
    }
}

/// Ask the monitor for a dump of every thread now.
fn dump_now() -> bool {
    #[cfg(windows)]
    return crate::win32::dump_now();
    #[cfg(unix)]
    return crate::unix::dump_now();
}

/// A panic: its message and Rust's backtrace to the monitor, then a dump; then the default hook
/// (the message on stderr) and the panic goes on (on the window thread it ends MDM).
fn hook_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let p = Panic {
            message: info
                .payload_as_str()
                .unwrap_or("(a panic without a message)")
                .to_owned(),
            location: info.location().map(|l| l.to_string()).unwrap_or_default(),
            thread: std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_owned(),
            backtrace: std::backtrace::Backtrace::force_capture().to_string(),
        };
        tracing::error!("panic: {} at {} ({})", p.message, p.location, p.thread);
        // In the file before the report reads the log's end (the log writes on its own thread).
        mdm_crash::logs::flush(LOG_FOR_A_REPORT);
        // wgpu's own panic on a lost graphics card (#2128): a lost card, not a crash. MDM starts
        // again as after any lost card (the second loss soon after moves it to OpenGL), and
        // this copy ends there; any other panic goes on below.
        crate::renderer::lost_panic(&p.message, &p.location);
        // Linux: winit's calls on an X server that went away (logout) panic on the window's
        // thread: the session's end, saved as one (MDM ends there), or, the app busy in its
        // frame, by the app's drop as the panic unwinds; not a crash.
        #[cfg(target_os = "linux")]
        if crate::unix::display_lost_panic(&p.thread) {
            crate::unix::display_lost();
            default(info);
            return;
        }
        if !panic_reported(CLOSING.load(Ordering::Acquire), &p.thread) {
            default(info);
            return;
        }
        if let Some(r) = REPORTER.get()
            && !PANICKED.swap(true, Ordering::AcqRel)
        {
            r.panic(&p);
            dump_now();
        }
        default(info);
    }));
}

/// The window thread starts a timed stretch. It runs, so it waits in no event loop now: a wait
/// whose end went unseen ends here ([`loop_woke`]).
fn stretch_begin(part: u8) {
    #[cfg(target_os = "macos")]
    watch_loop();
    loop_woke();
    PART.store(part, Ordering::Relaxed);
    STEP.store(Step::Start as u8, Ordering::Relaxed);
    // SeqCst with the watchdog's park (`watchdog`): it sees this stretch, or is woken for it.
    FRAME_START.store(now_ms() + 1, Ordering::SeqCst);
    if WATCHDOG_PARKED.swap(false, Ordering::SeqCst)
        && let Some(watchdog) = WATCHDOG.get()
    {
        watchdog.unpark();
    }
}

/// macOS: the run loop's observers ([`loop_waits`], [`loop_seen`]), put on at the first frame,
/// once crash reports are on: by then winit's own observers are on the main run loop, and Core
/// Foundation calls observers of the same order in the order they were added (CFRunLoop.c), so
/// ours come after winit's, which run eframe's frames as the loop is about to wait: the wait is
/// marked after them, not before. Windows and Linux run no system loop on the window thread
/// inside a frame (their dialogs run on threads of their own, [`DIALOG_ON_WINDOW_THREAD`]), so
/// nothing is watched there.
#[cfg(target_os = "macos")]
fn watch_loop() {
    if REPORTER.get().is_none() || LOOP_WATCHED.swap(true, Ordering::AcqRel) {
        return;
    }
    if !crate::unix::watch_run_loop() {
        tracing::warn!("crash reports: the window's event loop can't be watched");
    }
}

/// The stretch ended: no freeze (or no more of one); a slow one is logged.
fn stretch_end() {
    loop_woke();
    let start = FRAME_START.swap(0, Ordering::AcqRel);
    let took = now_ms().saturating_sub(start.saturating_sub(1));
    if start != 0 {
        crate::diskwatch::stretch(took);
    }
    if start != 0 && took >= SLOW_FRAME.as_millis() as u64 {
        let part = if PART.load(Ordering::Relaxed) == LOGIC {
            "logic"
        } else {
            "UI"
        };
        let (open, closed) = dialogs_now();
        let dialog =
            if dialog_from(start - 1, open, closed, DIALOG_ON_WINDOW_THREAD) != Some(start - 1) {
                ", a system dialog open on the window thread meanwhile"
            } else {
                ""
            };
        let waited = if LOOP_SEEN.load(Ordering::Acquire) > start {
            ", the window thread back in the system's event loop meanwhile"
        } else {
            ""
        };
        tracing::info!(
            "a slow frame: its {part} took {took} ms (at {}){dialog}{waited}",
            Step::now().label()
        );
    }
    let graced = After::from_u8(GRACED.swap(0, Ordering::AcqRel));
    if FROZEN.swap(false, Ordering::AcqRel) {
        tracing::warn!("the window answers again");
        if let Some(r) = REPORTER.get() {
            r.recovered();
        }
    } else if let Some(after) = graced {
        tracing::warn!("the window answers again ({})", after.had_just());
    }
}

/// What a frame is doing, set as it goes (`step`): a freeze's log line and report name the one
/// it stopped in, even when the dump comes too late to show it (#574).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    /// The stretch began; no step named yet.
    Start,
    /// The commands that came in (a second launch, the browser, the automation API).
    Commands,
    /// The proxy, DNS and cookie settings handed to the network code.
    NetworkSettings,
    /// Whether a screen reader listens.
    Accessibility,
    /// The network adapter's watch.
    NetworkAdapter,
    /// The download limits and the debrid services.
    Limits,
    /// The downloads' progress and what finished.
    Downloads,
    /// Torrents in other programs (remote control).
    RemoteTorrents,
    /// The update check.
    UpdateCheck,
    /// The clipboard's watch.
    Clipboard,
    /// The notification area's icon.
    Tray,
    /// The taskbar button's progress (the dock icon's on Linux and macOS).
    Taskbar,
    /// The crash report's record of what is open.
    ReportState,
    /// The torrents' session and feeds.
    Torrents,
    /// The theme and the system's light or dark mode.
    Theme,
    /// The title bar's and menus' colour.
    Caption,
    /// Drawing the main window.
    MainWindow,
    /// The dialogs and other windows.
    Dialogs,
}

impl Step {
    const ALL: [Step; 18] = [
        Step::Start,
        Step::Commands,
        Step::NetworkSettings,
        Step::Accessibility,
        Step::NetworkAdapter,
        Step::Limits,
        Step::Downloads,
        Step::RemoteTorrents,
        Step::UpdateCheck,
        Step::Clipboard,
        Step::Tray,
        Step::Taskbar,
        Step::ReportState,
        Step::Torrents,
        Step::Theme,
        Step::Caption,
        Step::MainWindow,
        Step::Dialogs,
    ];

    /// For the log and the report (English, as they are).
    fn label(self) -> &'static str {
        match self {
            Step::Start => "the start of the frame",
            Step::Commands => "the commands that came in",
            Step::NetworkSettings => "the network settings",
            Step::Accessibility => "asking whether a screen reader listens",
            Step::NetworkAdapter => "the network adapter's watch",
            Step::Limits => "the download limits",
            Step::Downloads => "the downloads' progress",
            Step::RemoteTorrents => "the remote torrents",
            Step::UpdateCheck => "the update check",
            Step::Clipboard => "the clipboard's watch",
            Step::Tray => "the tray icon",
            Step::Taskbar => "the taskbar button's or dock icon's progress",
            Step::ReportState => "the crash monitor's record",
            Step::Torrents => "the torrents",
            Step::Theme => "the theme",
            Step::Caption => "the title bar's colour",
            Step::MainWindow => "drawing the main window",
            Step::Dialogs => "the dialogs",
        }
    }

    fn now() -> Step {
        let n = STEP.load(Ordering::Relaxed) as usize;
        Step::ALL.get(n).copied().unwrap_or(Step::Start)
    }
}

/// The window thread's frame goes on to `s` (a plain store: free on the window thread).
pub fn step(s: Step) {
    STEP.store(s as u8, Ordering::Relaxed);
}

/// Whether every window of MDM's is out of sight now ([`out_of_sight`]): set by the window thread
/// at each frame's logic and as the window comes back. A stall then is felt by nobody, and while
/// the window thread barely runs it is the computer's ([`HIDDEN_GRACE`]).
pub fn hidden(all: bool) {
    HIDDEN.store(all, Ordering::Release);
}

/// Whether nothing of MDM's is on screen: the main window `hidden` in the notification area or
/// `minimized` to the taskbar (the Dock, the window list), and no other window open (`windows`,
/// the main one's included). A minimized window is no more on screen than a hidden one: the
/// system stops painting it and may take its memory back, and an idle wait then is the
/// computer's as much (#1481, #1309).
pub fn out_of_sight(hidden: bool, minimized: bool, windows: usize) -> bool {
    (hidden || minimized) && windows <= 1
}

/// Someone asked for a window, or for an answer, from outside the window thread: a command came
/// in (a second launch, the browser, the automation API), the shortcut to show the window was
/// pressed, the tray icon was clicked. A hidden window's stall is no longer left to the computer
/// once someone waits for it ([`HIDDEN_GRACE`]).
pub fn asked() {
    ASKED.store(now_ms() + 1, Ordering::Release);
}

/// Runs `dialog`, which shows a system Open, Save or folder dialog and waits for its answer
/// (winui::start_pick, on a thread of its own): while it runs, the time the window thread spends
/// in that dialog isn't a freeze ([`DIALOG_ON_WINDOW_THREAD`]: macOS runs it there). Logged as it
/// opens and closes, on every system; counted as closed however `dialog` ends, a panic too.
pub fn system_dialog<T>(dialog: impl FnOnce() -> T) -> T {
    /// Counts the dialog closed as it goes, unwinding or not.
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            // The close's time first: a watchdog that sees no dialog open sees when it closed.
            DIALOG_CLOSED.store(now_ms() + 1, Ordering::Release);
            SYSTEM_DIALOGS.fetch_sub(1, Ordering::AcqRel);
            tracing::info!("system dialog closed");
        }
    }
    SYSTEM_DIALOGS.fetch_add(1, Ordering::AcqRel);
    tracing::info!("a system dialog is open");
    let _open = Open;
    dialog()
}

/// The system dialogs open now, for the tests (which take [`DIALOG_TESTS`] around them).
#[cfg(test)]
pub fn dialogs_open() -> usize {
    SYSTEM_DIALOGS.load(Ordering::Acquire)
}

/// The tests that count system dialogs take turns (the count is the process's).
#[cfg(test)]
pub static DIALOG_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether a system dialog is open now, and when the last one closed (ms since EPOCH; 0: none).
fn dialogs_now() -> (bool, u64) {
    let open = SYSTEM_DIALOGS.load(Ordering::Acquire) > 0;
    (
        open,
        DIALOG_CLOSED.load(Ordering::Acquire).saturating_sub(1),
    )
}

/// Where a stretch that started at `start` (ms) is counted from, given the system dialogs. When
/// they run on the window thread (`on_window_thread`): not while one is `open` (None: the window
/// thread is in it, and the time is the person's, choosing a file), and from the last one's
/// close (`closed`, ms) for a stretch that began before it (the dialog's time isn't counted).
/// Elsewhere a dialog changes nothing: the window thread doesn't run it.
fn dialog_from(start: u64, open: bool, closed: u64, on_window_thread: bool) -> Option<u64> {
    if !on_window_thread {
        Some(start)
    } else if open {
        None
    } else {
        Some(start.max(closed))
    }
}

/// The window thread is about to wait in the system's event loop (macOS: an observer of the main
/// run loop's `kCFRunLoopBeforeWaiting`, unix.rs `watch_run_loop`). It waits there between
/// frames, and inside a frame when AppKit runs a loop of its own there: a window dragged by its
/// body (`performWindowDragWithEvent:`, the drop target's), a menu tracked, a modal panel. A
/// thread waiting for the system's events is no frozen window, whatever stretch is open, and an
/// endless loop, a deadlock or a stuck read never waits there. Only the window thread calls it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn loop_waits() {
    LOOP_SEQ.fetch_add(1, Ordering::SeqCst);
    let now = now_ms() + 1;
    LOOP_SEEN.store(now, Ordering::SeqCst);
    LOOP_WAIT.store(now, Ordering::SeqCst);
    LOOP_SEQ.fetch_add(1, Ordering::SeqCst);
}

/// The window thread is in the system's event loop's own work (macOS: an observer of every other
/// stage of the main run loop, `kCFRunLoopEntry` to `kCFRunLoopExit`): not in a stretch of MDM's
/// code. Seen with a stretch open, the stretch was left (#1314, #1349, #1369: three windows
/// reported as frozen while their thread ran `[NSApplication run]`, idle or drawing a hidden
/// window, with none of MDM's code on it), or the loop runs inside it (a drag, a menu). Only the
/// window thread calls it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn loop_seen() {
    LOOP_SEQ.fetch_add(1, Ordering::SeqCst);
    LOOP_SEEN.store(now_ms() + 1, Ordering::SeqCst);
    LOOP_SEQ.fetch_add(1, Ordering::SeqCst);
}

/// The window thread's wait in the system's event loop ended (`kCFRunLoopAfterWaiting`), or it
/// runs MDM's code, which it can't while it waits (a stretch begins or ends): the mark is cleared
/// whether or not the loop said so, a window drag that never "ends" as an event too. Only the
/// window thread calls it; a plain load when it wasn't waiting.
pub fn loop_woke() {
    if LOOP_WAIT.load(Ordering::Acquire) == 0 {
        return;
    }
    LOOP_SEQ.fetch_add(1, Ordering::SeqCst);
    LOOP_WAIT.store(0, Ordering::SeqCst);
    LOOP_SEQ.fetch_add(1, Ordering::SeqCst);
}

/// The window thread's place in the system's event loop as one reading: when it was last seen
/// there (ms; 0: never), and since when it waits there now (ms; None while it runs). None when
/// the window thread changed them meanwhile, three times running (the next tick reads again).
fn loop_now() -> Option<(u64, Option<u64>)> {
    for _ in 0..3 {
        let seq = LOOP_SEQ.load(Ordering::SeqCst);
        if seq % 2 == 1 {
            std::hint::spin_loop();
            continue;
        }
        let seen = LOOP_SEEN.load(Ordering::SeqCst);
        let wait = LOOP_WAIT.load(Ordering::SeqCst);
        if LOOP_SEQ.load(Ordering::SeqCst) == seq {
            return Some((seen.saturating_sub(1), wait.checked_sub(1)));
        }
    }
    None
}

/// Where the stretch that started at `start` (ms) is counted from at `now`, given where the
/// window thread was in the system's event loop: from the last time it was seen there (`seen`,
/// ms) when that is later, since the system's loop runs none of MDM's code; not at all while it
/// waits there (`waiting`: since when, ms). A stretch stuck in MDM's code is never seen there,
/// and counts from its start, or from where the loop it ran last left it.
fn loop_from(start: u64, now: u64, seen: u64, waiting: Option<u64>) -> u64 {
    if waiting.is_some() {
        return now;
    }
    start.max(seen).min(now)
}

/// What the run loop's mode (`CFRunLoopCopyCurrentMode`, unix.rs) says the window thread waits
/// in, for the log. AppKit's own loops run in its modes: `NSEventTrackingRunLoopMode` while a
/// menu, a window drag or a live resize tracks the mouse, `NSModalPanelRunLoopMode` in a modal
/// panel ("Run Loop Modes", Apple's Threading Programming Guide). The default mode is the app's
/// main loop, [NSApplication run], or a loop run in it.
fn loop_mode(mode: Option<&str>) -> String {
    match mode {
        Some("kCFRunLoopDefaultMode") => "its main event loop".to_owned(),
        Some("NSEventTrackingRunLoopMode") => "a menu, a window drag or a resize".to_owned(),
        Some("NSModalPanelRunLoopMode") => "a modal panel".to_owned(),
        Some(other) => other.to_owned(),
        None => "a loop of the system's".to_owned(),
    }
}

/// The window starts a frame's logic (top of `App::logic`): commands that came in and the clock.
/// egui runs it every frame, and alone while the main window is minimized (#202).
pub fn logic_begin() {
    stretch_begin(LOGIC);
}

/// The frame's logic is done (end of `App::logic`); its UI, when egui runs one, follows at once.
pub fn logic_end() {
    stretch_end();
}

/// The window starts drawing a frame (top of `App::ui`).
pub fn frame_begin() {
    stretch_begin(UI);
}

/// The window finished a frame: no freeze; windows opened or closed since the last are logged.
pub fn frame_end() {
    stretch_end();
    WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        let (now, last) = &mut *w;
        if now != last {
            for opened in now.difference(last) {
                tracing::info!("window opened: {opened}");
            }
            for closed in last.difference(now) {
                tracing::info!("window closed: {closed}");
            }
        }
        *last = std::mem::take(now);
    });
}

/// Whether the last frame drew a window besides the main one (a dialog, a progress window): on
/// Android, Back then closes it rather than leaving the app.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn other_windows() -> bool {
    WINDOWS.with(|w| w.borrow().1.iter().any(|id| id != "main"))
}

/// A window is drawn this frame (dialogs::dialog_window, the progress windows…).
pub fn window(id: &str) {
    WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        if !w.0.contains(id) {
            w.0.insert(id.to_owned());
        }
    });
}

/// What MDM has open and running, for the report (sent when it changes).
pub fn state(downloads: usize, running: usize, queues: usize, scale: f32) {
    let Some(r) = REPORTER.get() else { return };
    let windows = WINDOWS.with(|w| w.borrow().1.iter().cloned().collect());
    r.state(&AppState {
        downloads,
        running,
        queues,
        windows,
        scale,
    });
}

/// MDM has started closing normally: what panics on the runtime's own threads now (a task's
/// timer once the runtime is shutting down, #422) is the runtime going away, not a problem.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// Is this panic worth a report? Not one on a runtime worker while MDM is closing (#422).
fn panic_reported(closing: bool, thread: &str) -> bool {
    !(closing && thread.starts_with("tokio"))
}

/// MDM is closing normally: the monitor leaves without a report. Once: macOS's own quit says so
/// as the app goes (`App`'s drop), before `main` would.
pub fn clean_exit() {
    if CLOSING.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some(r) = REPORTER.get() {
        tracing::info!("closing");
        r.clean();
    }
    // Some ends exit at once after this: the log's last lines first.
    mdm_crash::logs::flush(LOG_FOR_A_REPORT);
}

/// How long a report (or an exit) waits for the log's last lines to be in the file: the log
/// writes on its own thread (#513), and a disk held longer than this leaves them out (a panic's
/// or a freeze's report then takes them from the app's memory, sent with it: #1354).
const LOG_FOR_A_REPORT: Duration = Duration::from_secs(1);

/// The wall clock in ms: unlike `Instant` it counts the time the computer slept everywhere
/// (Linux's and macOS's monotonic clocks stop then; Windows' doesn't).
fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The computer slept during a tick of the watchdog's: its tick took more than 3 s by either
/// clock (it asks for 0.5 s). A clock set forward by hand looks the same, and only delays a
/// report by [`WAKE_GRACE`].
fn slept(monotonic_gap: u64, wall_gap: u64) -> bool {
    monotonic_gap > 3_000 || wall_gap > 3_000
}

/// How long the computer slept while the freeze watchdog was parked ([`watchdog`]), from its
/// park at `parked` to its wake at `now` (each monotonic and wall ms): the wall clock's time past
/// the monotonic one's, as Linux's and macOS's monotonic clocks stop in a sleep. A park is no
/// tick, so [`slept`] can't see it: both clocks run on through a long one. Windows' clocks agree
/// through a sleep; the computer says its sleeps there ([`power`]). A clock set back: none.
fn asleep_while_parked(parked: (u64, u64), now: (u64, u64)) -> u64 {
    let monotonic = now.0.saturating_sub(parked.0);
    now.1.saturating_sub(parked.1).saturating_sub(monotonic)
}

/// The computer's time once the freeze watchdog is woken from its park ([`watchdog`]): parked
/// at `parked`, woken at `now` (each monotonic and wall ms), with the computer's time
/// `computers` until then. A sleep meanwhile of more than 3 s ([`asleep_while_parked`], as
/// [`slept`] says it of a tick) is a wake now: when it ended is unknown, and the frame that woke
/// the watchdog may be the first since it (an idle MDM, #3538), so the [`WAKE_GRACE`] counts
/// from now. A grace that ends later is kept.
fn unparked(
    parked: (u64, u64),
    now: (u64, u64),
    computers: Option<Computers>,
) -> Option<Computers> {
    if asleep_while_parked(parked, now) > 3_000 {
        Some(with(computers, Computers::wake(now.0)))
    } else {
        computers
    }
}

/// What made the time that follows the computer's: a wake ([`WAKE_GRACE`]), a start with the
/// session ([`LOGIN_GRACE`]), or a stall with every window hidden ([`HIDDEN_GRACE`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum After {
    Wake = 1,
    Login = 2,
    /// Every window hidden, the window thread waiting ([`HIDDEN_GRACE`]).
    Hidden = 3,
    /// The computer said it was going to sleep ([`WAKE_GRACE`]).
    Sleep = 4,
    /// The window thread waiting while the computer read MDM's memory back from its disk
    /// ([`PAGING_GRACE`]).
    Paging = 5,
}

impl After {
    fn from_u8(v: u8) -> Option<After> {
        match v {
            1 => Some(After::Wake),
            2 => Some(After::Login),
            3 => Some(After::Hidden),
            4 => Some(After::Sleep),
            5 => Some(After::Paging),
            _ => None,
        }
    }

    /// What a logged stall is counted since.
    fn since(self) -> &'static str {
        match self {
            After::Wake => "since the computer woke",
            After::Login => "since MDM started with the session",
            After::Hidden => {
                "with every window of MDM's hidden or minimized and its thread waiting"
            }
            After::Sleep => "as the computer goes to sleep",
            After::Paging => {
                "with its thread waiting while the computer read MDM's memory back from its disk"
            }
        }
    }

    /// What its grace is counted from, for the log.
    fn mark(self) -> &'static str {
        match self {
            After::Wake => "the wake",
            After::Login => "MDM's start",
            After::Hidden | After::Paging => "the stall's start",
            After::Sleep => "the computer said it was going to sleep",
        }
    }

    /// Why the window didn't answer, once it does.
    fn had_just(self) -> &'static str {
        match self {
            After::Wake => "the computer had just woken",
            After::Login => "MDM had just started with the session",
            After::Hidden => {
                "every window was hidden or minimized, and the computer kept its thread waiting"
            }
            After::Sleep => "the computer was going to sleep",
            After::Paging => "the computer was reading MDM's memory back from its disk",
        }
    }
}

/// The computer's time: from `from` (ms since MDM's start), `grace` ms in which a stall is the
/// computer's rather than MDM's, after a wake or a start with the session ([`After`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Computers {
    from: u64,
    grace: u64,
    after: After,
}

impl Computers {
    /// The computer woke at `at` (ms): the time asleep isn't counted, nor [`WAKE_GRACE`] after.
    fn wake(at: u64) -> Computers {
        Computers {
            from: at,
            grace: WAKE_GRACE.as_millis() as u64,
            after: After::Wake,
        }
    }

    /// The computer said at `at` (ms) that it was going to sleep: a stall from then, or one it
    /// caught (the disk and MDM's memory going away under it, #2537), isn't counted for
    /// [`WAKE_GRACE`]; the sleep that follows is the wake's ([`Computers::wake`]).
    fn sleep(at: u64) -> Computers {
        Computers {
            from: at,
            grace: WAKE_GRACE.as_millis() as u64,
            after: After::Sleep,
        }
    }

    /// MDM started with the session: its first [`LOGIN_GRACE`] aren't counted.
    fn login() -> Computers {
        Computers {
            from: 0,
            grace: LOGIN_GRACE.as_millis() as u64,
            after: After::Login,
        }
    }

    /// A stall that started at `start` (ms) with every window hidden and the window thread
    /// barely running: its first [`HIDDEN_GRACE`] aren't counted, but for a window asked for
    /// (`asked`, ms; 0: never) meanwhile, or just before it began ([`ASKED_BEFORE`]): from then
    /// on someone waits, and the stall counts from the ask.
    fn hidden(start: u64, asked: u64) -> Computers {
        let full = HIDDEN_GRACE.as_millis() as u64;
        let grace = if asked != 0 && asked + ASKED_BEFORE >= start {
            asked.saturating_sub(start).min(full)
        } else {
            full
        };
        Computers {
            from: start,
            grace,
            after: After::Hidden,
        }
    }

    /// A stall that started at `start` (ms) in which the window thread barely ran while the
    /// computer read MDM's pages back from its disk ([`paging`]): its first [`PAGING_GRACE`]
    /// aren't counted. A window asked for meanwhile doesn't end it: the disk is as slow for it.
    fn paging(start: u64) -> Computers {
        Computers {
            from: start,
            grace: PAGING_GRACE.as_millis() as u64,
            after: After::Paging,
        }
    }

    /// When its grace ends (ms).
    fn ends(self) -> u64 {
        self.from + self.grace
    }

    /// The same moment without its grace: what the log counts.
    fn no_grace(self) -> Computers {
        Computers { grace: 0, ..self }
    }
}

/// How long the stretch that started at `start` (ms) counts as running at `now`: from `start`,
/// or from the start of the computer's time `computers` when it began before it (the time asleep
/// isn't counted), and not its grace.
fn counted(start: u64, now: u64, computers: Option<Computers>) -> u64 {
    let from = computers.map_or(start, |c| start.max(c.from + c.grace));
    now.saturating_sub(from)
}

/// The computer's time with `news` (what the computer said: a sleep coming, a wake), keeping
/// whichever of the two ends later.
fn with(computers: Option<Computers>, news: Computers) -> Computers {
    match computers {
        Some(c) if c.ends() > news.ends() => c,
        _ => news,
    }
}

/// The computer slept while a freeze was being reported: the report's own steps (its log lines,
/// the wait for the log file) took more than 3 s by either clock from the reading (`decided`,
/// monotonic and wall ms) to `now`, or the computer said it was going to sleep since that reading
/// (`suspending`, ms; 0: never; one said before it was the reading's, [`Computers::sleep`]). #2537: the window thread stuck as the computer
/// went to sleep, the watchdog's thread was stopped between two lines of its report and sent it
/// 19 minutes later, at the wake.
fn slept_while_reporting(decided: (u64, u64), now: (u64, u64), suspending: u64) -> bool {
    slept(
        now.0.saturating_sub(decided.0),
        now.1.saturating_sub(decided.1),
    ) || (suspending != 0 && suspending >= decided.0)
}

/// Whether the window thread barely ran in a stall: `cpu` ms of `wall` ms ([`IDLE_SHARE`]).
fn idle(cpu: u64, wall: u64) -> bool {
    cpu.saturating_mul(IDLE_SHARE) < wall
}

/// The pages of MDM read back from disk in a stall `b`: Windows' hard faults and macOS's
/// page-ins (`pageins`), Linux's major faults of the window thread (`faults`, from disk only).
fn disk_reads(b: &Busy) -> Option<u64> {
    if cfg!(target_os = "linux") {
        b.faults
    } else {
        b.pageins
    }
}

/// Whether a stall `b` is the computer paging MDM back in ([`PAGING_GRACE`]): the window thread
/// barely ran, and at least [`PAGED_IN`] pages came back from the disk meanwhile.
fn paging(b: &Busy) -> bool {
    idle(b.cpu_ms, b.wall_ms) && disk_reads(b).is_some_and(|n| n >= PAGED_IN)
}

/// This process's pages read back from disk so far, where the window thread's use doesn't carry
/// them ([`Usage`]): Windows' hard faults (a few ms to count: asked only of a long frame).
fn disk_reads_now() -> Option<u64> {
    #[cfg(windows)]
    return crate::win32::hard_faults();
    #[cfg(unix)]
    return crate::unix::hard_faults();
}

/// The computer's time for a stretch that started at `start` (ms): the wake's or the start's
/// (`computers`), when every window is hidden and the window thread barely ran in it
/// (`hidden_idle`) the stall's own ([`Computers::hidden`], cut short by a window `asked` for),
/// and when the computer was paging MDM back in meanwhile (`paged`, [`Computers::paging`]),
/// whichever ends latest.
fn computers_for(
    start: u64,
    computers: Option<Computers>,
    hidden_idle: bool,
    paged: bool,
    asked: u64,
) -> Option<Computers> {
    let hidden = hidden_idle.then(|| Computers::hidden(start, asked));
    let paging = paged.then(|| Computers::paging(start));
    // Ties go to the wake's or the start's, which came first.
    [paging, hidden, computers]
        .into_iter()
        .flatten()
        .max_by_key(|c| c.ends())
}

/// Watch the window's frames: a stretch of one (its logic or its UI) running past FREEZE_AFTER
/// is reported once. Time the computer spent asleep isn't counted, nor the computer's time: the
/// first minute after it woke ([`WAKE_GRACE`]), the first three of a start with the session
/// (`at_login`, [`LOGIN_GRACE`]) and the first minute of a stall nobody could see, every window
/// hidden and the window thread waiting ([`HIDDEN_GRACE`]), when a stall is logged, and reported
/// only if it lasts past them. Nor are the waits between frames (no stretch runs then), nor the
/// time a system dialog runs on the window thread ([`dialog_from`]: macOS), nor the time the
/// window thread is back in the system's event loop with a stretch open ([`loop_from`]: macOS),
/// which are logged instead.
fn watchdog(at_login: bool) {
    let tick = Duration::from_millis(500);
    let freeze_after = FREEZE_AFTER.as_millis() as u64;
    let (mut last, mut last_wall) = (now_ms(), wall_ms());
    // What the computer said last (a sleep coming, a wake: [`power`]), as read.
    let (mut said_sleep, mut said_wake) = (0u64, 0u64);
    // The computer's time: MDM's start with the session, then the last wake.
    let mut computers = at_login.then(Computers::login);
    let mut reported_frame = 0u64;
    // The frame whose stall in the computer's time was logged.
    let mut noted_frame = 0u64;
    // The frame whose time in a system dialog was logged.
    let mut noted_dialog = 0u64;
    // The frame whose time in the system's event loop was logged.
    let mut noted_loop = 0u64;
    let ui = UI_THREAD.get().copied().unwrap_or(0);
    // The window thread's use when this tick first saw the current frame: (frame, ms, use).
    let mut seen: Option<(u64, u64, Option<Usage>)> = None;
    // The pages read back from disk so far once the current frame was a second long (frame,
    // count): asked only then, as counting them may take a few ms (Windows, [`disk_reads_now`]).
    let mut read_from: Option<(u64, Option<u64>)> = None;
    loop {
        // No stretch open: nothing can freeze until the next one begins, which wakes this thread
        // (`stretch_begin`). An idle MDM, hidden or not, ran this tick twice a second for nothing
        // (#3538). The time parked is no tick: the clocks are read afresh after it, and a sleep
        // meanwhile is seen by them ([`unparked`]).
        if FRAME_START.load(Ordering::SeqCst) == 0 {
            let parked = (now_ms(), wall_ms());
            // Said parked before each look (a stretch that began and ended while this thread
            // was on its way took the flag with it), SeqCst with `stretch_begin`'s.
            loop {
                WATCHDOG_PARKED.store(true, Ordering::SeqCst);
                if FRAME_START.load(Ordering::SeqCst) != 0 {
                    break;
                }
                std::thread::park();
            }
            WATCHDOG_PARKED.store(false, Ordering::SeqCst);
            let now = (now_ms(), wall_ms());
            let asleep = asleep_while_parked(parked, now);
            let before = computers;
            computers = unparked(parked, now, computers);
            if asleep > 3_000 {
                tracing::info!(
                    "the computer woke (it slept about {} s while the freeze watchdog waited)",
                    asleep / 1000
                );
            }
            if computers != before {
                seen = None;
            }
            (last, last_wall) = now;
        }
        std::thread::sleep(tick);
        let (now, wall) = (now_ms(), wall_ms());
        if slept(now.saturating_sub(last), wall.saturating_sub(last_wall)) {
            tracing::info!(
                "the computer woke (the freeze watchdog's tick took {} s)",
                { wall.saturating_sub(last_wall).max(now.saturating_sub(last)) / 1000 }
            );
            computers = Some(Computers::wake(now));
            seen = None;
        }
        // A sleep announced is the computer's time from then (the window thread may be the
        // first to stop, #2537); a wake it announced is one, even one too short for the clocks.
        let sleep = SUSPENDING.load(Ordering::Acquire);
        if sleep != said_sleep {
            said_sleep = sleep;
            computers = Some(with(computers, Computers::sleep(sleep - 1)));
        }
        let woke = RESUMED.load(Ordering::Acquire);
        if woke != said_wake {
            said_wake = woke;
            computers = Some(with(computers, Computers::wake(woke - 1)));
            seen = None;
        }
        (last, last_wall) = (now, wall);
        let start = FRAME_START.load(Ordering::Acquire);
        if start == 0 || start == reported_frame {
            continue;
        }
        if seen.is_none_or(|(frame, _, _)| frame != start) {
            seen = Some((start, now, usage(ui)));
        }
        let part = if PART.load(Ordering::Relaxed) == LOGIC {
            "logic"
        } else {
            "UI"
        };
        // The window thread seen in the system's event loop since the stretch began, or waiting
        // there now, isn't in MDM's code (macOS, `loop_seen`): counted from then. Read as one
        // with the stretch: another one that began meanwhile is the next tick's.
        let Some((in_loop, waiting)) = loop_now() else {
            continue;
        };
        if FRAME_START.load(Ordering::Acquire) != start {
            continue;
        }
        let own = loop_from(start - 1, now, in_loop, waiting);
        let held = now.saturating_sub(start - 1);
        if held >= 1_000 && read_from.is_none_or(|(frame, _)| frame != start) {
            read_from = Some((start, disk_reads_now()));
        }
        let (open, closed) = dialogs_now();
        // Logged once, and not for a system dialog's loop (logged as the dialog below).
        let no_dialog =
            dialog_from(start - 1, open, closed, DIALOG_ON_WINDOW_THREAD) == Some(start - 1);
        if noted_loop != start
            && no_dialog
            && held >= freeze_after
            && now.saturating_sub(own) < freeze_after
        {
            noted_loop = start;
            #[cfg(target_os = "macos")]
            let mode = crate::unix::main_loop_mode();
            #[cfg(not(target_os = "macos"))]
            let mode: Option<String> = None;
            tracing::info!(
                "the window's {part} began {} s ago and is unfinished (at {}), but the window thread is in the system's event loop ({}): it waits there, or ran its work {} s ago, none of MDM's: not a freeze",
                held / 1000,
                Step::now().label(),
                loop_mode(mode.as_deref()),
                now.saturating_sub(own) / 1000,
            );
        }
        let Some(from) = dialog_from(own, open, closed, DIALOG_ON_WINDOW_THREAD) else {
            // A system dialog runs on the window thread: the window waits for the person.
            if noted_dialog != start && held >= freeze_after {
                noted_dialog = start;
                tracing::info!(
                    "the window's {part} has waited {} s for a system dialog (macOS runs it on the window thread): not a freeze",
                    held / 1000
                );
            }
            continue;
        };
        // The window thread's use since this tick first saw the stretch, once it is long (a
        // normal frame is over long before: the thread isn't asked about each one).
        let long = now.saturating_sub(from) >= freeze_after;
        let busy = seen.filter(|_| long).and_then(|(_, at, before)| {
            let mut b = busy_between(before?, usage(ui)?, now.saturating_sub(at));
            // Windows: the hard faults since the frame's first second (Usage has none).
            if let Some((_, Some(from))) = read_from.filter(|(frame, _)| *frame == start)
                && let Some(now) = disk_reads_now()
            {
                b.pageins = Some(now.saturating_sub(from));
            }
            Some(b)
        });
        let told = |b: Busy| {
            let pageins = b
                .pageins
                .map(|n| format!(", {n} page-ins"))
                .unwrap_or_default();
            tracing::warn!(
                "the window thread ran {} of {} ms meanwhile ({} page faults{pageins})",
                b.cpu_ms,
                b.wall_ms,
                b.faults.map_or("unknown".to_owned(), |n| n.to_string())
            );
        };
        // Every window hidden and the window thread barely running: nobody sees the stall, and
        // the computer has the thread (#1126). Unknown use isn't taken for idle.
        let hidden_idle =
            HIDDEN.load(Ordering::Acquire) && busy.is_some_and(|b| idle(b.cpu_ms, b.wall_ms));
        let asked = ASKED.load(Ordering::Acquire).saturating_sub(1);
        // The window thread waiting while the computer read MDM's memory back from its disk
        // (#2196): on screen or not, the computer has the thread.
        let paged = busy.is_some_and(|b| paging(&b));
        let theirs = computers_for(from, computers, hidden_idle, paged, asked);
        // Since the wake (or the start, or the stall's start), for the log; past the grace, for
        // the report.
        let ran = counted(from, now, theirs.map(Computers::no_grace));
        if counted(from, now, theirs) < freeze_after {
            if let Some(c) = theirs
                && ran >= freeze_after
                && noted_frame != start
            {
                noted_frame = start;
                GRACED.store(c.after as u8, Ordering::Release);
                tracing::warn!(
                    "the window hasn't answered for {} s, {} (in its {part}, at {}): reported if it still doesn't {} s after {}",
                    ran / 1000,
                    c.after.since(),
                    Step::now().label(),
                    (c.grace + freeze_after) / 1000,
                    c.after.mark()
                );
                if let Some(b) = busy {
                    told(b);
                }
            }
            continue;
        }
        reported_frame = start;
        let step = Step::now().label();
        tracing::error!(
            "the window stopped responding ({} s into a frame, in its {part}, at {step})",
            ran / 1000,
        );
        if let Some(b) = busy {
            told(b);
        }
        mdm_crash::logs::flush(LOG_FOR_A_REPORT);
        // The computer may have gone to sleep since the reading, stopping this thread too: then
        // the stall was the computer's, and the wake's minute decides (#2537).
        let (after, after_wall) = (now_ms(), wall_ms());
        if slept_while_reporting(
            (now, wall),
            (after, after_wall),
            SUSPENDING.load(Ordering::Acquire).saturating_sub(1),
        ) {
            tracing::warn!(
                "not reported: the computer went to sleep meanwhile (the report waited {} s)",
                after_wall
                    .saturating_sub(wall)
                    .max(after.saturating_sub(now))
                    / 1000
            );
            computers = Some(with(computers, Computers::wake(after)));
            (last, last_wall) = (after, after_wall);
            reported_frame = 0;
            noted_frame = start;
            GRACED.store(After::Wake as u8, Ordering::Release);
            seen = None;
            continue;
        }
        FROZEN.store(true, Ordering::Release);
        if let Some(r) = REPORTER.get() {
            r.freeze(&Freeze {
                ui_thread: ui,
                main: true,
                seconds: ran / 1000,
                busy,
                step: step.to_owned(),
            });
            dump_now();
        }
    }
}

/// A thread's processor time so far and the page faults and page-ins counted so far (see
/// `Busy::faults` and `Busy::pageins`).
#[derive(Clone, Copy, Debug)]
pub struct Usage {
    pub cpu_ms: u64,
    pub faults: Option<u64>,
    pub pageins: Option<u64>,
}

/// What the window thread used between two readings `wall_ms` apart.
fn busy_between(before: Usage, after: Usage, wall_ms: u64) -> Busy {
    let since = |b: Option<u64>, a: Option<u64>| b.zip(a).map(|(b, a)| a.saturating_sub(b));
    Busy {
        wall_ms,
        cpu_ms: after.cpu_ms.saturating_sub(before.cpu_ms),
        faults: since(before.faults, after.faults),
        pageins: since(before.pageins, after.pageins),
    }
}

/// The window thread's use so far: by its id on Windows and Linux; on macOS, where the dump
/// can't name it (`thread_id` is 0), by the Mach port remembered at [`start`] (#1515).
fn usage(ui_thread: u32) -> Option<Usage> {
    #[cfg(windows)]
    return (ui_thread != 0)
        .then(|| crate::win32::thread_usage(ui_thread))
        .flatten();
    #[cfg(target_os = "macos")]
    return crate::unix::thread_usage(ui_thread);
    #[cfg(all(unix, not(target_os = "macos")))]
    return (ui_thread != 0)
        .then(|| crate::unix::thread_usage(ui_thread))
        .flatten();
}

/// The session's description for the monitor.
pub fn session(language: &str, dark: bool) -> Session {
    #[cfg(windows)]
    let os_version = crate::win32::windows_version();
    #[cfg(unix)]
    let os_version = crate::unix::os_version();
    Session {
        version: crate::help::VERSION.to_owned(),
        commit: crate::help::COMMIT.to_owned(),
        install: mdm_tools::update::Install::detect().label().to_owned(),
        os: if cfg!(windows) {
            "Windows"
        } else if cfg!(target_os = "macos") {
            "macOS"
        } else {
            "Linux"
        }
        .to_owned(),
        os_version,
        arch: std::env::consts::ARCH.to_owned(),
        language: language.to_owned(),
        dark,
        pid: std::process::id(),
        exe: std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        started: chrono::Utc::now().timestamp(),
        // Known once the window started (renderer.rs).
        renderer: String::new(),
    }
}

/// MDM_CRASH_TEST=1 lets `/show crash-test:<what>` crash MDM on purpose (the crash reports'
/// own end-to-end check): panic, crash (an access violation / SIGSEGV), freeze (a deadlock on
/// the window thread), spin (the window thread busy for 12 s, then it answers again), abort,
/// wgpu-lost (wgpu's panic on a lost graphics card, #2128). With the window hidden in the
/// notification area first ([`testing`], app.rs), a few seconds later, in a tick of the hidden
/// window ([`armed`], #1126): hidden-stall[:s] (the window thread waits, running nothing, 12 s
/// or `s`), hidden-spin[:s] (it runs). minimized-stall[:s] and
/// minimized-spin[:s] do the same with the main window minimized to the taskbar instead (#1481).
pub fn test(what: &str) {
    if !testing() {
        return;
    }
    tracing::warn!("crash test: {what}");
    let (what, secs) = what.split_once(':').unwrap_or((what, ""));
    let secs = secs.parse().unwrap_or(12);
    match what {
        "panic" => panic!("crash test: a panic on purpose"),
        // wgpu's panic on a lost graphics card (#2128), in an off-screen copy drawn with the
        // system's API: MDM starts again (renderer.rs `lost_panic`) instead of a report.
        "wgpu-lost" => panic!("called `Result::unwrap()` on an `Err` value: Lost"),
        "crash" => {
            #[cfg(windows)]
            crate::win32::crash_now();
            #[cfg(unix)]
            crate::unix::crash_now();
        }
        "freeze" => crash_test_freeze(),
        "spin" => crash_test_spin(12),
        // #2537: the window thread waits 16 s, and 3 s in the computer says it's going to
        // sleep, 10 s later that it woke ([`power`], as Windows' notifications would): no report.
        "sleep" => {
            let _ = std::thread::Builder::new()
                .name("crash test: sleep".into())
                .spawn(|| {
                    std::thread::sleep(Duration::from_secs(3));
                    power(true);
                    std::thread::sleep(Duration::from_secs(10));
                    power(false);
                });
            std::thread::sleep(Duration::from_secs(16));
        }
        "abort" => std::process::abort(),
        "hidden-stall" | "hidden-spin" | "minimized-stall" | "minimized-spin" => {
            ARMED_SPIN.store(what.ends_with("-spin"), Ordering::Relaxed);
            ARMED_SECS.store(secs, Ordering::Relaxed);
            ARMED_AT.store(now_ms() + 1 + ARMED_AFTER, Ordering::Release);
        }
        _ => {}
    }
}

/// Whether the crash tests are on (MDM_CRASH_TEST=1).
pub fn testing() -> bool {
    std::env::var_os("MDM_CRASH_TEST").is_some_and(|v| v == "1")
}

/// A test stall armed for a later tick ([`test`]): when (ms since EPOCH, + 1; 0: none), how
/// long (s), and whether the thread runs meanwhile.
static ARMED_AT: AtomicU64 = AtomicU64::new(0);
static ARMED_SECS: AtomicU64 = AtomicU64::new(0);
static ARMED_SPIN: AtomicBool = AtomicBool::new(false);
/// How long after it is asked for an armed stall comes: past the frame that hid the window.
const ARMED_AFTER: u64 = 3_000;

/// The window thread's armed test stall, once its time came (top of every frame's logic; a
/// plain load otherwise).
pub fn armed() {
    let at = ARMED_AT.load(Ordering::Acquire);
    if at == 0 || now_ms() + 1 < at {
        return;
    }
    ARMED_AT.store(0, Ordering::Release);
    let secs = ARMED_SECS.load(Ordering::Relaxed);
    if ARMED_SPIN.load(Ordering::Relaxed) {
        tracing::warn!("crash test: the window thread runs for {secs} s");
        crash_test_spin(secs);
    } else {
        tracing::warn!("crash test: the window thread waits {secs} s, running nothing");
        std::thread::sleep(Duration::from_secs(secs));
    }
}

/// The window thread runs for `secs` without a break, as an endless loop would.
#[inline(never)]
fn crash_test_spin(secs: u64) {
    let until = Instant::now() + Duration::from_secs(secs);
    let mut n = 0u64;
    while Instant::now() < until {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

/// The window thread waits on itself, as 0.2.2's Add URL did.
#[inline(never)]
fn crash_test_freeze() {
    let lock = std::sync::Mutex::new(());
    let _held = lock.lock();
    let _never = lock.lock();
}

#[cfg(test)]
mod watchdog_tests {
    use super::*;

    /// A tick much longer than asked, by either clock, is the computer sleeping: Windows'
    /// monotonic clock counts the sleep, Linux's and macOS's don't (the wall clock does).
    #[test]
    fn a_sleep_is_seen_by_either_clock() {
        assert!(!slept(500, 500));
        assert!(!slept(2_900, 600));
        assert!(slept(3_600_000, 3_600_000), "Windows");
        assert!(slept(500, 3_600_000), "Linux, macOS");
    }

    /// A sleep while the watchdog was parked (an idle MDM, #3538) is no tick of its own: woken
    /// by the next frame, the watchdog sees it by the wall clock running past the monotonic one
    /// (Linux's and macOS's stop in a sleep), and the minute after is the computer's (#574).
    #[test]
    fn a_sleep_while_parked_is_a_wake() {
        let (parked, mono) = ((10_000, 1_764_000_000_000), 3_600_000);
        // Parked an hour, both clocks agree: no sleep (Windows' clocks always do: [`power`]).
        assert_eq!(
            unparked(parked, (parked.0 + mono, parked.1 + mono), None),
            None
        );
        assert_eq!(
            unparked(parked, (parked.0 + mono, parked.1 + mono + 2_900), None),
            None,
            "a clock's drift"
        );
        // Linux, macOS: an hour parked, of which 20 min asleep.
        let now = (parked.0 + mono, parked.1 + mono + 1_200_000);
        assert_eq!(
            unparked(parked, now, None),
            Some(Computers::wake(now.0)),
            "a sleep while parked"
        );
        // A clock set back meanwhile: no sleep.
        assert_eq!(
            unparked(parked, (parked.0 + mono, parked.1 - 60_000), None),
            None
        );
        // A grace that ends later is kept (the first minutes of a start with the session).
        let login = Some(Computers::login());
        assert_eq!(unparked(parked, (20_000, parked.1 + 50_000), login), login);
    }

    /// #574, #613: a window hidden in the notification area didn't answer for 16 and 23 s right
    /// after the computer woke. Not a freeze of MDM's during the minute after a wake; still one
    /// past it, and at any other time.
    #[test]
    fn the_minute_after_a_wake_is_the_computers() {
        let (freeze, grace) = (
            FREEZE_AFTER.as_millis() as u64,
            WAKE_GRACE.as_millis() as u64,
        );
        // No wake: a frame counts from its start.
        assert_eq!(counted(1_000, 10_000, None), 9_000);
        // A frame that began before the sleep, or just after it: not counted in the grace…
        let woke = 5_000_000;
        let wake = Some(Computers::wake(woke));
        assert_eq!(counted(1_000, woke + 23_000, wake), 0);
        assert!(counted(woke + 100, woke + 23_000, wake) < freeze);
        // …but its time since the wake is logged.
        let logged = wake.map(Computers::no_grace);
        assert_eq!(counted(1_000, woke + 23_000, logged), 23_000);
        // Still stuck past the grace: a freeze.
        assert!(counted(1_000, woke + grace + freeze, wake) >= freeze);
        // A frame that begins after the grace counts from its own start.
        let late = woke + grace + 5_000;
        assert_eq!(counted(late, late + freeze, wake), freeze);
    }

    /// #2537: the window thread stuck as the computer went to sleep (8 s, 179 page faults: the
    /// disk and MDM's memory going away under it), reported 19 minutes later at the wake. A
    /// stall the computer said it was going to sleep in isn't counted for the wake's minute (the
    /// sleep that follows has its own); still a freeze past it, when the computer never went.
    #[test]
    fn a_stall_as_the_computer_goes_to_sleep_is_the_computers() {
        let (freeze, grace) = (
            FREEZE_AFTER.as_millis() as u64,
            WAKE_GRACE.as_millis() as u64,
        );
        let stall = 4_000_000;
        // Said 6 s into the stall, decided 8 s in: not counted, logged as 2 s since then.
        let said = Some(Computers::sleep(stall + 6_000));
        assert_eq!(counted(stall, stall + freeze, said), 0);
        assert_eq!(
            counted(stall, stall + freeze, said.map(Computers::no_grace)),
            2_000
        );
        // The computer never went to sleep and the window is still stuck: a freeze.
        assert!(counted(stall, stall + 6_000 + grace + freeze, said) >= freeze);
        // What the computer says keeps the computer's time that ends later.
        let login = Some(Computers::login());
        assert_eq!(with(login, Computers::sleep(10_000)), Computers::login());
        assert_eq!(
            with(login, Computers::sleep(200_000)),
            Computers::sleep(200_000)
        );
        assert_eq!(with(None, Computers::wake(5)), Computers::wake(5));
    }

    /// #2537: the watchdog's thread was stopped by the sleep between two lines of its report
    /// (18:08:56) and sent it at the wake (18:28:17). A report the computer slept in, by either
    /// clock, or announced a sleep in, isn't sent; an ordinary one is.
    #[test]
    fn a_report_the_computer_slept_in_is_not_sent() {
        let decided = (3_000_000, 1_764_871_736_524);
        let later = |mono: u64, wall: u64| (decided.0 + mono, decided.1 + wall);
        // Windows: both clocks counted the 19 minutes.
        assert!(slept_while_reporting(
            decided,
            later(1_161_359, 1_161_359),
            0
        ));
        // Linux, macOS: the monotonic clock stood still.
        assert!(slept_while_reporting(decided, later(200, 1_161_359), 0));
        // An ordinary report: its log lines and the wait for the log file (up to 1 s).
        assert!(!slept_while_reporting(decided, later(1_100, 1_100), 0));
        // The computer said it was going to sleep while the report was made: not sent…
        assert!(slept_while_reporting(
            decided,
            later(900, 900),
            decided.0 + 400
        ));
        // …but one said long before (its minute is over, the computer stayed up): sent.
        assert!(!slept_while_reporting(
            decided,
            later(900, 900),
            decided.0 - 70_000
        ));
    }

    /// #1126: started with Windows, the window didn't answer for 8 s a minute after MDM's start,
    /// its thread idle all along (what else the login started had the computer). Not a freeze of
    /// MDM's during the first three minutes of a start with the session; still one past them, at
    /// any other time, and in a start by hand.
    #[test]
    fn the_first_minutes_of_a_start_with_the_session_are_the_computers() {
        let (freeze, grace) = (
            FREEZE_AFTER.as_millis() as u64,
            LOGIN_GRACE.as_millis() as u64,
        );
        let login = Some(Computers::login());
        // #1126's: 71 s after the start, stuck for 8 s. Logged, not reported.
        let (stall, now) = (71_000, 79_000);
        assert_eq!(counted(stall, now, login), 0);
        assert_eq!(counted(stall, now, login.map(Computers::no_grace)), freeze);
        // The same stall in a start by hand: a freeze.
        assert_eq!(counted(stall, now, None), freeze);
        // Still stuck past the grace: a freeze, not before.
        assert!(counted(stall, grace + freeze - 1, login) < freeze);
        assert!(counted(stall, grace + freeze, login) >= freeze);
        // A frame that begins after the grace counts from its own start.
        let late = grace + 5_000;
        assert_eq!(counted(late, late + freeze, login), freeze);
        // A wake later on has its own minute, from the wake.
        let woke = 5_000_000;
        let wake = Some(Computers::wake(woke));
        assert_eq!(counted(woke + 100, woke + 23_000, wake), 0);
        let past = woke + WAKE_GRACE.as_millis() as u64 + freeze;
        assert_eq!(counted(1_000, past, wake), freeze);
    }

    /// #1126: waiting hidden in the notification area for hours, the window didn't answer for
    /// 8 s in one of its ticks, its thread running 0 ms of the 8, and answered 0.2 to 57 s later.
    /// Not a freeze while every window is hidden and the thread barely runs, for a minute; still
    /// one past it, at once when the thread runs (an endless loop), and from the moment a window
    /// is asked for.
    #[test]
    fn a_stall_nobody_can_see_is_the_computers_for_a_minute() {
        let (freeze, grace) = (
            FREEZE_AFTER.as_millis() as u64,
            HIDDEN_GRACE.as_millis() as u64,
        );
        // The reports': 0 of 8006 ms run, every window hidden. Logged, not reported.
        assert!(idle(0, 8_006));
        let stall = 4_000_000;
        let hidden = computers_for(stall, None, idle(0, 8_006), false, 0);
        assert_eq!(hidden.map(|c| c.after), Some(After::Hidden));
        assert_eq!(counted(stall, stall + 8_006, hidden), 0);
        assert_eq!(
            counted(stall, stall + 8_006, hidden.map(Computers::no_grace)),
            8_006
        );
        // 57 s on (the longest report's) still not; still stuck a minute past FREEZE_AFTER, yes.
        assert!(counted(stall, stall + 57_000, hidden) < freeze);
        assert!(counted(stall, stall + grace + freeze - 1, hidden) < freeze);
        assert!(counted(stall, stall + grace + freeze, hidden) >= freeze);
        // A window on screen, or the thread running: a freeze, as before.
        assert_eq!(computers_for(stall, None, false, false, 0), None);
        assert!(!idle(8_006, 8_006));
        assert!(!idle(500, 8_006), "6 % is MDM's own work");
        assert!(idle(300, 8_006), "under 5 % is waiting");
        // A window asked for 20 s into the stall (the tray, a second launch, the browser):
        // counted from the ask.
        let asked = stall + 20_000;
        let waited = computers_for(stall, None, true, false, asked);
        assert!(counted(stall, asked + freeze - 1, waited) < freeze);
        assert_eq!(counted(stall, asked + freeze, waited), freeze);
        // Asked just before it began: waited for from its start.
        let just = computers_for(stall, None, true, false, stall - 1_000);
        assert_eq!(counted(stall, stall + freeze, just), freeze);
        // An ask long before it changes nothing.
        assert_eq!(
            computers_for(stall, None, true, false, stall - 60_000),
            hidden
        );
        // Within a start with the session, or after a wake, whichever grace lasts longer.
        let login = Some(Computers::login());
        assert_eq!(computers_for(71_000, login, true, false, 0), login);
        let late = computers_for(170_000, login, true, false, 0);
        assert_eq!(late.map(|c| c.after), Some(After::Hidden));
        assert_eq!(computers_for(71_000, login, false, false, 0), login);
    }

    /// #2196: a window whose thread waited while the computer read MDM's memory back from its
    /// disk (31 of 8018 ms run, 3774 page faults, back 19 s after it began) is the computer's for
    /// a minute, on screen or not.
    #[test]
    fn a_stall_the_computer_spends_paging_mdm_back_in_is_the_computers() {
        let (freeze, grace) = (
            FREEZE_AFTER.as_millis() as u64,
            PAGING_GRACE.as_millis() as u64,
        );
        // Linux counts the window thread's reads from disk as its faults; the others apart.
        let busy = |cpu_ms, reads: Option<u64>| Busy {
            wall_ms: 8_018,
            cpu_ms,
            faults: if cfg!(target_os = "linux") {
                reads
            } else {
                Some(3_774)
            },
            pageins: if cfg!(target_os = "linux") {
                None
            } else {
                reads
            },
        };
        assert!(paging(&busy(31, Some(1_200))));
        assert!(paging(&busy(0, Some(PAGED_IN))));
        assert!(
            paging(&busy(31, Some(37))),
            "a window read back from disk whole"
        );
        assert!(
            !paging(&busy(4_000, Some(232))),
            "a first start read from a cold disk while drawing: MDM's own"
        );
        assert!(
            !paging(&busy(31, Some(3))),
            "an idle MDM reads next to nothing"
        );
        assert!(!paging(&busy(31, None)), "unknown isn't taken for paging");
        assert!(
            !paging(&busy(4_000, Some(1_200))),
            "a thread that runs is busy with MDM's own work"
        );
        let stall = 4_000_000;
        let paged = computers_for(stall, None, false, true, 0);
        assert_eq!(paged.map(|c| c.after), Some(After::Paging));
        assert_eq!(
            counted(stall, stall + 19_000, paged),
            0,
            "logged, not reported"
        );
        assert!(counted(stall, stall + grace + freeze - 1, paged) < freeze);
        assert!(counted(stall, stall + grace + freeze, paged) >= freeze);
        // The window asked for (shown from the tray) doesn't end it: the disk is as slow.
        assert_eq!(
            computers_for(stall, None, false, true, stall + 2_000),
            paged
        );
        assert_eq!(computers_for(stall, None, true, true, stall + 2_000), paged);
        // A start with the session whose grace ends later keeps its own.
        let login = Some(Computers::login());
        assert_eq!(computers_for(71_000, login, false, true, 0), login);
        assert_eq!(
            computers_for(170_000, login, false, true, 0).map(|c| c.after),
            Some(After::Paging)
        );
        assert_eq!(After::from_u8(After::Paging as u8), Some(After::Paging));
    }

    /// #1481, #1309: a main window minimized to the taskbar is out of sight as much as one hidden
    /// in the notification area; any other window open (a dialog, a progress window) is not.
    #[test]
    fn a_minimized_window_is_out_of_sight_as_a_hidden_one() {
        assert!(
            out_of_sight(true, false, 1),
            "hidden in the notification area"
        );
        assert!(out_of_sight(false, true, 1), "minimized to the taskbar");
        assert!(out_of_sight(true, true, 1));
        assert!(!out_of_sight(false, false, 1), "on screen");
        assert!(
            !out_of_sight(false, true, 2),
            "minimized, a dialog on screen"
        );
        assert!(
            !out_of_sight(true, false, 3),
            "hidden, two windows on screen"
        );
    }

    /// What the log says of a stall in the computer's time, and the store reads back.
    #[test]
    fn the_log_says_whose_time_it_was() {
        assert_eq!(
            Computers::login().after.since(),
            "since MDM started with the session"
        );
        assert_eq!(Computers::wake(1).after.since(), "since the computer woke");
        assert_eq!(
            Computers::hidden(1, 0).after.since(),
            "with every window of MDM's hidden or minimized and its thread waiting"
        );
        for a in [After::Wake, After::Login, After::Hidden] {
            assert_eq!(After::from_u8(a as u8), Some(a));
        }
        assert_eq!(After::from_u8(0), None);
    }

    /// #1192: on macOS the window thread runs a system Open or Save dialog until the person
    /// answers it; 9 s spent choosing a file were reported as a freeze. The time a dialog is
    /// open there isn't counted, nor the part of a stretch before it closed; a stretch still
    /// stuck past [`FREEZE_AFTER`] after it is a freeze. Elsewhere the dialog runs on a thread
    /// of its own and changes nothing.
    #[test]
    fn a_system_dialog_on_the_window_thread_is_not_a_freeze() {
        let freeze = FREEZE_AFTER.as_millis() as u64;
        // #1192's: a stretch at 100 s, the dialog open for 9 s. Not counted while it is open…
        let (stretch, closed) = (100_000, 109_000);
        assert_eq!(dialog_from(stretch, true, 0, true), None);
        assert_eq!(dialog_from(stretch, true, 50_000, true), None);
        // …nor once it closed: the stretch counts from the close.
        let from = dialog_from(stretch, false, closed, true).unwrap();
        assert_eq!(from, closed);
        assert_eq!(counted(from, closed + 500, None), 500);
        // Still stuck a full FREEZE_AFTER after the dialog: a freeze.
        assert!(counted(from, closed + freeze - 1, None) < freeze);
        assert!(counted(from, closed + freeze, None) >= freeze);
        // A dialog closed before the stretch began changes nothing.
        assert_eq!(dialog_from(stretch, false, 90_000, true), Some(stretch));
        assert_eq!(dialog_from(stretch, false, 0, true), Some(stretch));
        // Windows and Linux: the window thread doesn't run the dialog; a frame stuck while one
        // is open is a freeze.
        assert_eq!(dialog_from(stretch, true, 0, false), Some(stretch));
        assert_eq!(dialog_from(stretch, false, closed, false), Some(stretch));
        assert_eq!(DIALOG_ON_WINDOW_THREAD, cfg!(target_os = "macos"));
    }

    /// A system dialog is counted open while it runs, and closed however it ends: answered,
    /// or by a panic in the code that shows it.
    #[test]
    fn a_system_dialog_is_counted_open_until_it_ends() {
        let _turn = DIALOG_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(dialogs_open(), 0);
        let before = now_ms();
        let answer = system_dialog(|| {
            assert!(dialogs_now().0);
            assert_eq!(dialogs_open(), 1);
            Some(42)
        });
        assert_eq!(answer, Some(42));
        assert_eq!(dialogs_open(), 0);
        let (open, closed) = dialogs_now();
        assert!(!open && closed >= before);
        let panicked = std::panic::catch_unwind(|| {
            system_dialog(|| -> Option<u8> {
                assert_eq!(dialogs_open(), 1);
                panic!("a dialog's code panics");
            })
        });
        assert!(panicked.is_err());
        assert_eq!(dialogs_open(), 0, "closed by the panic too");
    }

    /// #1314, #1349, #1369: macOS reported windows as frozen while their thread ran AppKit's
    /// event loop (`[NSApplication run]` down to `CFRunLoopRunSpecific`, waiting or drawing a
    /// hidden window, none of MDM's code on it). A stretch counts from the last time the window
    /// thread was seen in the system's loop, and not while it waits there.
    #[test]
    fn the_system_event_loop_is_not_a_freeze() {
        let freeze = FREEZE_AFTER.as_millis() as u64;
        // Never seen there since: the stretch counts from its start (Windows and Linux always).
        assert_eq!(loop_from(100_000, 130_000, 0, None), 100_000);
        assert_eq!(loop_from(100_000, 130_000, 99_990, None), 100_000);
        // #1314, #1349: back to wait 0.2 s into the stretch, and still waiting 30 s later.
        assert_eq!(
            counted(
                loop_from(100_000, 130_000, 100_200, Some(100_200)),
                130_000,
                None
            ),
            0
        );
        // #1369: the thread runs eframe's passes for a hidden window, the loop seen at each one.
        assert_eq!(
            counted(loop_from(100_000, 130_000, 129_990, None), 130_000, None),
            10
        );
        // A window drag (or a menu) inside a frame: the loop is seen at each of the mouse's
        // moves, and waits between them. Not a freeze.
        assert_eq!(
            counted(loop_from(0, 22_000, 21_900, None), 22_000, None),
            100
        );
        assert_eq!(
            counted(loop_from(0, 22_000, 21_000, Some(21_000)), 22_000, None),
            0
        );
        // Stuck in MDM's code after the loop was last seen: a freeze once FREEZE_AFTER passed.
        let from = loop_from(0, 30_000 + freeze, 30_000, None);
        assert_eq!(counted(from, 30_000 + freeze, None), freeze);
        assert!(counted(from, 30_000 + freeze - 1, None) < freeze);
        // Never past now.
        assert_eq!(loop_from(5_000, 9_000, 60_000, None), 9_000);
        // A system dialog's modal loop is seen too: the later of the two counts.
        let own = loop_from(100_000, 110_000, 108_000, None);
        assert_eq!(dialog_from(own, false, 109_000, true), Some(109_000));
    }

    /// The window thread's place in the loop is told as it goes and read as one, and a wait ends
    /// when the thread runs MDM's code again: a drag whose end AppKit never tells ends at the
    /// next stretch's start.
    #[test]
    fn a_wait_ends_when_the_window_thread_runs_again() {
        // Without a wait, nothing to end.
        loop_woke();
        assert_eq!(LOOP_WAIT.load(Ordering::SeqCst), 0);
        // A wait shows while it goes on (other tests' frames may end it sooner: never later),
        // and marks the loop seen.
        let before = now_ms();
        loop_waits();
        let (seen, _) = loop_now().unwrap();
        assert!(seen >= before);
        loop_woke();
        assert_eq!(LOOP_WAIT.load(Ordering::SeqCst), 0);
        assert_eq!(loop_now().unwrap().1, None);
        // The loop's other stages mark it seen.
        let before = now_ms();
        loop_seen();
        assert!(loop_now().unwrap().0 >= before);
        // A stretch's start ends a wait the loop didn't.
        loop_waits();
        stretch_begin(UI);
        assert_eq!(LOOP_WAIT.load(Ordering::SeqCst), 0);
        stretch_end();
    }

    /// The log names the loop AppKit runs from the run loop's mode.
    #[test]
    fn the_loop_is_named_from_its_mode() {
        assert_eq!(
            loop_mode(Some("NSEventTrackingRunLoopMode")),
            "a menu, a window drag or a resize"
        );
        assert_eq!(loop_mode(Some("NSModalPanelRunLoopMode")), "a modal panel");
        assert_eq!(
            loop_mode(Some("kCFRunLoopDefaultMode")),
            "its main event loop"
        );
        assert_eq!(loop_mode(Some("com.example.Mode")), "com.example.Mode");
        assert_eq!(loop_mode(None), "a loop of the system's");
    }

    /// #1515: a macOS freeze said nothing of the window thread's use, the dump's thread ids
    /// being the monitor's there. Two readings of the thread (by its Mach port, unix.rs) make
    /// the report's "ran X of Y s" line, with the page-ins of the whole of MDM meanwhile.
    #[test]
    fn two_readings_of_the_window_thread_make_the_reports_lines() {
        let before = Usage {
            cpu_ms: 61_250,
            faults: Some(480_000),
            pageins: Some(9_100),
        };
        let after = Usage {
            cpu_ms: 61_330,
            faults: Some(483_100),
            pageins: Some(9_912),
        };
        let busy = busy_between(before, after, 8_000);
        assert_eq!(
            busy,
            Busy {
                wall_ms: 8_000,
                cpu_ms: 80,
                faults: Some(3_100),
                pageins: Some(812),
            }
        );
        let freeze = Freeze {
            ui_thread: 0,
            main: true,
            seconds: 8,
            busy: Some(busy),
            step: "the torrents".to_owned(),
        };
        let input = mdm_crash::report::Input {
            kind: Some(mdm_crash::protocol::Kind::Freeze),
            notes: mdm_crash::protocol::Notes {
                freeze: Some(freeze),
                ..Default::default()
            },
            ..Default::default()
        };
        let t = mdm_crash::report::text(&input, None);
        assert!(t.contains("Its thread ran 0.1 of 8.0 s."), "{t}");
        assert!(
            t.contains("812 page-ins during the freeze (pages of MDM read from disk"),
            "{t}"
        );
        // A reading without them (Windows, Linux) leaves them unknown, not 0.
        let none = Usage {
            pageins: None,
            ..after
        };
        assert_eq!(busy_between(before, none, 8_000).pageins, None);
    }

    /// Every step has its label, and the store reads back as the same step.
    #[test]
    fn steps_read_back() {
        for (i, s) in Step::ALL.iter().enumerate() {
            assert_eq!(*s as usize, i);
            assert!(!s.label().is_empty());
        }
    }
}

#[cfg(test)]
mod closing_tests {
    /// #422: a Tokio task panicking while MDM closes is no crash; the window thread's would be.
    #[test]
    fn a_runtime_panic_while_closing_is_not_reported() {
        use super::panic_reported;
        assert!(!panic_reported(true, "tokio-rt-worker"));
        assert!(panic_reported(false, "tokio-rt-worker"));
        assert!(panic_reported(true, "main"));
    }
}
