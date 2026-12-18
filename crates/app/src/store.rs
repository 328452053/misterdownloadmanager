//! The download list on disk: `%APPDATA%\misterdownloadmanager\downloads.json`, written with craft-atomic.
//! Also holds the list's column layout (order, widths, visibility, sort).
//!
//! Generations: `downloads.json.bak` is the list before the last save; `.1.bak` and `.2.bak`
//! are older, rotated at most every `GENERATION_EVERY` and only when the list changed. Loading
//! takes the newest that parses. A damaged list is kept as `.corrupt-<unix time>.bak` (a damaged
//! generation as `.corrupt-<unix time>.gen<n>.bak`), its sign-ins stay in the keychain as long as
//! it is there, and a list that exists but can't be read is never overwritten.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::list::Layout;
use crate::model::{Item, Status};
use crate::queue::Queue;
use crate::settings::Settings;

#[derive(Deserialize, Default)]
struct ListFile {
    next_id: u64,
    items: Vec<Item>,
    #[serde(default)]
    columns: Option<Layout>,
    #[serde(default = "earlier_settings")]
    settings: Settings,
    #[serde(default)]
    queues: Vec<Queue>,
    /// The list format: 2 since queues default to 4 files at once (D-012).
    #[serde(default)]
    version: u32,
}

/// A list without settings is an earlier version's: no first start (category folders).
fn earlier_settings() -> Settings {
    Settings {
        category_folders_initialized: true,
        ..Settings::default()
    }
}

/// The list format written now (a list backup says it too, listbackup.rs).
pub(crate) const VERSION: u32 = 2;

pub struct Loaded {
    pub next_id: u64,
    pub items: Vec<Item>,
    pub columns: Option<Layout>,
    pub settings: Settings,
    pub queues: Vec<Queue>,
}

pub fn path() -> Option<PathBuf> {
    mdm_ipc::data_dir().map(|d| d.join("downloads.json"))
}

/// Load the list; a missing file gives an empty list, a damaged one is kept aside.
pub fn load() -> Loaded {
    let empty = Loaded {
        next_id: 1,
        items: Vec::new(),
        columns: None,
        settings: Settings::default(),
        queues: Vec::new(),
    };
    let Some(p) = path() else { return empty };
    load_from(&p, empty)
}

/// Only the settings, read without touching anything (the command line's debrid accounts,
/// #44): the list as `load` would take it (the file, else its newest generation), but a damaged
/// file is left where it is for the app to deal with. None: no list, or none that reads.
pub fn settings_only() -> Option<Settings> {
    #[derive(Deserialize)]
    struct Only {
        #[serde(default)]
        settings: Settings,
    }
    let p = path()?;
    let read = |p: &Path| {
        let bytes = std::fs::read(p).ok()?;
        let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        serde_json::from_slice::<Only>(json).ok().map(|o| {
            let mut settings = o.settings;
            settings.settle_proxy();
            settings
        })
    };
    read(&p).or_else(|| {
        [
            backup_path(&p),
            generation_path(&p, 1),
            generation_path(&p, 2),
        ]
        .iter()
        .find_map(|g| read(g))
    })
}

/// How often an older generation is kept.
const GENERATION_EVERY: Duration = Duration::from_secs(10 * 60);

/// Lists that exist but couldn't be read (permissions, a lock), or that don't read and couldn't
/// be put aside: never saved over.
fn blocked() -> &'static Mutex<HashSet<PathBuf>> {
    static BLOCKED: std::sync::OnceLock<Mutex<HashSet<PathBuf>>> = std::sync::OnceLock::new();
    BLOCKED.get_or_init(Default::default)
}

/// What this process knows of a list's files without reading them again.
#[derive(Default)]
struct Remembered {
    /// The list the path last held, as written by [`write`] or loaded from its own file: what
    /// the next save's backups are made from, so the file isn't read again just before it is
    /// replaced.
    list: Option<Vec<u8>>,
    /// A hash of what this process last wrote to its `.1.bak`: whether the list changed since is
    /// told from it, so `.1.bak` isn't read just before it becomes `.2.bak`.
    first_gen: Option<u64>,
}

fn remembered_lists() -> &'static Mutex<HashMap<PathBuf, Remembered>> {
    static REMEMBERED: std::sync::OnceLock<Mutex<HashMap<PathBuf, Remembered>>> =
        std::sync::OnceLock::new();
    REMEMBERED.get_or_init(Default::default)
}

fn remember(p: &Path, bytes: &[u8]) {
    remembered_lists()
        .lock()
        .unwrap()
        .entry(p.to_owned())
        .or_default()
        .list = Some(bytes.to_vec());
}

fn remembered(p: &Path) -> Option<Vec<u8>> {
    remembered_lists()
        .lock()
        .unwrap()
        .get(p)
        .and_then(|r| r.list.clone())
}

fn hash_of(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn forget(p: &Path) {
    remembered_lists().lock().unwrap().remove(p);
}

pub(crate) fn load_from(p: &Path, mut empty: Loaded) -> Loaded {
    let p = p.to_owned();
    // A list that is there, readable or not, or a generation of one: an earlier start's. Even
    // when none of them reads, this isn't a first start (category folders, `Settings`).
    let there = |q: &Path| {
        !matches!(std::fs::symlink_metadata(q),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    };
    empty.settings.category_folders_initialized |= there(&p)
        || [
            backup_path(&p),
            generation_path(&p, 1),
            generation_path(&p, 2),
        ]
        .iter()
        .any(|g| there(g));
    // Only a list read from its own file is remembered; one from a generation is not.
    forget(&p);
    let parsed = match std::fs::read(&p) {
        Ok(bytes) => parse_bytes(&bytes)
            .inspect(|_| remember(&p, &bytes))
            .or_else(|| {
                // Damaged: keep it aside (never overwrite an earlier one) and use a generation.
                let stamp = now_stamp();
                if !keep_aside(&p, &aside_path(&p, &format!("{stamp}.bak"))) {
                    // The only copy, still in its place: not saved over.
                    blocked().lock().unwrap().insert(p.clone());
                }
                generation_or_aside(&p, stamp)
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => generation_or_aside(&p, now_stamp()),
        // There but unreadable: work from a generation, and don't save over the real list.
        Err(_) => {
            blocked().lock().unwrap().insert(p.clone());
            newest_generation(&p)
        }
    };
    match parsed {
        Some(mut f) => {
            for i in &mut f.items {
                // The page it came from is sent again (#795): the browser's other context
                // (cookies, User-Agent) is memory only.
                i.context.referer = i.referer.clone();
                // A list an older MDM saved dropped the layout of a torrent saved straight in
                // Save to; its address still says so. Its folder is shared, never its own.
                if let Some(t) = &mut i.torrent {
                    if crate::torrents::url_marks_direct(&i.url) {
                        t.create_subfolder = false;
                    } else if !t.create_subfolder {
                        // Migrate folderless rows written before the durable marker existed.
                        // An older build may drop new fields, but preserves this address.
                        crate::torrents::mark_direct(&mut i.url);
                    }
                }
                // Downloads that were running when the app closed are now stopped (resumable).
                if i.status == Status::Downloading {
                    i.status = Status::Stopped;
                    // Android: the app was ended without saying so (its process killed); the
                    // download goes on at this start (`crate::interrupted`).
                    #[cfg(target_os = "android")]
                    crate::interrupted::note(&[i.id]);
                }
                // Each row as saved: the downloads' own folders aren't touched here. Their resume
                // states (the record of what is on disk) are read beside the window once it is
                // open (resumeread.rs, `App::read_resume_states`): a folder that doesn't answer
                // held the window for 21 s before its first frame.
            }
            if f.version < 2 {
                // Before version 2 nothing could set "files at the same time" (no Scheduler),
                // so every 1 there is the old default: IDM's (and our) default is 4.
                for q in f.queues.iter_mut().filter(|q| q.files_at_once == 1) {
                    q.files_at_once = 4;
                }
            }
            let mut settings = f.settings;
            settings.list_known_browsers();
            // A proxy setting never chosen shows as what it does: "Use system settings" (#2730).
            settings.settle_proxy();
            // An earlier version's default File types, untouched, become today's (#208); a list
            // the user edited stays as it is.
            if let Some(types) = mdm_ipc::capture::upgraded_types(&settings.auto_types) {
                settings.auto_types = types.into();
            }
            Loaded {
                next_id: f.next_id.max(1),
                items: f.items,
                columns: f.columns,
                settings,
                queues: f.queues,
            }
        }
        None => empty,
    }
}

/// The list file at `p`, if it reads and parses.
fn parse(p: &Path) -> Option<ListFile> {
    parse_bytes(&std::fs::read(p).ok()?)
}

/// A UTF-8 byte-order mark is tolerated (editors and PowerShell add one).
fn parse_bytes(bytes: &[u8]) -> Option<ListFile> {
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    serde_json::from_slice::<ListFile>(json).ok()
}

/// The list before the last save.
fn backup_path(p: &Path) -> PathBuf {
    p.with_extension("json.bak")
}

/// Older generations: `.1.bak` (at least `GENERATION_EVERY` old when replaced), `.2.bak`.
fn generation_path(p: &Path, n: u32) -> PathBuf {
    p.with_extension(format!("json.{n}.bak"))
}

/// Seconds since 1970: what a copy put aside is named after.
fn now_stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Where a copy of the list at `p` that doesn't read is put aside: `<its name>.corrupt-<rest>`.
fn aside_path(p: &Path, rest: &str) -> PathBuf {
    p.with_extension(format!("json.corrupt-{rest}"))
}

/// Put `file`, which doesn't read, aside as `to`: renamed, or copied when another program holds
/// it open and Windows won't rename it. False when neither could be.
fn keep_aside(file: &Path, to: &Path) -> bool {
    let kept = std::fs::rename(file, to).or_else(|_| std::fs::copy(file, to).map(drop));
    if let Err(e) = &kept {
        tracing::warn!("the list: {} can't be put aside ({e})", file.display());
    }
    kept.is_ok()
}

/// The copies of the list at `p` put aside because they didn't read ([`aside_path`]). Their
/// sign-ins stay in the keychain while they are there (secrets.rs).
pub(crate) fn put_aside(p: &Path) -> std::io::Result<Vec<PathBuf>> {
    let (Some(dir), Some(name)) = (
        p.parent(),
        aside_path(p, "").file_name().map(|n| n.to_owned()),
    ) else {
        return Ok(Vec::new());
    };
    let name = name.to_string_lossy().into_owned();
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&name) && entry.file_type()?.is_file() {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// The newest generation of the list at `p` that parses. One that doesn't is put aside under
/// `stamp`, as the list itself is: the saves that follow rotate the generations, and would write
/// over what may be the only other copy of it.
fn generation_or_aside(p: &Path, stamp: u64) -> Option<ListFile> {
    let mut newest = None;
    for (n, g) in [backup_path(p), generation_path(p, 1), generation_path(p, 2)]
        .iter()
        .enumerate()
    {
        let Ok(bytes) = std::fs::read(g) else {
            continue;
        };
        // Past the newest, only whether it reads: its sign-ins aren't asked of the keychain.
        let list = match newest {
            None => parse_bytes(&bytes),
            Some(_) => crate::secrets::prepared(|| parse_bytes(&bytes)),
        };
        match list {
            Some(list) => newest = newest.or(Some(list)),
            None => {
                keep_aside(g, &aside_path(p, &format!("{stamp}.gen{n}.bak")));
            }
        }
    }
    newest
}

fn newest_generation(p: &Path) -> Option<ListFile> {
    [backup_path(p), generation_path(p, 1), generation_path(p, 2)]
        .iter()
        .find_map(|g| parse(g))
}

/// Before a save: the current list becomes `.bak`, and every `GENERATION_EVERY` (when it
/// changed) also `.1.bak`, the old `.1.bak` moving to `.2.bak`. Only a list that parses is kept:
/// a damaged file never replaces a good generation.
///
/// `previous` is the list as last written or loaded (it was a valid list then): the file isn't
/// read again, which Acronis Active Protection counts as the first half of a ransomware's
/// "read, then replace". Without it, the file is read and must parse.
fn keep_generations(p: &Path, previous: Option<&[u8]>) {
    let current: Cow<[u8]> = match previous {
        Some(bytes) => Cow::Borrowed(bytes),
        None => {
            let Ok(bytes) = std::fs::read(p) else {
                return;
            };
            // Read as it is on the disk: its keychain references aren't opened (secrets.rs),
            // which would ask the keychain on every save, and on the window's thread at the last
            // one.
            if crate::secrets::prepared(|| parse_bytes(&bytes)).is_none() {
                return;
            }
            Cow::Owned(bytes)
        }
    };
    let current = &*current;
    let hash = std::cell::LazyCell::new(|| hash_of(current));
    let _ = std::fs::write(backup_path(p), current);
    let (g1, g2) = (generation_path(p, 1), generation_path(p, 2));
    let g1_age = std::fs::metadata(&g1)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    // Changed since `.1.bak` was written: by what this process wrote there, else (after a
    // start, before it has) by reading it.
    let written = || remembered_lists().lock().unwrap().get(p)?.first_gen;
    let changed = || match written() {
        Some(h) => h != *hash,
        None => std::fs::read(&g1).ok().as_deref() != Some(current),
    };
    let due = match g1_age {
        None => true,
        Some(age) => age >= GENERATION_EVERY && changed(),
    };
    if due {
        if g1.exists() {
            let _ = std::fs::rename(&g1, &g2);
        }
        if std::fs::write(&g1, current).is_ok() {
            remembered_lists()
                .lock()
                .unwrap()
                .entry(p.to_owned())
                .or_default()
                .first_gen = Some(*hash);
        }
    }
}

/// The list written here and now (tests; the app hands it to its [`Saver`]).
#[cfg(test)]
pub(crate) fn save_to(
    p: &Path,
    next_id: u64,
    items: &[Item],
    columns: &Layout,
    settings: &Settings,
    queues: &[Queue],
) -> std::io::Result<()> {
    let json = encode(p, next_id, items, columns, settings, queues)?;
    write(p, &json)
}

/// The list as it is written (refused when it couldn't be read at start: not overwritten).
fn encode(
    p: &Path,
    next_id: u64,
    items: &[Item],
    columns: &Layout,
    settings: &Settings,
    queues: &[Queue],
) -> std::io::Result<Vec<u8>> {
    if blocked().lock().unwrap().contains(p) {
        return Err(std::io::Error::other(
            "the download list could not be read at start; not overwriting it",
        ));
    }
    #[derive(Serialize)]
    struct ListRef<'a> {
        version: u32,
        next_id: u64,
        items: Vec<&'a Item>,
        columns: &'a Layout,
        settings: &'a Settings,
        queues: &'a [Queue],
    }
    // A private window's downloads live in memory only, as the browser keeps them, unless
    // Options → General → "Keep private-window downloads in the list" is on: then they are
    // saved like any other (their request context, cookies included, is never written: memory
    // only for every download). Read back, a row is no longer private in memory but keeps its
    // saved private-window mark (`Item::private_window`), which keeps it apart from normal
    // windows' downloads; so turning the option off later leaves the rows already saved, and a
    // private row of this session goes from the next save.
    let keep_private = settings.keep_private_downloads;
    // The secrets as the disk keeps them: keychain references, or sealed (secrets.rs, #44).
    let settings = &settings.for_disk();
    crate::secrets::prepared(|| {
        serde_json::to_vec_pretty(&ListRef {
            version: VERSION,
            next_id,
            items: items
                .iter()
                .filter(|i| keep_private || !i.context.private)
                .collect(),
            columns,
            settings,
            queues,
        })
    })
    .map_err(std::io::Error::other)
}

/// Write the encoded list: the earlier ones kept as generations, the new one atomically (and
/// flushed to the disk: slow while a big download writes, hence [`Saver`]).
fn write(p: &Path, json: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = p.parent() {
        mdm_ipc::private_dir(dir)?;
    }
    keep_generations(p, remembered(p).as_deref());
    // The list holds the saved logins: its owner's only (the folder too).
    mdm_ipc::private_write(p, json)?;
    remember(p, json);
    // On the disk now: keychain entries it no longer names can go, but those a copy of it put
    // aside still names.
    crate::secrets::vault().after_write_of(p);
    Ok(())
}

/// Saves the list on a thread of its own. The write ends with a flush to the disk, which waited
/// for every byte a big download had written meanwhile: on the window's thread it froze MDM for
/// seconds (a crash report caught it: "freeze in store::save"). The newest list waiting replaces
/// an older one not yet written. Any file the window keeps saving goes the same way
/// ([`Saver::writing`]): Windows holding every write on C: for a shadow copy held the window
/// with it (#513).
pub struct Saver {
    shared: std::sync::Arc<(std::sync::Mutex<SaverState>, std::sync::Condvar)>,
}

#[derive(Default)]
struct SaverState {
    /// What to write next, and its number ([`SaverState::queued`] then).
    waiting: Option<(std::path::PathBuf, Vec<u8>, u64)>,
    writing: bool,
    /// The last write's outcome, not yet taken.
    outcome: Option<Result<(), String>>,
    /// How many lists were handed over; the number of the last one written, and how that went
    /// ([`Written`]: a list handed over later is written in its place, and holds what it held).
    queued: u64,
    written: u64,
    written_error: Option<String>,
}

/// The list as handed to the saver at one moment ([`Saver::last_queued`]): whether it (or a newer
/// one, written in its place) is on the disk now. A download's files move only once the list
/// that names their new place is saved (#1739).
pub struct Written {
    shared: std::sync::Arc<(std::sync::Mutex<SaverState>, std::sync::Condvar)>,
    number: u64,
}

impl Written {
    /// Wait until that list, or a newer one, is written: how its write went. A saver that
    /// writes nothing for two minutes counts as failed (its thread gone, a disk that holds it).
    pub fn wait(&self) -> Result<(), String> {
        let (lock, cv) = &*self.shared;
        let s = lock.lock().unwrap_or_else(|e| e.into_inner());
        let (s, timeout) = cv
            .wait_timeout_while(s, std::time::Duration::from_secs(120), |s| {
                s.written < self.number
            })
            .unwrap_or_else(|e| e.into_inner());
        if timeout.timed_out() && s.written < self.number {
            return Err("the download list was not saved in time".into());
        }
        s.written_error.clone().map_or(Ok(()), Err)
    }
}

impl Saver {
    /// The download list's.
    pub fn new() -> Saver {
        Saver::writing("list saver", write)
    }

    /// A saver thread of its own, `name`, writing what it is handed with `write` (the RSS feeds',
    /// rss.rs).
    pub fn writing(name: &str, write: fn(&Path, &[u8]) -> std::io::Result<()>) -> Saver {
        let shared = std::sync::Arc::new((
            std::sync::Mutex::new(SaverState::default()),
            std::sync::Condvar::new(),
        ));
        let worker = shared.clone();
        let _ = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let (lock, cv) = &*worker;
                loop {
                    let (p, json, number) = {
                        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while s.waiting.is_none() {
                            s = cv.wait(s).unwrap_or_else(|e| e.into_inner());
                        }
                        s.writing = true;
                        s.waiting.take().expect("checked")
                    };
                    let r = write(&p, &json).map_err(|e| e.to_string());
                    let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
                    s.writing = false;
                    s.written = number;
                    s.written_error = r.clone().err();
                    s.outcome = Some(r);
                    cv.notify_all();
                }
            });
        Saver { shared }
    }

    /// Hand the list to the saver thread; an error here is one of encoding (the list refused).
    pub fn save(
        &self,
        next_id: u64,
        items: &[Item],
        columns: &Layout,
        settings: &Settings,
        queues: &[Queue],
    ) -> std::io::Result<()> {
        let Some(p) = path() else { return Ok(()) };
        let json = encode(&p, next_id, items, columns, settings, queues)?;
        self.queue(p, json);
        Ok(())
    }

    /// Hand `json` to the saver thread, to be written as `p`.
    pub fn queue(&self, p: std::path::PathBuf, json: Vec<u8>) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
        s.queued += 1;
        s.waiting = Some((p, json, s.queued));
        cv.notify_all();
    }

    /// The list handed over last ([`Saver::save`]), to wait for on another thread.
    pub fn last_queued(&self) -> Written {
        let number = self
            .shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .queued;
        Written {
            shared: self.shared.clone(),
            number,
        }
    }

    /// The outcome of the last write, once.
    pub fn outcome(&self) -> Option<Result<(), String>> {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .outcome
            .take()
    }

    /// Wait until nothing is waiting or being written (MDM closing), or until `deadline` (the
    /// session ending, which can't wait for a disk that holds its writes). True when all of it
    /// was written.
    pub fn flush_until(&self, deadline: Option<std::time::Instant>) -> bool {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
        while s.waiting.is_some() || s.writing {
            s = match deadline {
                None => cv.wait(s).unwrap_or_else(|e| e.into_inner()),
                Some(d) => {
                    let left = d.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        return false;
                    }
                    cv.wait_timeout(s, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
            };
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdm_engine::state::{ResumeState, state_path};

    fn empty() -> Loaded {
        Loaded {
            next_id: 1,
            items: Vec::new(),
            columns: None,
            settings: Settings::default(),
            queues: Vec::new(),
        }
    }

    #[test]
    fn the_saver_writes_the_newest_list_off_the_calling_thread() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        let saver = Saver::new();
        for id in [3, 5] {
            let json = encode(&p, id, &[], &layout, &Settings::default(), &[]).unwrap();
            saver.queue(p.clone(), json);
        }
        assert!(saver.flush_until(None));
        assert_eq!(saver.outcome(), Some(Ok(())));
        assert_eq!(load_from(&p, empty()).next_id, 5);
    }

    /// #1739: a list handed over can be waited for on another thread, until it (or a newer one)
    /// is on the disk; a write that failed says so.
    #[test]
    fn a_list_handed_over_can_be_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        let saver = Saver::new();
        let json = encode(&p, 7, &[], &layout, &Settings::default(), &[]).unwrap();
        saver.queue(p.clone(), json);
        let written = saver.last_queued();
        std::thread::spawn(move || written.wait())
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(
            load_from(&p, empty()).next_id,
            7,
            "on the disk once waited for"
        );
        fn refused(_: &Path, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::other("disk full"))
        }
        let failing = Saver::writing("failing saver", refused);
        failing.queue(p.clone(), b"{}".to_vec());
        let e = failing.last_queued().wait().unwrap_err();
        assert!(e.contains("disk full"), "{e}");
    }

    /// #513: handing a file to a saver never waits for the disk (Windows held every write on C:
    /// for 8 s while it made a shadow copy, and the window with them when it wrote itself); it
    /// is written once the disk lets go, the newest handed over.
    #[test]
    fn a_saver_hands_over_at_once_while_the_disk_holds_its_writes() {
        use std::sync::{Condvar, Mutex};
        static HELD: (Mutex<bool>, Condvar) = (Mutex::new(true), Condvar::new());
        fn held_write(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
            let (held, cv) = &HELD;
            let mut held = held.lock().unwrap();
            while *held {
                held = cv.wait(held).unwrap();
            }
            crate::rss::write(p, bytes)
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("rss.json");
        let saver = Saver::writing("test saver", held_write);
        let start = std::time::Instant::now();
        for n in 0..50u8 {
            saver.queue(p.clone(), vec![b'0' + n % 10]);
        }
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(
            !p.exists() && saver.outcome().is_none(),
            "the disk holds it"
        );
        // The session's end waits for it only until its deadline.
        let waited = std::time::Instant::now();
        assert!(!saver.flush_until(Some(waited + Duration::from_millis(100))));
        assert!(waited.elapsed() < Duration::from_secs(5));
        *HELD.0.lock().unwrap() = false;
        HELD.1.notify_all();
        assert!(saver.flush_until(Some(std::time::Instant::now() + Duration::from_secs(30))));
        assert_eq!(saver.outcome(), Some(Ok(())));
        assert_eq!(std::fs::read(&p).unwrap(), b"9");
    }

    #[test]
    fn a_damaged_list_falls_back_to_the_previous_generation() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        save_to(&p, 7, &[], &layout, &Settings::default(), &[]).unwrap();
        save_to(&p, 9, &[], &layout, &Settings::default(), &[]).unwrap();
        assert_eq!(load_from(&p, empty()).next_id, 9);
        std::fs::write(&p, b"{ not json").unwrap();
        let back = load_from(&p, empty());
        assert_eq!(
            back.next_id, 7,
            "the backup holds the generation before the last save"
        );
        let kept = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt-"));
        assert!(kept, "damaged file kept aside");
    }

    /// #69: a playlist of thousands, one download each: the list is encoded (on the window's
    /// thread, at most once a second) and read back quickly. Measured, printed with
    /// `--nocapture`; the bound is loose for debug builds. The bound is on the processor time
    /// the encoding used, the work it costs the window's thread: the clock also counts the time
    /// a busy computer kept the thread waiting for a processor (0.12 s of work took 5.3 s by the
    /// clock beside 512 busy threads and other tests).
    #[test]
    fn a_list_of_thousands_saves_and_loads_quickly() {
        #[cfg(unix)]
        use crate::unix::thread_cpu_time;
        #[cfg(windows)]
        use crate::win32::thread_cpu_time;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        let items: Vec<Item> = (1..=6000u64)
            .map(|id| {
                let url =
                    url::Url::parse(&format!("https://www.youtube.com/watch?v=v{id:010}")).unwrap();
                let dest = dir
                    .path()
                    .join("A long playlist")
                    .join(format!("Video number {id} of a long playlist.mp4"));
                let mut i = Item::new(id, url, dest, crate::model::Category::Video);
                i.note("Added from a playlist (yt-dlp)");
                i.video = Some(crate::model::VideoSpec {
                    selector: "bv*[height<=1080]+ba/b[height<=1080]".into(),
                    subs: Default::default(),
                    external_subs: Vec::new(),
                    parts: Vec::new(),
                    named: false,
                    chapter_files: Vec::new(),
                    duration: None,
                    part: None,
                    container: Default::default(),
                });
                i
            })
            .collect();
        let t = std::time::Instant::now();
        let work = thread_cpu_time();
        let json = encode(&p, 6001, &items, &layout, &Settings::default(), &[]).unwrap();
        let encoded = t.elapsed();
        let encoding_work = thread_cpu_time() - work;
        write(&p, &json).unwrap();
        let written = t.elapsed() - encoded;
        let t = std::time::Instant::now();
        assert!(parse_bytes(&json).is_some());
        let parsed = t.elapsed();
        let t = std::time::Instant::now();
        let _ = std::fs::read(&p).unwrap();
        let first_read = t.elapsed();
        let t = std::time::Instant::now();
        let back = load_from(&p, empty());
        let loaded = t.elapsed();
        println!("first read of the new file (an antivirus may scan it): {first_read:?}");
        assert_eq!(back.items.len(), 6000);
        println!(
            "6000 downloads: {} KB, encoded in {encoded:?} ({encoding_work:?} of processor time), written in {written:?}; parsed in {parsed:?}, loaded (parse and checks) in {loaded:?}",
            json.len() / 1024
        );
        assert!(
            encoding_work < Duration::from_secs(3),
            "{encoding_work:?} of processor time ({encoded:?} by the clock)"
        );
    }

    fn save_n(p: &Path, n: u64) {
        let layout = crate::list::ListState::default().layout();
        save_to(p, n, &[], &layout, &Settings::default(), &[]).unwrap();
    }

    /// A normal download (1) and a private window's (2), each with the browser's cookies.
    fn normal_and_private(dir: &Path) -> Vec<Item> {
        [(1, false), (2, true)]
            .into_iter()
            .map(|(id, private)| {
                let url = url::Url::parse(&format!("https://files.example.com/f{id}.zip")).unwrap();
                let mut i = Item::new(
                    id,
                    url,
                    dir.join(format!("f{id}.zip")),
                    crate::model::Category::Compressed,
                );
                i.context.private = private;
                i.private_window = private;
                i.context.cookies = Some(format!("sid=secret{id}"));
                i
            })
            .collect()
    }

    fn saved_ids(p: &Path) -> Vec<u64> {
        load_from(p, empty()).items.iter().map(|i| i.id).collect()
    }

    /// #1581: kept by default; unticked, a private window's downloads aren't written.
    #[test]
    fn a_private_windows_downloads_are_saved_by_default_and_not_when_unticked() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        let items = normal_and_private(dir.path());
        let settings = Settings::default();
        assert!(settings.keep_private_downloads, "on by default");
        save_to(&p, 3, &items, &layout, &settings, &[]).unwrap();
        assert_eq!(saved_ids(&p), [1, 2]);
        // A list from before the option, or from before #1581 (its default saved), reads with
        // it on.
        for old in [
            serde_json::json!({}),
            serde_json::json!({"keep_private_downloads": false}),
        ] {
            let old: Settings = serde_json::from_value(old).unwrap();
            assert!(old.keep_private_downloads);
        }
        let unticked = Settings {
            keep_private_downloads: false,
            ..Settings::default()
        };
        save_to(&p, 3, &items, &layout, &unticked, &[]).unwrap();
        assert_eq!(saved_ids(&p), [1]);
        assert!(
            !load_from(&p, empty()).settings.keep_private_downloads,
            "kept unticked"
        );
    }

    #[test]
    fn with_the_option_on_a_private_windows_downloads_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        let items = normal_and_private(dir.path());
        let settings = Settings {
            keep_private_downloads: true,
            ..Settings::default()
        };
        save_to(&p, 3, &items, &layout, &settings, &[]).unwrap();
        let loaded = load_from(&p, empty());
        assert!(loaded.settings.keep_private_downloads, "the option is kept");
        assert_eq!(
            loaded.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            [1, 2]
        );
        // The private-window mark is saved, for private rows only; the context is not.
        assert!(loaded.items[1].private_window && !loaded.items[1].context.private);
        assert!(!loaded.items[0].private_window);
        let json_check = std::fs::read_to_string(&p).unwrap();
        assert_eq!(json_check.matches("\"private_window\"").count(), 1);
        // Their cookies stay in memory, as every download's do.
        let json = std::fs::read_to_string(&p).unwrap();
        assert!(!json.contains("secret"), "{json}");
        assert!(loaded.items.iter().all(|i| i.context.cookies.is_none()));
        // Turning the option off later keeps the rows already saved (read back, none is
        // marked private) ...
        let off = Settings {
            keep_private_downloads: false,
            ..Settings::default()
        };
        save_to(&p, 3, &loaded.items, &layout, &off, &[]).unwrap();
        assert_eq!(saved_ids(&p), [1, 2]);
        // ... while a private row still in memory goes from the next save.
        save_to(&p, 3, &items, &layout, &off, &[]).unwrap();
        assert_eq!(saved_ids(&p), [1]);
    }

    /// Pretend `.1.bak` was written `age` ago.
    fn age_generation(p: &Path, age: Duration) {
        let f = std::fs::File::options()
            .write(true)
            .open(generation_path(p, 1))
            .unwrap();
        f.set_modified(std::time::SystemTime::now() - age).unwrap();
    }

    #[test]
    fn older_generations_rotate_at_most_every_ten_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        save_n(&p, 1);
        save_n(&p, 2); // .1 = list 1
        save_n(&p, 3); // too soon: .1 stays list 1
        assert_eq!(parse(&generation_path(&p, 1)).unwrap().next_id, 1);
        age_generation(&p, Duration::from_secs(11 * 60));
        save_n(&p, 4); // .1 = list 3, .2 = list 1
        assert_eq!(parse(&generation_path(&p, 1)).unwrap().next_id, 3);
        assert_eq!(parse(&generation_path(&p, 2)).unwrap().next_id, 1);
        assert_eq!(parse(&backup_path(&p)).unwrap().next_id, 3);
    }

    #[test]
    fn saving_backs_up_the_last_written_list_without_reading_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        save_n(&p, 1);
        save_n(&p, 2);
        std::fs::write(&p, b"{ not a list").unwrap();
        save_n(&p, 3);
        assert_eq!(parse(&backup_path(&p)).unwrap().next_id, 2);
    }

    /// Whether the list changed since `.1.bak` was written is told from what this process wrote
    /// there, not by reading it again; after a start, before it has written one, by reading it.
    #[test]
    fn the_older_backup_is_compared_without_reading_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let (g1, g2) = (generation_path(&p, 1), generation_path(&p, 2));
        save_n(&p, 1);
        save_n(&p, 2); // .1 = list 1
        // What is in `.1.bak` now reads as the list as it is: it isn't read, so it is rotated.
        std::fs::copy(&p, &g1).unwrap();
        age_generation(&p, Duration::from_secs(11 * 60));
        save_n(&p, 3);
        assert_eq!(parse(&g2).map(|l| l.next_id), Some(2), "rotated");
        assert_eq!(parse(&g1).unwrap().next_id, 2);
        // After a start, nothing written to it yet: read, the same list, so not rotated.
        forget(&p);
        std::fs::remove_file(&g2).unwrap();
        std::fs::copy(&p, &g1).unwrap();
        age_generation(&p, Duration::from_secs(11 * 60));
        save_n(&p, 4);
        assert!(!g2.exists(), "not rotated");
    }

    /// A list loaded from its own file is remembered; one loaded from a generation is not.
    #[test]
    fn only_a_list_loaded_from_its_own_file_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        save_n(&p, 1);
        forget(&p);
        load_from(&p, empty());
        assert_eq!(remembered(&p), Some(std::fs::read(&p).unwrap()));

        std::fs::copy(&p, generation_path(&p, 1)).unwrap();
        std::fs::write(&p, b"damaged").unwrap();
        forget(&p);
        assert_eq!(load_from(&p, empty()).next_id, 1);
        assert_eq!(remembered(&p), None);
    }

    #[test]
    fn loading_falls_back_through_the_generations() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        save_n(&p, 1);
        save_n(&p, 2);
        std::fs::write(&p, b"broken").unwrap();
        std::fs::write(backup_path(&p), b"broken too").unwrap();
        assert_eq!(load_from(&p, empty()).next_id, 1, "from .1.bak");
    }

    /// #208: 0.2.x's File types, never edited, gain today's types (DMG, DEB...); an edited list
    /// is kept as it is.
    #[test]
    fn an_untouched_file_types_list_gains_todays_types() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let old = "3GP 7Z AAC ACE AIF APK ARJ ASF AVI BIN BZ2 EXE GZ GZIP IMG ISO LZH M4A M4V MKV MOV MP3 MP4 MPA MPE MPEG MPG MSI MSU OGG OGV PDF PLJ PPS PPT QT R0* R1* RA RAR RM RMVB SEA SIT SITX TAR TIF TIFF WAV WMA WMV Z ZIP";
        let list = |types: &str| {
            serde_json::json!({ "next_id": 1, "items": [], "settings": { "auto_types": types } })
                .to_string()
        };
        std::fs::write(&p, list(old)).unwrap();
        let s = load_from(&p, empty()).settings;
        assert_eq!(s.auto_types, mdm_ipc::capture::DEFAULT_AUTO_TYPES);
        assert!(
            mdm_ipc::capture::type_listed(&s.auto_types, "MDM-0.3.0.dmg")
                && mdm_ipc::capture::type_listed(&s.auto_types, "mdm_0.3.0_amd64.deb")
        );
        let edited = format!("{old} NZB");
        std::fs::write(&p, list(&edited)).unwrap();
        assert_eq!(load_from(&p, empty()).settings.auto_types, edited);
    }

    /// An update keeps the category folders it never made (the user may have deleted them);
    /// only a first start, with no list yet, prepares them.
    #[test]
    fn an_existing_list_counts_as_past_the_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        assert!(!load_from(&p, empty()).settings.category_folders_initialized);
        for list in [
            serde_json::json!({ "next_id": 1, "items": [], "settings": { "language": "de" } }),
            serde_json::json!({ "next_id": 1, "items": [] }),
        ] {
            std::fs::write(&p, list.to_string()).unwrap();
            assert!(load_from(&p, empty()).settings.category_folders_initialized);
        }
        let list = serde_json::json!({
            "next_id": 1, "items": [], "settings": { "category_folders_initialized": false },
        });
        std::fs::write(&p, list.to_string()).unwrap();
        assert!(!load_from(&p, empty()).settings.category_folders_initialized);
    }

    /// A list that doesn't read, with no generation that does, is still an earlier start's: it
    /// is kept aside and the empty list that replaces it makes no category folders.
    #[test]
    fn a_damaged_list_counts_as_past_the_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        std::fs::write(&p, b"{ not a list").unwrap();
        let loaded = load_from(&p, empty());
        assert!(loaded.items.is_empty());
        assert!(loaded.settings.category_folders_initialized);
        assert!(!p.exists(), "the damaged list is kept aside");
        // No list, only a generation that doesn't read: not a first start either.
        let other = tempfile::tempdir().unwrap();
        let q = other.path().join("downloads.json");
        std::fs::write(backup_path(&q), b"{ not a list either").unwrap();
        assert!(load_from(&q, empty()).settings.category_folders_initialized);
    }

    /// Loading the list reads nothing in the downloads' folders (their resume states are read
    /// beside the window, `App::read_resume_states`): each row comes as saved, a state on the
    /// disk notwithstanding.
    #[test]
    fn loading_the_list_leaves_the_downloads_folders_alone() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let dest = dir.path().join("master.mp4");
        let url = "http://files.test/a/master.mp4";
        let row = |id: u64, url: &str| {
            serde_json::json!({
                "id": id, "url": url, "file_name": "master.mp4", "dest": dest, "size": 100,
                "downloaded": 0, "status": "Queued", "category": "Video", "description": "",
                "last_try": null, "error": null, "resumable": null,
            })
        };
        let list = serde_json::json!({
            "next_id": 3, "version": 2,
            "items": [row(1, url), row(2, "http://files.test/b/master.mp4")],
        });
        std::fs::write(&p, list.to_string()).unwrap();
        let (a, b): (url::Url, url::Url) = (url.parse().unwrap(), url.parse().unwrap());
        ResumeState::new(a, b, dest.clone(), 777, Default::default())
            .write(&state_path(&dest))
            .unwrap();
        let loaded = load_from(&p, empty());
        assert_eq!(loaded.items[0].size, Some(100));
        assert_eq!(loaded.items[1].size, Some(100));
    }

    #[test]
    fn old_lists_get_four_files_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let old = r#"{"next_id":3,"items":[],"queues":[{"name":"Main download queue",
            "files_at_once":1,"items":[],"sync":false}]}"#;
        std::fs::write(&p, old).unwrap();
        assert_eq!(load_from(&p, empty()).queues[0].files_at_once, 4);
        // Written as version 2, a 1 chosen in the Scheduler stays.
        let mut q = Queue::new("Main download queue", false);
        q.files_at_once = 1;
        let layout = crate::list::ListState::default().layout();
        save_to(&p, 3, &[], &layout, &Settings::default(), &[q]).unwrap();
        assert_eq!(load_from(&p, empty()).queues[0].files_at_once, 1);
    }

    #[test]
    fn an_unreadable_list_is_never_saved_over() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the file should be: it exists, but reading it fails.
        let p = dir.path().join("downloads.json");
        std::fs::create_dir(&p).unwrap();
        let _ = load_from(&p, empty());
        let layout = crate::list::ListState::default().layout();
        assert!(save_to(&p, 5, &[], &layout, &Settings::default(), &[]).is_err());
        assert!(p.is_dir());
    }

    #[test]
    fn a_damaged_file_never_replaces_a_good_backup() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let layout = crate::list::ListState::default().layout();
        save_to(&p, 3, &[], &layout, &Settings::default(), &[]).unwrap();
        save_to(&p, 4, &[], &layout, &Settings::default(), &[]).unwrap();
        std::fs::write(&p, b"garbage").unwrap();
        // As after a restart: nothing remembered, so the file is read, and refused.
        forget(&p);
        save_to(&p, 5, &[], &layout, &Settings::default(), &[]).unwrap();
        assert_eq!(parse(&backup_path(&p)).unwrap().next_id, 3);
    }

    /// #2116: a download interrupted by crash/force-close reloads Stopped with its last saved
    /// active_ms unchanged, no live session, and no time added while MDM was closed.
    #[test]
    fn crashed_downloading_item_reloads_stopped_with_same_active_ms() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let mut item = Item::new(
            1,
            "https://files.example.com/big.iso".parse().unwrap(),
            dir.path().join("big.iso"),
            crate::model::Category::General,
        );
        item.status = Status::Downloading;
        item.active_ms = Some(12_345);
        let layout = crate::list::ListState::default().layout();
        save_to(&p, 2, &[item], &layout, &Settings::default(), &[]).unwrap();
        let raw = std::fs::read_to_string(&p).unwrap();
        assert!(!raw.contains("active_at"), "Instant is never persisted");
        let loaded = load_from(&p, empty());
        assert_eq!(loaded.items.len(), 1);
        assert_eq!(loaded.items[0].status, Status::Stopped);
        assert!(loaded.items[0].live.is_none());
        assert_eq!(loaded.items[0].active_ms(), Some(12_345));
    }

    // ---- A list that doesn't read, and its sign-ins ----

    use crate::secrets::{Memory, Vault, with_vault};
    use std::sync::Arc;

    fn vault_on(mem: &Arc<Memory>) -> Arc<Vault> {
        Arc::new(Vault::new(
            Box::new(mem.clone()),
            "MDM-test-unit",
            "cafe0001",
            true,
            false,
        ))
    }

    fn kept(mem: &Memory) -> usize {
        mem.entries.lock().unwrap().len()
    }

    /// Settings with three saved sign-ins: a proxy's, a debrid account's, a site's.
    fn with_sign_ins() -> Settings {
        Settings {
            proxy_host: "10.0.0.1".into(),
            proxy_port: "3128".into(),
            proxy_pass: "proxy-s3cret".into(),
            debrid_accounts: vec![crate::settings::DebridAccount {
                id: 1,
                user: "me".into(),
                secret: r#"{"kind":"token","token":"rd-s3cret"}"#.into(),
                ..Default::default()
            }],
            site_logins: vec![("example.com".into(), "me".into(), "site-s3cret".into())],
            ..Default::default()
        }
    }

    /// `rounds` saves of `settings`, each a change, ten minutes apart: the generations rotate.
    fn saves(p: &Path, v: &Arc<Vault>, settings: &Settings, rounds: std::ops::Range<u64>) {
        let layout = crate::list::ListState::default().layout();
        for next_id in rounds {
            if generation_path(p, 1).exists() {
                age_generation(p, Duration::from_secs(11 * 60));
            }
            save_to(p, next_id, &[], &layout, settings, &[]).unwrap();
            v.run_once();
        }
    }

    /// A day of use: the list at `p` and its three generations, each naming the sign-ins.
    fn a_days_saves(p: &Path, mem: &Arc<Memory>) -> [PathBuf; 4] {
        let v = vault_on(mem);
        with_vault(&v, || saves(p, &v, &with_sign_ins(), 40..46));
        assert_eq!(kept(mem), 3);
        let files = [
            p.to_owned(),
            backup_path(p),
            generation_path(p, 1),
            generation_path(p, 2),
        ];
        for f in &files {
            assert!(parse(f).is_some(), "{}", f.display());
        }
        files
    }

    /// `f` with a setting's value this build doesn't know (a newer MDM's, a hand edit): its bytes.
    fn made_unreadable(f: &Path) -> Vec<u8> {
        let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap();
        v["settings"]["view"] = "ViewThisBuildDoesntKnow".into();
        let bytes = serde_json::to_vec_pretty(&v).unwrap();
        std::fs::write(f, &bytes).unwrap();
        assert!(parse(f).is_none(), "one unknown value: it doesn't parse");
        bytes
    }

    fn corrupt_copies(dir: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|f| f.to_string_lossy().contains(".corrupt-"))
            .collect();
        found.sort();
        found
    }

    /// A list that doesn't read is put aside with every generation that doesn't either, and the
    /// sign-ins they refer to stay in the keychain, at this start and the ones after it: mended
    /// and put back, the list finds them. The first save of the empty list removed all three,
    /// and the saves after it wrote over the generations.
    #[test]
    fn a_list_that_doesnt_read_keeps_its_sign_ins_and_its_copies() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let mem = Arc::new(Memory::default());
        let originals = a_days_saves(&p, &mem).map(|f| made_unreadable(&f));

        for start in 0..3 {
            let v = vault_on(&mem);
            with_vault(&v, || {
                let loaded = load_from(&p, empty());
                assert!(loaded.settings.proxy_pass.is_empty(), "starts empty");
                saves(&p, &v, &loaded.settings, 1 + start * 10..5 + start * 10);
            });
            assert_eq!(kept(&mem), 3, "start {start} removed a sign-in");
        }
        let aside = corrupt_copies(dir.path());
        assert_eq!(aside.len(), 4, "{aside:?}");
        for original in &originals {
            assert!(
                aside.iter().any(|f| std::fs::read(f).unwrap() == *original),
                "a copy of the list was written over"
            );
        }

        // What this build couldn't read taken out of it, and put back.
        let list = aside.iter().find(|f| !f.to_string_lossy().contains(".gen"));
        let mut mended: serde_json::Value =
            serde_json::from_slice(&std::fs::read(list.unwrap()).unwrap()).unwrap();
        mended["settings"].as_object_mut().unwrap().remove("view");
        std::fs::write(&p, serde_json::to_vec(&mended).unwrap()).unwrap();
        with_vault(&vault_on(&mem), || {
            let s = load_from(&p, empty()).settings;
            assert_eq!(s.proxy_pass, "proxy-s3cret");
            assert_eq!(s.site_logins[0].2, "site-s3cret");
            assert!(s.debrid_accounts[0].secret.contains("rd-s3cret"));
        });

        // The copies put aside deleted: the next save that names none takes them.
        for f in &aside {
            std::fs::remove_file(f).unwrap();
        }
        let v = vault_on(&mem);
        with_vault(&v, || saves(&p, &v, &Settings::default(), 50..51));
        assert_eq!(kept(&mem), 0);
    }

    /// A sign-in taken out of the settings leaves the keychain at the next save, as before: the
    /// ordinary generations that still name it don't hold it there.
    #[test]
    fn a_removed_sign_in_still_goes_at_the_next_save() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let mem = Arc::new(Memory::default());
        a_days_saves(&p, &mem);
        let v = vault_on(&mem);
        with_vault(&v, || {
            let mut s = load_from(&p, empty()).settings;
            s.site_logins.clear();
            saves(&p, &v, &s, 50..51);
        });
        assert_eq!(kept(&mem), 2);
    }

    /// A list another program holds open (Windows then refuses to rename it) is copied aside: its
    /// sign-ins stay all the same.
    #[cfg(windows)]
    #[test]
    fn a_damaged_list_held_open_is_copied_aside() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let mem = Arc::new(Memory::default());
        let files = a_days_saves(&p, &mem);
        let original = made_unreadable(&p);
        for f in &files[1..] {
            std::fs::remove_file(f).unwrap();
        }
        // Read and written by others meanwhile, but neither renamed nor deleted.
        let held = std::fs::File::options()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&p)
            .unwrap();
        assert!(std::fs::rename(&p, dir.path().join("moved")).is_err());
        let v = vault_on(&mem);
        with_vault(&v, || {
            let loaded = load_from(&p, empty());
            drop(held);
            saves(&p, &v, &loaded.settings, 1..3);
        });
        let aside = corrupt_copies(dir.path());
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert_eq!(std::fs::read(&aside[0]).unwrap(), original);
        assert_eq!(kept(&mem), 3);
    }

    /// The copy put aside is read for its sign-ins whatever is wrong with it: bytes that aren't
    /// text, an end cut off after them, a script's UTF-16.
    #[test]
    fn a_damaged_copys_sign_ins_are_found() {
        type Damage = fn(Vec<u8>) -> Vec<u8>;
        let damages: [(&str, Damage); 3] = [
            ("bytes that aren't text", |mut b| {
                b.splice(1..1, [0xff, 0x00, 0xc3, 0x28]);
                b
            }),
            ("its end cut off", |mut b| {
                b.truncate(b.len() - 3);
                b
            }),
            ("UTF-16", |b| {
                let text = String::from_utf8(b).unwrap();
                let units = std::iter::once(0xfeff).chain(text.encode_utf16());
                units.flat_map(u16::to_le_bytes).collect()
            }),
        ];
        for (what, damage) in damages {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("downloads.json");
            let mem = Arc::new(Memory::default());
            for f in a_days_saves(&p, &mem) {
                let bytes = damage(std::fs::read(&f).unwrap());
                std::fs::write(&f, bytes).unwrap();
                assert!(parse(&f).is_none(), "{what}");
            }
            let v = vault_on(&mem);
            with_vault(&v, || {
                let loaded = load_from(&p, empty());
                saves(&p, &v, &loaded.settings, 1..3);
            });
            assert_eq!(kept(&mem), 3, "{what}");
        }
    }
}
