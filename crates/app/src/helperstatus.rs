//! Which video helpers are there (yt-dlp, ffmpeg, gallery-dl, Node.js), where, and which
//! version: worked out beside the window, never on its thread (#2728, as #2862 did for folders).
//!
//! Finding them reads the tools folder's `programs.json` and each helper's `current.json`, lists
//! Python's folders and looks in every PATH folder. Download video from a page made about 58 such
//! file calls on the window's thread as it opened: a slow or network folder in PATH, a sleeping
//! disk or an antivirus that checks every file held the window meanwhile. Now one shared copy is
//! read on a thread of its own:
//! - at start (the app's first frame, [`refresh`]);
//! - when a helper is installed, updated, removed or chosen (mdm_tools' `autoupdate::generation`
//!   moves: [`tick`], every frame, reads them again);
//! - when a window that shows them opens and the copy is older than [`FRESH`] ([`opened`]);
//! - right before a video or a gallery starts, when the copy is older than [`FRESH`] ([`current`]
//!   beside the window for a video, a read waited for by a gallery, app.rs).
//!
//! The window's thread only takes the latest copy ([`latest`]): until the first is in, there is
//! none, and the windows say "Checking helpers…" where they would say one is missing.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

use mdm_tools::Installed;

/// How old a copy may be when a window that shows the helpers opens before it is read again
/// (the window shows it meanwhile, then the new one).
pub const FRESH: Duration = Duration::from_secs(5);

/// What was found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The yt-dlp, ffmpeg and gallery-dl to use (the person's own, MDM's or the system's), as
    /// `mdm_tools::installed` and its kin find them.
    pub ytdlp: Option<Installed>,
    pub ffmpeg: Option<Installed>,
    pub gallery: Option<Installed>,
    /// MDM's own Node.js (`mdm_tools::node::installed`).
    pub node: Option<Installed>,
    /// MDM's own newest yt-dlp and gallery-dl ready to run (`autoupdate::ready`): a download tried
    /// again after its helper was checked (#1544) runs that one.
    pub ytdlp_ready: Option<Installed>,
    pub gallery_ready: Option<Installed>,
}

impl Found {
    /// Read from the tools folder `dir` (and the system's PATH): file calls, never on the
    /// window's thread.
    pub fn read(dir: &Path) -> Found {
        use mdm_tools::autoupdate::{Tool, ready};
        Found {
            ytdlp: mdm_tools::installed(dir),
            ffmpeg: mdm_tools::ffmpeg::installed(dir),
            gallery: mdm_tools::gallery::installed(dir),
            node: mdm_tools::node::installed(dir),
            ytdlp_ready: ready(dir, Tool::YtDlp),
            gallery_ready: ready(dir, Tool::GalleryDl),
        }
    }
}

/// One copy of what was found.
#[derive(Debug)]
pub struct Status {
    /// The tools folder it was read from (`mdm_tools::tools_dir`).
    pub dir: Option<PathBuf>,
    pub found: Found,
    /// The ask it answers: every ask up to this one ([`Shared::refresh`]).
    pub ticket: u64,
    /// `autoupdate::generation()` when it was read.
    pub generation: u64,
    /// When it was read (its read ended): how fresh it is.
    pub at: Instant,
}

#[derive(Default)]
struct State {
    latest: Option<Arc<Status>>,
    /// The asks so far: a read answers every ask made before it began.
    asked: u64,
    /// A read runs on its thread ([`Shared::refresh`]).
    reading: bool,
    /// The generation a read was last asked for ([`Shared::tick`]).
    followed: u64,
}

/// The shared status: the app's one ([`shared`]), or a test's own.
pub struct Shared {
    /// Where the tools folder is, asked on the reading thread.
    dir: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    /// How the helpers are found there ([`Found::read`]; a test's counts its reads).
    read: Box<dyn Fn(&Path) -> Found + Send + Sync>,
    /// The generation of the helpers' files (`autoupdate::generation`; a test's own).
    generation: Box<dyn Fn() -> u64 + Send + Sync>,
    state: Mutex<State>,
    /// Told when a new copy is in ([`Shared::wait_first`]).
    came: Condvar,
    /// The window, repainted when a new copy is in.
    wake: Mutex<Option<egui::Context>>,
}

impl Shared {
    pub fn new(
        dir: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
        read: impl Fn(&Path) -> Found + Send + Sync + 'static,
        generation: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Self {
        Shared {
            dir: Box::new(dir),
            read: Box::new(read),
            generation: Box::new(generation),
            state: Mutex::new(State::default()),
            came: Condvar::new(),
            wake: Mutex::new(None),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The latest copy; None until the first is in.
    pub fn latest(&self) -> Option<Arc<Status>> {
        self.state().latest.clone()
    }

    /// The latest copy if it answers ask `ticket` (read after it was made), else None.
    pub fn latest_after(&self, ticket: u64) -> Option<Arc<Status>> {
        self.latest().filter(|s| s.ticket >= ticket)
    }

    /// Read them again on a thread of its own (one at a time: an ask made while a read runs is
    /// answered by one more read after it). Returns the ask's ticket ([`Shared::latest_after`]).
    pub fn refresh(&'static self) -> u64 {
        let mut st = self.state();
        st.asked += 1;
        let ticket = st.asked;
        if !st.reading {
            st.reading = true;
            drop(st);
            let spawned = std::thread::Builder::new()
                .name("helpers: status".into())
                .spawn(move || self.read_loop());
            if let Err(e) = spawned {
                tracing::warn!("helpers: no thread to look for them ({e})");
                self.state().reading = false;
            }
        }
        ticket
    }

    /// The reading thread: reads until every ask made is answered.
    fn read_loop(&self) {
        loop {
            let ticket = self.state().asked;
            let began = Instant::now();
            let status = self.read_status(ticket);
            let mut st = self.state();
            if st.latest.is_none() {
                tracing::info!(
                    "helpers: first read in after {} ms (yt-dlp {}, ffmpeg {})",
                    began.elapsed().as_millis(),
                    if status.found.ytdlp.is_some() {
                        "found"
                    } else {
                        "missing"
                    },
                    if status.found.ffmpeg.is_some() {
                        "found"
                    } else {
                        "missing"
                    },
                );
            }
            Self::publish(&mut st, status);
            let done = st.asked == ticket;
            if done {
                st.reading = false;
            }
            drop(st);
            self.told();
            if done {
                return;
            }
        }
    }

    /// One read, for ask `ticket`, on the calling thread.
    fn read_status(&self, ticket: u64) -> Arc<Status> {
        let generation = (self.generation)();
        let dir = (self.dir)();
        let found = dir.as_deref().map(|d| (self.read)(d)).unwrap_or_default();
        Arc::new(Status {
            dir,
            found,
            ticket,
            generation,
            at: Instant::now(),
        })
    }

    /// `status` becomes the latest copy, unless a later ask's is in already.
    fn publish(st: &mut State, status: Arc<Status>) {
        if st.latest.as_ref().is_none_or(|l| l.ticket <= status.ticket) {
            st.latest = Some(status);
        }
    }

    /// A new copy is in: the waiting and the window are told.
    fn told(&self) {
        self.came.notify_all();
        if let Some(ctx) = self.wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            ctx.request_repaint();
        }
    }

    /// Read them now, on the calling thread (never the window's: a video's place look, the
    /// Helpers window's read), and share what was found.
    pub fn read_now(&self) -> Arc<Status> {
        let ticket = {
            let mut st = self.state();
            st.asked += 1;
            st.asked
        };
        let status = self.read_status(ticket);
        Self::publish(&mut self.state(), status.clone());
        self.told();
        status
    }

    /// The latest copy when it is fresh (read less than [`FRESH`] ago, and the helpers' files
    /// unchanged since), else read now on the calling thread ([`Shared::read_now`]; never the
    /// window's): a video's start (its place looked up beside the window) takes what is there
    /// now, and a playlist's many starts read them once.
    pub fn current(&self) -> Arc<Status> {
        let fresh = self
            .latest()
            .filter(|l| l.at.elapsed() < FRESH && l.generation == (self.generation)());
        fresh.unwrap_or_else(|| self.read_now())
    }

    /// Each frame: when the helpers' files changed since the latest copy was read (an install, an
    /// update, a removal, a program chosen), they are read again. No file call here.
    pub fn tick(&'static self) {
        let now = (self.generation)();
        let mut st = self.state();
        let behind = st.latest.as_ref().is_some_and(|l| l.generation != now);
        if behind && st.followed != now {
            st.followed = now;
            drop(st);
            self.refresh();
        }
    }

    /// A window that shows the helpers opened: read them again when there is no copy yet (and
    /// none being read) or the latest is older than [`FRESH`]. The window shows the latest
    /// meanwhile.
    pub fn opened(&'static self) {
        let st = self.state();
        let stale = match &st.latest {
            None => !st.reading,
            Some(l) => l.at.elapsed() > FRESH && !st.reading,
        };
        drop(st);
        if stale {
            self.refresh();
        }
    }

    /// The first copy, waited for at most `limit` on the calling thread (a browser's look-up
    /// that came in as MDM started, before the first read was in); None if it didn't come.
    pub fn wait_first(&self, limit: Duration) -> Option<Arc<Status>> {
        let st = self.state();
        let (st, _) = self
            .came
            .wait_timeout_while(st, limit, |st| st.latest.is_none())
            .unwrap_or_else(|e| e.into_inner());
        st.latest.clone()
    }

    /// The window to repaint when a new copy is in.
    pub fn set_wake(&self, ctx: &egui::Context) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx.clone());
    }
}

/// What moves when the helpers may have changed: mdm_tools' generation (an install, an update, a
/// removal, a program chosen), and on Android the helpers the app carries, once unpacked. Asked
/// every frame ([`Shared::tick`]), so it only looks: it waited for the unpacking, and the app's
/// first frame with it (#2736).
fn generation() -> u64 {
    let moved = mdm_tools::autoupdate::generation() << 1;
    #[cfg(target_os = "android")]
    return moved | u64::from(mdm_tools::android::ready());
    #[cfg(not(target_os = "android"))]
    moved
}

/// Off-screen test copies, `MDM_TEST_SLOW_HELPERS=<ms>`: each read of the helpers waits that long
/// first, as a slow folder in PATH makes it (a browser's look-up that comes before the first read
/// is in, tried for real).
fn test_slow_read() {
    if !crate::offscreen() {
        return;
    }
    let ms: u64 = std::env::var("MDM_TEST_SLOW_HELPERS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms)); // sleep-ok: a test copy's slow helpers, asked for by MDM_TEST_SLOW_HELPERS
    }
}

/// The app's shared status: the tools folder `mdm_tools::tools_dir` names.
static SHARED: LazyLock<Shared> = LazyLock::new(|| {
    Shared::new(
        mdm_tools::tools_dir,
        |dir| {
            test_slow_read();
            Found::read(dir)
        },
        generation,
    )
});

/// The app's shared status.
pub fn shared() -> &'static Shared {
    &SHARED
}

/// [`Shared::latest`] of the app's.
pub fn latest() -> Option<Arc<Status>> {
    shared().latest()
}

/// [`Shared::latest_after`] of the app's.
pub fn latest_after(ticket: u64) -> Option<Arc<Status>> {
    shared().latest_after(ticket)
}

/// [`Shared::refresh`] of the app's.
pub fn refresh() -> u64 {
    shared().refresh()
}

/// [`Shared::current`] of the app's.
pub fn current() -> Arc<Status> {
    shared().current()
}

/// [`Shared::tick`] of the app's.
pub fn tick() {
    shared().tick()
}

/// [`Shared::opened`] of the app's.
pub fn opened() {
    shared().opened()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A shared status of a test's own over the tools folder `dir`, the helpers found as
    /// [`Found::read`] finds them, counting its reads.
    fn own(
        dir: PathBuf,
        generation: &'static AtomicU64,
        reads: &'static AtomicU64,
    ) -> &'static Shared {
        Box::leak(Box::new(Shared::new(
            move || Some(dir.clone()),
            move |d| {
                reads.fetch_add(1, Ordering::SeqCst);
                Found::read(d)
            },
            move || generation.load(Ordering::SeqCst),
        )))
    }

    /// Polls `f` until it is Some, up to 10 s.
    fn within<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < until, "nothing came within 10 s");
            std::thread::sleep(Duration::from_millis(10)); // sleep-ok: polls a reading thread, with a deadline
        }
    }

    /// MDM's own copy of `tool` "installed" in `dir` as an install leaves it: its program in a
    /// folder of its version, `current.json` naming it.
    fn install(dir: &Path, tool: &str, exe_name: &str) -> Installed {
        let folder = dir.join(tool).join("1.0");
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join(exe_name);
        std::fs::write(&exe, b"x").unwrap();
        let i = Installed {
            version: "1.0".into(),
            exe,
        };
        std::fs::write(
            dir.join(tool).join("current.json"),
            serde_json::to_vec(&i).unwrap(),
        )
        .unwrap();
        i
    }

    /// Nothing until the first read is in; then what is there. An install (the generation moves)
    /// is read again by `tick`, and so is a removal; nothing is read while nothing changed.
    #[test]
    fn the_status_follows_an_install_and_a_removal() {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        static READS: AtomicU64 = AtomicU64::new(0);
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let shared = own(dir.clone(), &GENERATION, &READS);
        assert!(shared.latest().is_none(), "still checking: nothing known");
        shared.tick();
        assert!(
            shared.latest().is_none(),
            "tick reads nothing before the first ask"
        );

        let first = shared.refresh();
        let before = within(|| shared.latest_after(first));
        let gallery = if cfg!(windows) {
            "gallery-dl.exe"
        } else {
            "gallery-dl"
        };
        // Whatever the system has, MDM's own copy goes first once installed.
        assert_ne!(
            before
                .found
                .gallery
                .as_ref()
                .map(|i| i.exe.starts_with(&dir)),
            Some(true)
        );
        let reads = READS.load(Ordering::SeqCst);
        shared.tick();
        shared.tick();
        assert_eq!(READS.load(Ordering::SeqCst), reads, "no change, no read");

        // Installed (mdm_tools moves the generation as it switches to it).
        let own_copy = install(&dir, "gallery-dl", gallery);
        GENERATION.fetch_add(1, Ordering::SeqCst);
        shared.tick();
        let after = within(|| {
            shared
                .latest()
                .filter(|s| s.generation == GENERATION.load(Ordering::SeqCst))
        });
        assert_eq!(after.found.gallery, Some(own_copy.clone()));
        assert_eq!(after.found.gallery_ready, Some(own_copy.clone()));
        assert!(after.ticket > before.ticket);

        // Removed.
        std::fs::remove_dir_all(dir.join("gallery-dl")).unwrap();
        GENERATION.fetch_add(1, Ordering::SeqCst);
        shared.tick();
        let gone = within(|| {
            shared
                .latest()
                .filter(|s| s.generation == GENERATION.load(Ordering::SeqCst))
        });
        assert_ne!(gone.found.gallery, Some(own_copy));
        assert_eq!(gone.found.gallery_ready, None);
    }

    /// A window opening reads again only when the copy is old; `read_now` (beside the window)
    /// shares what it read at once; `wait_first` gives up at its limit when no read is in.
    #[test]
    fn opening_and_reading_now() {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        static READS: AtomicU64 = AtomicU64::new(0);
        let tmp = tempfile::tempdir().unwrap();
        let shared = own(tmp.path().to_path_buf(), &GENERATION, &READS);
        assert!(shared.wait_first(Duration::from_millis(20)).is_none());
        shared.opened();
        let first = within(|| shared.latest());
        let reads = READS.load(Ordering::SeqCst);
        shared.opened();
        assert_eq!(READS.load(Ordering::SeqCst), reads, "fresh: not read again");
        let now = shared.read_now();
        assert!(now.ticket > first.ticket);
        assert_eq!(shared.latest().unwrap().ticket, now.ticket);
        assert!(shared.wait_first(Duration::from_millis(20)).is_some());

        // A start beside the window takes the fresh copy without reading (a playlist's many
        // starts read once)...
        let reads = READS.load(Ordering::SeqCst);
        for _ in 0..200 {
            assert_eq!(shared.current().ticket, now.ticket);
        }
        assert_eq!(READS.load(Ordering::SeqCst), reads, "fresh: read once");
        // ...and reads again right after an install (the generation moved), however fresh.
        GENERATION.fetch_add(1, Ordering::SeqCst);
        let after = shared.current();
        assert_eq!(READS.load(Ordering::SeqCst), reads + 1);
        assert_eq!(after.generation, GENERATION.load(Ordering::SeqCst));
        assert_eq!(shared.current().ticket, after.ticket, "then fresh again");
    }

    /// A read asked while one runs is answered by one more read after it, never lost.
    #[test]
    fn an_ask_during_a_read_is_answered() {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        static READS: AtomicU64 = AtomicU64::new(0);
        let tmp = tempfile::tempdir().unwrap();
        let shared = own(tmp.path().to_path_buf(), &GENERATION, &READS);
        let mut last = 0;
        for _ in 0..20 {
            last = shared.refresh();
        }
        let s = within(|| shared.latest_after(last));
        assert_eq!(s.ticket, last);
        // Fewer reads than asks: asks made while one ran share the next.
        assert!(READS.load(Ordering::SeqCst) <= 20);
    }
}
