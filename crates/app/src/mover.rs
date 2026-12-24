//! Downloads moved to another folder beside the window (follows #743, #1170).
//!
//! File Properties' **Move** and **Move/Rename** numbered each download's name in the chosen
//! folder on the window's thread (`naming::destination`), which reads a folder that may sit on a
//! sleeping hard disk or a network share that doesn't answer; **Move/Rename** on finished files
//! also started a copy thread per file without holding the chosen name until the copy landed.
//!
//! Here two threads work through what is asked, each in the order it was asked:
//! - `move names` looks at the folders and picks the names: a finished file moved to a folder
//!   takes a free name there, held ([`mdm_engine::naming::reserve`]) until its move is done, so a
//!   download starting or another move behind it numbers past it; an unfinished download of MDM's
//!   own engine (#1739) gets its free name, held, handed back to the window, which moves its part
//!   file and resume state the crash-safe way (`relocate.rs`); an unstarted video, torrent or
//!   gallery takes its folder at once on the window's thread under a name kept apart from the
//!   other rows there, and its numbered name past the folder's files is settled here.
//! - `move files` moves the finished files, one after the other (a copy to another drive takes a
//!   while, and several at once only slow each other). Just before a file moves, its new name is
//!   looked at again: one that something took meanwhile is numbered on instead of replaced. A
//!   copy goes under a temporary name first (`relocate::move_file`).
//!
//! A name is never waited for behind a long copy. A row whose move is under way doesn't start,
//! isn't redownloaded or deleted, and an outcome applies only while it is still the row that was
//! moved. MDM's end lets no new step begin, waits a moment for the one under way, and closes the
//! gate ([`crate::relocate::Gate`]) before the list is written for the last time: nothing lands
//! after it.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use mdm_engine::naming::{self, Reservation};

use crate::relocate::Gate;

type Touch = dyn Fn(&Path) + Send + Sync;
type Transfer = dyn Fn(&Path, &Path, &Gate) -> Result<(), String> + Send + Sync;
type Wake = dyn Fn() + Send + Sync;

/// What a torrent's move does around its files (app.rs): called with their place before they
/// move; what it gives back is called with their new place once they are there.
pub type Around = Box<dyn FnOnce(&Path) -> Option<Box<dyn FnOnce(&Path) + Send>> + Send>;

/// Move a finished file the way MDM does (`relocate::move_file` on the real disk).
pub fn move_file(from: &Path, to: &Path, gate: &Gate) -> Result<(), String> {
    crate::relocate::move_file(from, to, &crate::relocate::Disk::REAL, gate)
}

/// One download's move or folder placement in a batch.
pub enum Step {
    /// A finished download moved to an exact path chosen in Save As. `hold`: `to`, reserved on
    /// the window's thread as it was asked (None: another download of this process holds it, so
    /// it is numbered on). `replace`: the user was asked about the file at `to` and agreed to
    /// replace it. Never guessed from a file being there: without it the move numbers on past
    /// that file.
    Exact {
        id: u64,
        from: PathBuf,
        to: PathBuf,
        replace: bool,
        hold: Option<Reservation>,
        around: Option<Around>,
    },
    /// A finished download moved into `dir` under `name` (numbered if taken there).
    InFolder {
        id: u64,
        from: PathBuf,
        dir: PathBuf,
        name: String,
        /// Lowercase paths of the rows already in `dir` before this batch.
        listed: HashSet<String>,
        around: Option<Around>,
    },
    /// An unfinished download of MDM's own engine (#1739) going to `dir` under `name`: its free
    /// name there, held, handed back ([`Outcome::Chosen`]).
    Choose {
        id: u64,
        from: PathBuf,
        dir: PathBuf,
        name: String,
        listed: HashSet<String>,
        /// Moved into a folder (its name kept), not named in Save As.
        folder_move: bool,
    },
    /// An unstarted download placed into `dir` under `name` (numbered past `dir`'s files and
    /// earlier steps of the batch). `asked` is the path its row took at once.
    Place {
        id: u64,
        asked: PathBuf,
        dir: PathBuf,
        name: String,
        /// `Some(named)` for a video (`named`: the user typed its name); `None` for the others.
        video: Option<bool>,
        /// Lowercase paths (others) or stems (videos) of rows already in `dir` before this batch.
        listed: HashSet<String>,
    },
}

impl Step {
    fn id(&self) -> u64 {
        match self {
            Step::Exact { id, .. }
            | Step::InFolder { id, .. }
            | Step::Choose { id, .. }
            | Step::Place { id, .. } => *id,
        }
    }

    /// What is said when this step couldn't be done (its thread failed).
    fn failed(&self) -> Outcome {
        match self {
            Step::Exact { id, from, .. }
            | Step::InFolder { id, from, .. }
            | Step::Choose { id, from, .. } => Outcome::Moved {
                id: *id,
                from: from.clone(),
                result: Err(thread_failed()),
            },
            Step::Place { id, asked, .. } => Outcome::Placed {
                id: *id,
                asked: asked.clone(),
                to: asked.clone(),
            },
        }
    }
}

/// A name held for an unfinished download's move until the window has taken it on.
#[derive(Debug)]
pub struct Held(pub Option<Reservation>);

impl PartialEq for Held {
    /// What is held is the outcome's `to`: two outcomes are alike by that.
    fn eq(&self, _: &Held) -> bool {
        true
    }
}

impl Eq for Held {}

/// What finished on the mover's threads, for the window to apply.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A finished file's move: its new place, or why it stayed. Applied only to a row still at
    /// `from`, finished and not running.
    Moved {
        id: u64,
        from: PathBuf,
        result: Result<PathBuf, String>,
    },
    /// An unfinished download's free name in its new folder, held: the window moves it there.
    Chosen {
        id: u64,
        from: PathBuf,
        to: PathBuf,
        hold: Held,
        folder_move: bool,
    },
    /// An unstarted download's numbered name: taken only by a row still at `asked`.
    Placed {
        id: u64,
        asked: PathBuf,
        to: PathBuf,
    },
}

impl Outcome {
    fn id(&self) -> u64 {
        match self {
            Outcome::Moved { id, .. } | Outcome::Chosen { id, .. } | Outcome::Placed { id, .. } => {
                *id
            }
        }
    }
}

fn low(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Where an unstarted download named `name` goes in `dir` before the disk is looked at: fitted to
/// `dir`'s path limits and kept apart from `taken` (lowercase paths in `dir`). Never touches the
/// disk.
pub fn guess_file_in(dir: &Path, name: &str, taken: &mut HashSet<String>) -> PathBuf {
    // Shortened before it is numbered, so " (n)" always survives (a long name looped for ever).
    let fitted = naming::fit_name(dir, name).unwrap_or_else(|| name.to_owned());
    let (stem, ext) = split_ext(&fitted);
    for cand in
        std::iter::once(fitted.clone()).chain((1u32..).map(|n| format!("{stem} ({n}){ext}")))
    {
        let p = dir.join(&cand);
        if taken.insert(low(&p)) {
            return p;
        }
    }
    unreachable!("unbounded search finds a free name")
}

/// Where an unstarted video named `name` goes in `dir` before the disk is looked at: its stem
/// fitted to `dir`'s limits (unless `named` by the user) and kept apart from `taken_stems`
/// (lowercase stems in `dir`). Never touches the disk.
pub fn guess_video_in(
    dir: &Path,
    name: &str,
    named: bool,
    taken_stems: &mut HashSet<String>,
) -> PathBuf {
    let fitted = if named {
        name.to_owned()
    } else {
        naming::fit_stem(dir, name).unwrap_or_else(|| name.to_owned())
    };
    let (stem, ext) = split_ext(&fitted);
    for cand in std::iter::once(stem.to_owned()).chain((1u32..).map(|n| format!("{stem} ({n})"))) {
        if taken_stems.insert(cand.to_lowercase()) {
            return dir.join(format!("{cand}{ext}"));
        }
    }
    unreachable!("unbounded search finds a free stem")
}

/// Something of another download, or a file, is at `p` on the disk.
fn disk_taken(p: &Path) -> bool {
    p.exists() || beside_taken(p)
}

/// Another download's part file or resume state is beside `p`.
fn beside_taken(p: &Path) -> bool {
    naming::part_path(p).exists() || mdm_engine::state::state_path(p).exists()
}

/// Whether `a` and `b` are one file under two spellings: where letter case doesn't count (NTFS,
/// APFS, Android's storage), `film.mkv` moved to `Film.mkv` finds itself there.
fn same_file(a: &Path, b: &Path) -> bool {
    if low(a) != low(b) {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return (a.dev(), a.ino()) == (b.dev(), b.ino());
        }
    }
    crate::deferred_rename::same_existing_entry(a, b)
}

/// Whether moving the file `from` to `to` would replace another file. Looks at the disk: not on
/// the window's thread.
pub fn would_replace(from: &Path, to: &Path) -> bool {
    to.exists() && !same_file(from, to)
}

/// Pick and reserve a free path in `dir` for `name` (fitted, then numbered), skipping `taken`,
/// what is on the disk and what this process holds.
fn reserve_in_folder(
    dir: &Path,
    name: &str,
    taken: &HashSet<String>,
) -> (PathBuf, String, Reservation) {
    let fitted = naming::fit_name(dir, name).unwrap_or_else(|| name.to_owned());
    let (stem, ext) = split_ext(&fitted);
    for cand in
        std::iter::once(fitted.clone()).chain((1u32..).map(|n| format!("{stem} ({n}){ext}")))
    {
        let p = dir.join(&cand);
        let key = low(&p);
        if taken.contains(&key) || disk_taken(&p) {
            continue;
        }
        if let Some(hold) = naming::reserve(&p) {
            return (p, key, hold);
        }
    }
    unreachable!("unbounded search finds a free name")
}

/// A finished file's move, its name picked, for `move files`.
struct Job {
    id: u64,
    from: PathBuf,
    to: PathBuf,
    /// The user agreed to replace the file at `to` ([`Step::Exact`]). Otherwise a file there is
    /// kept, and the move numbers on past it.
    replace: bool,
    hold: Option<Reservation>,
    around: Option<Around>,
}

/// What both threads share: how the disk is reached, the window woken, and what is left to do.
struct Shared {
    touch: Box<Touch>,
    transfer: Box<Transfer>,
    wake: Box<Wake>,
    /// Steps handed over and not done yet ([`Mover::finish`] waits for none).
    pending: (Mutex<usize>, Condvar),
    /// MDM's end: no step begins any more.
    stop: AtomicBool,
    /// A thread of the mover ended (it only ends with the mover, unless it failed).
    ended: AtomicBool,
    gate: Gate,
}

impl Shared {
    fn done(&self) {
        let (n, cv) = &self.pending;
        let mut n = n.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        cv.notify_all();
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// Marks its thread's end on the mover, however the thread ends.
struct Ends(Arc<Shared>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.ended.store(true, Ordering::SeqCst);
        (self.0.wake)();
    }
}

/// The names one batch has picked, per folder.
#[derive(Default)]
struct Names {
    files: HashSet<String>,
    stems: HashMap<PathBuf, HashSet<String>>,
}

impl Names {
    fn took(&mut self, dir: &Path, p: &Path) {
        self.files.insert(low(p));
        if let Some(s) = p.file_stem() {
            self.stems
                .entry(dir.to_owned())
                .or_default()
                .insert(s.to_string_lossy().to_lowercase());
        }
    }

    fn with(&self, listed: &HashSet<String>) -> HashSet<String> {
        self.files.union(listed).cloned().collect()
    }
}

/// One step on `move names`: a name picked (and the finished file handed to `move files`
/// through `forward`), or its outcome given through `emit`.
fn name_step(
    step: Step,
    names: &mut Names,
    shared: &Shared,
    forward: &mut dyn FnMut(Job),
    emit: &mut dyn FnMut(Outcome),
) {
    match step {
        Step::Exact {
            id,
            from,
            to,
            replace,
            hold,
            around,
        } => {
            (shared.touch)(to.parent().unwrap_or(&to));
            forward(Job {
                id,
                from,
                to,
                replace,
                hold,
                around,
            });
        }
        Step::InFolder {
            id,
            from,
            dir,
            name,
            listed,
            around,
        } => {
            (shared.touch)(&dir);
            naming::wait_cleared(&dir);
            let (to, _, hold) = reserve_in_folder(&dir, &name, &names.with(&listed));
            names.took(&dir, &to);
            forward(Job {
                id,
                from,
                to,
                replace: false,
                hold: Some(hold),
                around,
            });
        }
        Step::Choose {
            id,
            from,
            dir,
            name,
            listed,
            folder_move,
        } => {
            (shared.touch)(&dir);
            naming::wait_cleared(&dir);
            let (to, _, hold) = reserve_in_folder(&dir, &name, &names.with(&listed));
            names.took(&dir, &to);
            emit(Outcome::Chosen {
                id,
                from,
                to,
                hold: Held(Some(hold)),
                folder_move,
            });
        }
        Step::Place {
            id,
            asked,
            dir,
            name,
            video,
            listed,
        } => {
            (shared.touch)(&dir);
            naming::wait_cleared(&dir);
            let to = if let Some(named) = video {
                let stems = names.stems.entry(dir.clone()).or_default();
                let in_use = |s: &str| {
                    let s = s.to_lowercase();
                    stems.contains(&s) || listed.contains(&s)
                };
                if named {
                    naming::typed_stem_destination(&dir, &name, in_use)
                } else {
                    naming::stem_destination(&dir, &name, in_use)
                }
            } else {
                // Picked, not held: an unstarted row has no file to hold the name with.
                let (p, _, hold) = reserve_in_folder(&dir, &name, &names.with(&listed));
                drop(hold);
                p
            };
            names.took(&dir, &to);
            emit(Outcome::Placed { id, asked, to });
        }
    }
}

/// One finished file moved on `move files`: its name looked at again just before (something
/// that came there meanwhile is never replaced: the move numbers on past it), then moved.
fn file_job(job: Job, shared: &Shared) -> Outcome {
    let Job {
        id,
        from,
        mut to,
        replace,
        mut hold,
        around,
    } = job;
    let dir = to.parent().unwrap_or(Path::new("")).to_owned();
    (shared.touch)(&dir);
    // Only the file the user agreed to replace is replaced: another download's files beside it
    // are not.
    let came = beside_taken(&to) || (!replace && would_replace(&from, &to));
    if came || hold.is_none() {
        let name = to
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (p, _, h) = reserve_in_folder(&dir, &name, &HashSet::new());
        tracing::info!(
            "move: {} was taken meanwhile; {} instead",
            to.display(),
            p.display()
        );
        (to, hold) = (p, Some(h));
    }
    let after = around.and_then(|a| a(&from));
    let result = (shared.transfer)(&from, &to, &shared.gate);
    if result.is_ok()
        && let Some(after) = after
    {
        after(&to);
    }
    drop(hold);
    Outcome::Moved {
        id,
        from,
        result: result.map(|()| to),
    }
}

/// Run a step's work; a panic in it gives `failed` instead of a stuck mover.
fn guarded(work: impl FnOnce() -> Option<Outcome>, failed: Outcome) -> Option<Outcome> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
        tracing::warn!("move: a move failed on its thread");
        Some(failed)
    })
}

/// What is said of a move whose thread failed.
fn thread_failed() -> String {
    // i18n: why a download could not be moved (after "The file could not be moved: "): MDM's own thread for moves failed; the user can try the move again
    crate::i18n::t("the move stopped unexpectedly, try again").to_owned()
}

/// The threads that move finished files and settle folder names, in order.
pub struct Mover {
    tx: Option<mpsc::Sender<Vec<Step>>>,
    rx: mpsc::Receiver<Outcome>,
    ready: Vec<Outcome>,
    in_flight: HashSet<u64>,
    shared: Arc<Shared>,
}

impl Mover {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Mover {
        Mover::with(|_| {}, move_file, wake)
    }

    pub(crate) fn with(
        touch: impl Fn(&Path) + Send + Sync + 'static,
        transfer: impl Fn(&Path, &Path, &Gate) -> Result<(), String> + Send + Sync + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Mover {
        let shared = Arc::new(Shared {
            touch: Box::new(touch),
            transfer: Box::new(transfer),
            wake: Box::new(wake),
            pending: Default::default(),
            stop: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            gate: Gate::default(),
        });
        let (work_tx, work_rx) = mpsc::channel::<Vec<Step>>();
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (out_tx, out_rx) = mpsc::channel::<Outcome>();
        let files = std::thread::Builder::new()
            .name("move files".into())
            .spawn({
                let (shared, out_tx) = (shared.clone(), out_tx.clone());
                move || {
                    let _ends = Ends(shared.clone());
                    for job in job_rx {
                        if !shared.stopped() {
                            let began = Instant::now();
                            let failed = Outcome::Moved {
                                id: job.id,
                                from: job.from.clone(),
                                result: Err(thread_failed()),
                            };
                            let out = guarded(|| Some(file_job(job, &shared)), failed);
                            if began.elapsed() >= Duration::from_secs(1) {
                                tracing::info!(
                                    "move: a file took {} ms, beside the window",
                                    began.elapsed().as_millis()
                                );
                            }
                            if let Some(out) = out {
                                let _ = out_tx.send(out);
                            }
                            (shared.wake)();
                        }
                        shared.done();
                    }
                }
            });
        let names = files.ok().and_then(|_| {
            std::thread::Builder::new()
                .name("move names".into())
                .spawn({
                    let shared = shared.clone();
                    move || {
                        let _ends = Ends(shared.clone());
                        for batch in work_rx {
                            let mut names = Names::default();
                            for step in batch {
                                if shared.stopped() {
                                    shared.done();
                                    continue;
                                }
                                let failed = step.failed();
                                let mut forwarded = false;
                                let out = guarded(
                                    || {
                                        let mut out = None;
                                        name_step(
                                            step,
                                            &mut names,
                                            &shared,
                                            &mut |job| forwarded = job_tx.send(job).is_ok(),
                                            &mut |o| out = Some(o),
                                        );
                                        out
                                    },
                                    failed,
                                );
                                if let Some(out) = out {
                                    let _ = out_tx.send(out);
                                    (shared.wake)();
                                }
                                // A finished file's step is done once `move files` has moved it.
                                if !forwarded {
                                    shared.done();
                                }
                            }
                        }
                    }
                })
                .ok()
        });
        if names.is_none() {
            tracing::warn!("move: no thread to move files on; they move at once");
        }
        Mover {
            tx: names.map(|_| work_tx),
            rx: out_rx,
            ready: Vec::new(),
            in_flight: HashSet::new(),
            shared,
        }
    }

    /// Hand `batch` to the mover, after the batches before. Returns at once.
    pub fn submit(&mut self, batch: Vec<Step>) {
        if batch.is_empty() {
            return;
        }
        for step in &batch {
            self.in_flight.insert(step.id());
        }
        *self
            .shared
            .pending
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner()) += batch.len();
        let batch = match &self.tx {
            Some(tx) => match tx.send(batch) {
                Ok(()) => return,
                Err(mpsc::SendError(batch)) => batch,
            },
            None => batch,
        };
        // No thread to move on: here, at once (as before the mover).
        let mut names = Names::default();
        for step in batch {
            let mut jobs = Vec::new();
            name_step(
                step,
                &mut names,
                &self.shared,
                &mut |job| jobs.push(job),
                &mut |o| self.ready.push(o),
            );
            for job in jobs {
                self.ready.push(file_job(job, &self.shared));
            }
            self.shared.done();
        }
    }

    /// Whether download `id`'s move is under way (its name being picked, or its file moving).
    pub fn is_moving(&self, id: u64) -> bool {
        self.in_flight.contains(&id)
    }

    /// The downloads whose move is under way (a "when done" waits for them, #2535).
    pub fn moving_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.in_flight.iter().copied()
    }

    /// Whether any move is under way.
    pub fn has_moves(&self) -> bool {
        !self.in_flight.is_empty()
    }

    /// Drain the outcomes that have finished since the last call. Never waits. When a thread of
    /// the mover is gone, every move still under way is said to have failed (none stays "Moving
    /// the file..." for ever), and the next moves are done at once on the caller's thread.
    pub fn take(&mut self) -> Vec<Outcome> {
        let mut out = std::mem::take(&mut self.ready);
        while let Ok(o) = self.rx.try_recv() {
            out.push(o);
        }
        for o in &out {
            self.in_flight.remove(&o.id());
        }
        if self.tx.is_some() && self.shared.ended.load(Ordering::SeqCst) {
            tracing::warn!("move: the mover's threads are gone; moves are done at once");
            self.tx = None;
            for id in std::mem::take(&mut self.in_flight) {
                out.push(Outcome::Moved {
                    id,
                    from: PathBuf::new(),
                    result: Err(thread_failed()),
                });
            }
            *self
                .shared
                .pending
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = 0;
        }
        out
    }

    /// MDM's end: no step begins any more; the one under way may finish for at most `wait` (a
    /// disk that holds a move doesn't hold the exit); then nothing lands any more, so the list
    /// written next says where every file is. True when nothing was left.
    pub fn finish(&self, wait: Duration) -> bool {
        self.shared.stop.store(true, Ordering::SeqCst);
        let (n, done) = &self.shared.pending;
        let left = n.lock().unwrap_or_else(|e| e.into_inner());
        let (left, _) = done
            .wait_timeout_while(left, wait, |n| *n > 0)
            .unwrap_or_else(|e| e.into_inner());
        let clear = *left == 0;
        drop(left);
        self.shared.gate.close();
        clear
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    fn in_folder(id: u64, from: &Path, dir: &Path, name: &str) -> Step {
        Step::InFolder {
            id,
            from: from.to_owned(),
            dir: dir.to_owned(),
            name: name.into(),
            listed: HashSet::new(),
            around: None,
        }
    }

    /// The outcomes in the order of their downloads (the two threads give them in their own).
    fn by_id(mut out: Vec<Outcome>) -> Vec<Outcome> {
        out.sort_by_key(Outcome::id);
        out
    }

    /// Takes outcomes until `n` came (10 s at most).
    fn take_n(mover: &mut Mover, n: usize) -> Vec<Outcome> {
        let end = Instant::now() + LONG;
        let mut out = Vec::new();
        while out.len() < n {
            assert!(Instant::now() < end, "only {out:?} came");
            out.extend(mover.take());
            std::thread::sleep(Duration::from_millis(5));
        }
        out
    }

    /// A transfer, the sender that lets its held moves go, and where each held move goes.
    type Held3 = (Box<Transfer>, mpsc::Sender<()>, mpsc::Receiver<PathBuf>);

    /// A transfer that waits for `release` before moving a file from `held`'s folder.
    fn held_transfer(held: PathBuf) -> Held3 {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (entered_tx, entered_rx) = mpsc::channel::<PathBuf>();
        let release_rx = Mutex::new(release_rx);
        let transfer = move |from: &Path, to: &Path, gate: &Gate| {
            if from.parent() == Some(held.as_path()) {
                let _ = entered_tx.send(to.to_owned());
                let _ = release_rx.lock().unwrap().recv_timeout(LONG);
            }
            move_file(from, to, gate)
        };
        (Box::new(transfer), release_tx, entered_rx)
    }

    #[test]
    fn a_slow_disk_never_holds_the_caller_and_keeps_names_apart() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        std::fs::write(dst.path().join("a.bin"), b"existing").unwrap();
        let f1 = src.path().join("one.bin");
        let f2 = src.path().join("two.bin");
        std::fs::write(&f1, b"first").unwrap();
        std::fs::write(&f2, b"second").unwrap();

        let gate = Arc::new(Mutex::new(()));
        let held = gate.lock().unwrap();
        let mut mover = Mover::with(
            {
                let gate = gate.clone();
                move |_| drop(gate.lock().unwrap())
            },
            move_file,
            || {},
        );

        let began = Instant::now();
        mover.submit(vec![
            in_folder(1, &f1, dst.path(), "a.bin"),
            in_folder(2, &f2, dst.path(), "a.bin"),
            Step::Place {
                id: 3,
                asked: dst.path().join("a.bin"),
                dir: dst.path().to_owned(),
                name: "a.bin".into(),
                video: None,
                listed: HashSet::new(),
            },
        ]);
        assert!(began.elapsed() < Duration::from_millis(500));
        assert!(mover.is_moving(1) && mover.is_moving(2) && mover.is_moving(3));
        assert!(mover.has_moves());
        std::thread::sleep(Duration::from_millis(100));
        assert!(mover.take().is_empty(), "nothing while the disk is held");
        assert!(f1.exists() && f2.exists());

        drop(held);
        let out = by_id(take_n(&mut mover, 3));
        assert!(!mover.has_moves());
        assert_eq!(
            out,
            vec![
                Outcome::Moved {
                    id: 1,
                    from: f1.clone(),
                    result: Ok(dst.path().join("a (1).bin")),
                },
                Outcome::Moved {
                    id: 2,
                    from: f2.clone(),
                    result: Ok(dst.path().join("a (2).bin")),
                },
                Outcome::Placed {
                    id: 3,
                    asked: dst.path().join("a.bin"),
                    to: dst.path().join("a (3).bin"),
                },
            ]
        );
        assert_eq!(
            std::fs::read(dst.path().join("a.bin")).unwrap(),
            b"existing"
        );
        assert_eq!(
            std::fs::read(dst.path().join("a (1).bin")).unwrap(),
            b"first"
        );
        assert_eq!(
            std::fs::read(dst.path().join("a (2).bin")).unwrap(),
            b"second"
        );
    }

    #[test]
    fn a_move_under_way_holds_its_destination_reservation() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let from = src.path().join("a.bin");
        std::fs::write(&from, b"x").unwrap();
        let (transfer, release, entered) = held_transfer(src.path().to_owned());
        let mut mover = Mover::with(|_| {}, transfer, || {});
        mover.submit(vec![in_folder(1, &from, dst.path(), "a.bin")]);
        let chosen = entered.recv_timeout(LONG).unwrap();
        assert_eq!(chosen, dst.path().join("a.bin"));
        assert_eq!(
            naming::unique_path(dst.path(), "a.bin"),
            dst.path().join("a (1).bin"),
            "held while the copy is under way"
        );
        release.send(()).unwrap();
        assert!(mover.finish(LONG));
    }

    /// A move that fails lets go of the name it was given: a later move takes it.
    #[test]
    fn a_failed_move_frees_its_name_for_later_moves() {
        let dst = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        let (ok1, ok2) = (src.path().join("ok1.bin"), src.path().join("ok2.bin"));
        std::fs::write(&ok1, b"ok1").unwrap();
        std::fs::write(&ok2, b"ok2").unwrap();
        let mut mover = Mover::with(
            |_| {},
            |from: &Path, to: &Path, gate: &Gate| {
                if from.ends_with("locked.bin") {
                    Err("in use".into())
                } else {
                    move_file(from, to, gate)
                }
            },
            || {},
        );
        let locked = dst.path().join("locked.bin");
        mover.submit(vec![
            in_folder(1, &locked, dst.path(), "a.bin"),
            in_folder(2, &ok1, dst.path(), "a.bin"),
        ]);
        let out = by_id(take_n(&mut mover, 2));
        assert_eq!(
            out,
            vec![
                Outcome::Moved {
                    id: 1,
                    from: locked,
                    result: Err("in use".into()),
                },
                Outcome::Moved {
                    id: 2,
                    from: ok1,
                    result: Ok(dst.path().join("a (1).bin")),
                },
            ]
        );
        mover.submit(vec![in_folder(3, &ok2, dst.path(), "a.bin")]);
        assert_eq!(
            take_n(&mut mover, 1),
            vec![Outcome::Moved {
                id: 3,
                from: ok2,
                result: Ok(dst.path().join("a.bin")),
            }]
        );
    }

    #[test]
    fn long_names_fit_and_number_without_looping() {
        let dst = tempfile::tempdir().unwrap();
        let long = format!("{}.bin", "a".repeat(260));
        let mut taken = HashSet::new();
        let first = guess_file_in(dst.path(), &long, &mut taken);
        let second = guess_file_in(dst.path(), &long, &mut taken);
        assert_ne!(first, second);
        assert!(naming::path_fits(&first) && naming::path_fits(&second));
    }

    /// An unfinished download's name is picked while a long copy is under way: it never waits
    /// for it.
    #[test]
    fn a_name_never_waits_behind_a_long_copy() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let big = src.path().join("big.bin");
        std::fs::write(&big, b"big").unwrap();
        let (transfer, release, entered) = held_transfer(src.path().to_owned());
        let mut mover = Mover::with(|_| {}, transfer, || {});
        mover.submit(vec![in_folder(1, &big, dst.path(), "big.bin")]);
        entered.recv_timeout(LONG).unwrap();
        mover.submit(vec![Step::Choose {
            id: 2,
            from: src.path().join("part.bin"),
            dir: dst.path().to_owned(),
            name: "big.bin".into(),
            listed: HashSet::new(),
            folder_move: true,
        }]);
        let out = take_n(&mut mover, 1);
        assert_eq!(
            out,
            vec![Outcome::Chosen {
                id: 2,
                from: src.path().join("part.bin"),
                to: dst.path().join("big (1).bin"),
                hold: Held(None),
                folder_move: true,
            }],
            "its name came while the copy waits, past the copy's own"
        );
        assert!(mover.is_moving(1) && !mover.is_moving(2));
        release.send(()).unwrap();
        assert!(mover.finish(LONG));
    }

    /// A Save As target that something took while the move waited its turn is numbered on, not
    /// replaced, and so is one that was there when nobody asked; one the user agreed to replace
    /// is replaced.
    #[test]
    fn a_file_that_came_at_a_save_as_target_meanwhile_is_kept() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let big = src.path().join("big.bin");
        let doc = other.path().join("doc.pdf");
        std::fs::write(&big, b"big").unwrap();
        std::fs::write(&doc, b"moved").unwrap();
        let (transfer, release, entered) = held_transfer(src.path().to_owned());
        let mut mover = Mover::with(|_| {}, transfer, || {});
        mover.submit(vec![in_folder(1, &big, dst.path(), "big.bin")]);
        entered.recv_timeout(LONG).unwrap();
        let target = dst.path().join("report.pdf");
        mover.submit(vec![Step::Exact {
            id: 2,
            from: doc.clone(),
            to: target.clone(),
            replace: false,
            hold: naming::reserve(&target),
            around: None,
        }]);
        // Its name was looked at (a later name's step is done), then a download took it.
        mover.submit(vec![Step::Choose {
            id: 3,
            from: other.path().join("x.bin"),
            dir: other.path().to_owned(),
            name: "x.bin".into(),
            listed: HashSet::new(),
            folder_move: true,
        }]);
        assert_eq!(take_n(&mut mover, 1)[0].id(), 3);
        std::fs::write(&target, b"someone's").unwrap();
        release.send(()).unwrap();
        let out = by_id(take_n(&mut mover, 2));
        assert_eq!(
            out[1],
            Outcome::Moved {
                id: 2,
                from: doc,
                result: Ok(dst.path().join("report (1).pdf")),
            }
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"someone's");
        assert_eq!(
            std::fs::read(dst.path().join("report (1).pdf")).unwrap(),
            b"moved"
        );

        // There as it was chosen, and nobody asked: kept.
        let again = dst.path().join("report (1).pdf");
        let exact = |from: &Path, replace| Step::Exact {
            id: 4,
            from: from.to_owned(),
            to: target.clone(),
            replace,
            hold: naming::reserve(&target),
            around: None,
        };
        mover.submit(vec![exact(&again, false)]);
        let numbered = dst.path().join("report (2).pdf");
        assert_eq!(
            take_n(&mut mover, 1),
            vec![Outcome::Moved {
                id: 4,
                from: again,
                result: Ok(numbered.clone()),
            }]
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"someone's");
        // The user agreed: replaced.
        let again = numbered;
        mover.submit(vec![exact(&again, true)]);
        assert_eq!(
            take_n(&mut mover, 1),
            vec![Outcome::Moved {
                id: 4,
                from: again,
                result: Ok(target.clone()),
            }]
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"moved");
    }

    /// A name that differs only in its letters' case is the file itself where case doesn't count:
    /// it is renamed, not numbered. Another file is another file.
    #[test]
    fn a_file_is_not_in_its_own_way() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("film.mkv"), dir.path().join("b.mkv"));
        std::fs::write(&a, b"film").unwrap();
        std::fs::write(&b, b"another").unwrap();
        assert!(would_replace(&a, &b));
        assert!(!would_replace(&a, &dir.path().join("free.mkv")));
        let to = dir.path().join("Film.mkv");
        let mut mover = Mover::new(|| {});
        mover.submit(vec![Step::Exact {
            id: 1,
            from: a,
            to: to.clone(),
            replace: false,
            hold: naming::reserve(&to),
            around: None,
        }]);
        let out = take_n(&mut mover, 1);
        assert!(
            matches!(&out[0], Outcome::Moved { result: Ok(at), .. } if *at == to),
            "{out:?}"
        );
        let mut names: Vec<String> = (std::fs::read_dir(dir.path()).unwrap())
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["Film.mkv", "b.mkv"]);
        assert_eq!(std::fs::read(&to).unwrap(), b"film");
    }

    /// MDM's end during a move: no step begins after it, and the copy under way doesn't land once
    /// the list is written (the gate closed): every file is where the list says.
    #[test]
    fn quitting_mid_move_starts_nothing_and_lands_nothing() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let (a, b) = (src.path().join("a.bin"), src.path().join("b.bin"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let (transfer, release, entered) = held_transfer(src.path().to_owned());
        let mut mover = Mover::with(|_| {}, transfer, || {});
        mover.submit(vec![
            in_folder(1, &a, dst.path(), "a.bin"),
            in_folder(2, &b, dst.path(), "b.bin"),
        ]);
        entered.recv_timeout(LONG).unwrap();
        assert!(
            !mover.finish(Duration::from_millis(100)),
            "a's move is under way"
        );
        release.send(()).unwrap();
        let out = take_n(&mut mover, 1);
        assert!(
            matches!(
                &out[..],
                [Outcome::Moved {
                    id: 1,
                    result: Err(_),
                    ..
                }]
            ),
            "{out:?}"
        );
        // b's never began.
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end {
            assert!(mover.take().is_empty());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(a.exists() && b.exists());
        assert!(!dst.path().join("a.bin").exists() && !dst.path().join("b.bin").exists());
        assert!(!naming::part_path(&dst.path().join("a.bin")).exists());
    }

    /// A move whose thread fails is said to have failed, and the mover goes on with the next.
    #[test]
    fn a_failing_move_doesnt_leave_the_mover_stuck() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let ok = src.path().join("ok.bin");
        std::fs::write(&ok, b"ok").unwrap();
        let mut mover = Mover::with(
            |_| {},
            |from: &Path, to: &Path, gate: &Gate| {
                if from.ends_with("boom.bin") {
                    panic!("a bug");
                }
                move_file(from, to, gate)
            },
            || {},
        );
        let boom = src.path().join("boom.bin");
        mover.submit(vec![in_folder(1, &boom, dst.path(), "boom.bin")]);
        let out = take_n(&mut mover, 1);
        assert!(
            matches!(
                &out[..],
                [Outcome::Moved {
                    id: 1,
                    result: Err(_),
                    ..
                }]
            ),
            "{out:?}"
        );
        assert!(!mover.has_moves());
        mover.submit(vec![in_folder(2, &ok, dst.path(), "ok.bin")]);
        assert_eq!(
            take_n(&mut mover, 1),
            vec![Outcome::Moved {
                id: 2,
                from: ok,
                result: Ok(dst.path().join("ok.bin")),
            }]
        );
    }
}
