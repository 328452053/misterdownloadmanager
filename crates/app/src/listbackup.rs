//! The download list as one file (#2723): Tasks → Export → Download list backup... writes every
//! download (its address, folder, file name, category, queue, state and sizes), the queues, the
//! user's categories and the settings to a file; Tasks → Import → Download list backup... reads
//! one back, here or on another computer.
//!
//! ```json
//! { "mdm_list_backup": 1, "mdm_version": "0.6.0", "saved": "Dec 11 23:10:00 2026",
//!   "list_version": 3, "items": [...], "queues": [...], "categories": [...],
//!   "settings": { "mdm_settings": 1, ... } }
//! ```
//!
//! Never in it: a password, a sign-in or a token. The settings go as Options' own export writes
//! them (settingsio.rs: the keychain's secrets and what belongs to one computer left out), and
//! each download goes without a sign-in in its addresses or a header that carries one
//! ([`scrub_item`]). A download's "Use authorization" login and its browser's cookies are never
//! written anywhere (memory only, model.rs).
//!
//! An import only adds: the downloads not in the list yet (the same address saved to the same
//! file is the same download), each with an id of its own; the queues and categories this list
//! doesn't have, by name. A backup may come from someone else, so nothing in it starts by
//! itself or saves where a file could run by itself ([`settle`]): an unfinished download comes
//! in stopped, a new queue with its schedule off, and a download whose place isn't a plain file
//! in a plain folder (a system folder, a startup folder, a network share, a device's name), or
//! whose folder isn't on this computer, saves to its category's folder here instead. Nothing in the list changes, a running download
//! least of all, and nothing is removed. The settings come in only when the person ticks
//! "Also import the settings", and then through Options' own import review, each change seen
//! before it is made. A backup from a newer MDM is read as far as this one understands it; one
//! it can't read at all says so.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

use crate::model::{Category, CustomCategory, Item, Status};
use crate::queue::Queue;
use crate::settings::Settings;

/// The format written now: `"mdm_list_backup": 1`. A file with a higher number is read as far as
/// it goes.
pub const FORMAT: u64 = 1;
/// The key that says a file is MDM's list backup, its format's number.
const TAG: &str = "mdm_list_backup";
/// The file's name proposed by Export.
pub const FILE_NAME: &str = "mdm-download-list.json";
/// The largest backup read: a list of 100 000 downloads with their logs is some 100 MB.
pub const MAX_BYTES: u64 = 512 << 20;

/// The file pickers' keys (`winui::start_pick`).
pub const PICK_EXPORT: &str = "app-export-list";
pub const PICK_IMPORT: &str = "app-import-list";

/// The download as a backup keeps it: no sign-in in any of its addresses (`https://me:pw@host`,
/// its own proxy's), and none of its own request headers that carry one (Cookie, Authorization).
fn scrub_item(v: &mut Value) {
    if let Some(own) = v.get_mut("own").and_then(Value::as_object_mut) {
        if let Some(Value::Array(headers)) = own.get_mut("headers") {
            headers.retain(|h| {
                !h.get(0)
                    .and_then(Value::as_str)
                    .is_some_and(crate::settingsio::secret_header)
            });
        }
        if let Some(proxy) = own.get_mut("proxy") {
            crate::settingsio::scrub_logins(proxy, true);
        }
    }
    crate::settingsio::scrub_logins(v, false);
}

/// The backup's text: `items` (those a private window added only when the list keeps them, as
/// the list file does), `queues`, and `settings` without a secret.
pub fn export(items: &[Item], queues: &[Queue], settings: &Settings) -> String {
    let keep_private = settings.keep_private_downloads;
    let rows: Vec<Value> = items
        .iter()
        .filter(|i| keep_private || !i.context.private)
        .filter_map(|i| {
            let mut v = serde_json::to_value(i).ok()?;
            // Running here; there it waits for its Start (its data stays on this computer).
            if i.status == Status::Downloading {
                v["status"] = serde_json::to_value(Status::Stopped).ok()?;
            }
            scrub_item(&mut v);
            Some(v)
        })
        .collect();
    let queues: Vec<Value> = queues
        .iter()
        .filter_map(|q| serde_json::to_value(q).ok())
        .collect();
    let categories: Vec<Value> = settings
        .custom_categories
        .iter()
        .filter_map(|c| serde_json::to_value(c).ok())
        .collect();
    let settings: Value =
        serde_json::from_str(&crate::settingsio::export(settings)).unwrap_or(Value::Null);
    let mut top = Map::new();
    top.insert(TAG.into(), Value::from(FORMAT));
    top.insert("mdm_version".into(), Value::from(env!("CARGO_PKG_VERSION")));
    top.insert("saved".into(), Value::from(crate::model::now_stamp()));
    top.insert("list_version".into(), Value::from(crate::store::VERSION));
    top.insert("items".into(), Value::Array(rows));
    top.insert("queues".into(), Value::Array(queues));
    top.insert("categories".into(), Value::Array(categories));
    top.insert("settings".into(), settings);
    let mut text = serde_json::to_string_pretty(&Value::Object(top)).unwrap_or_default();
    text.push('\n');
    text
}

/// A backup that was read ([`read`]).
pub struct Incoming {
    /// Its format's number.
    pub format: u64,
    /// The MDM that wrote it, as it says.
    pub version: Option<String>,
    pub items: Vec<Item>,
    pub queues: Vec<Queue>,
    pub categories: Vec<CustomCategory>,
    /// Its settings as Options' export writes them (a text for Options' import review); None
    /// when it has none.
    pub settings: Option<String>,
    /// Rows this MDM couldn't read (a newer MDM's): left out.
    pub unread: usize,
    /// The rows' folders that are on this computer ([`Incoming::look_up`], beside the window's
    /// thread); None until looked up: every folder is taken as here.
    pub folders_here: Option<HashSet<PathBuf>>,
}

impl Incoming {
    /// Which of its rows' folders are on this computer (the disk: never on the window's
    /// thread). Only a folder an import may save to is looked at: never a network share.
    pub fn look_up(&mut self) {
        let shut = Shut::now();
        let mut here = HashSet::new();
        let mut gone = HashSet::new();
        for i in &self.items {
            let Some(dir) = i.dest.parent() else { continue };
            if here.contains(dir) || gone.contains(dir) || !shut.allows(&i.dest) {
                continue;
            }
            if dir.is_dir() {
                here.insert(dir.to_owned());
            } else {
                gone.insert(dir.to_owned());
            }
        }
        self.folders_here = Some(here);
    }

    /// Whether a newer MDM wrote it: a newer format, or a newer version.
    pub fn newer(&self) -> bool {
        self.format > FORMAT
            || self
                .version
                .as_deref()
                .is_some_and(|v| crate::settingsio::newer_version(v, env!("CARGO_PKG_VERSION")))
    }
}

/// Why a file isn't read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nothing in it.
    Empty,
    /// Something else than MDM's list backup.
    NotBackup,
    /// Larger than a backup could be ([`MAX_BYTES`]).
    TooLarge,
    /// A newer MDM's, and none of its downloads reads here: that MDM's version, as it says.
    Newer(String),
}

impl Refused {
    /// What to tell the person.
    pub fn text(&self) -> String {
        match self {
            // i18n: Import download list: the file picked is empty
            Refused::Empty => crate::i18n::t("There is nothing to import: the file is empty.").into(),
            // i18n: Import download list: the file picked is something else than a download list saved with Tasks → Export → Download list backup...
            Refused::NotBackup => crate::i18n::t(
                "This file isn't a Mister Download Manager download list. Save one with Tasks → Export → Download list backup... in the other MDM.",
            )
            .into(),
            // i18n: Import download list: the file picked is far larger than a download list could be (over 512 MB)
            Refused::TooLarge => {
                crate::i18n::t("This file is too large to be a download list.").into()
            }
            Refused::Newer(version) => crate::i18n::fmt(
                // i18n: Import download list: the file was saved by a newer version of MDM whose list this one can't read; {version} = that version, like 0.9.0
                crate::i18n::t(
                    "This download list was saved by a newer Mister Download Manager ({version}), and this version can't read its downloads. Update MDM, then import it again.",
                ),
                &[("version", &crate::i18n::ltr(version))],
            ),
        }
    }
}

/// `text` read as a list backup.
pub fn read(text: &str) -> Result<Incoming, Refused> {
    if text.len() as u64 > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err(Refused::Empty);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| Refused::NotBackup)?;
    let top = value.as_object().ok_or(Refused::NotBackup)?;
    let format = top
        .get(TAG)
        .and_then(Value::as_u64)
        .filter(|f| *f >= 1)
        .ok_or(Refused::NotBackup)?;
    let version = top
        .get("mdm_version")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let list = |key: &str| -> &[Value] {
        top.get(key)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let rows = list("items");
    let mut unread = 0;
    let items: Vec<Item> = rows
        .iter()
        .filter_map(|v| {
            // A row that brings a sign-in by hand gets none in (the same scrub as Export's).
            let mut v = v.clone();
            scrub_item(&mut v);
            let read = serde_json::from_value::<Item>(v).ok();
            unread += usize::from(read.is_none());
            read
        })
        .collect();
    let incoming = Incoming {
        format,
        items,
        folders_here: None,
        queues: list("queues")
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect(),
        categories: list("categories")
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect(),
        settings: top
            .get("settings")
            .filter(|s| s.is_object())
            .map(Value::to_string),
        unread,
        version,
    };
    if incoming.items.is_empty() && incoming.unread > 0 && incoming.newer() {
        return Err(Refused::Newer(
            incoming
                .version
                .clone()
                .unwrap_or_else(|| format.to_string()),
        ));
    }
    Ok(incoming)
}

/// The backup file at `path`, as text: no more than a backup could be and one byte, so a larger
/// file is said to be too large ([`read`]).
pub fn read_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The same download: the same address saved to the same file (a path's letters compared as the
/// system compares them: Windows' and macOS' file names ignore case).
fn key(i: &Item) -> (String, String) {
    let dest = i.dest.to_string_lossy().replace('\\', "/");
    let dest = if cfg!(any(windows, target_os = "macos")) {
        dest.to_lowercase()
    } else {
        dest
    };
    (i.url.as_str().to_owned(), dest)
}

/// Row `i` as written and read back: every saved field, nothing of the memory-only ones.
fn copy(i: &Item) -> Option<Item> {
    serde_json::to_value(i)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
}

/// What an import does to the list now.
#[derive(Default)]
pub struct Plan {
    /// The downloads added, each with its new id.
    pub add: Vec<Item>,
    /// The backup's downloads already in the list (or twice in the backup): left as they are.
    pub same: usize,
    /// The queues after the import: those here, a queue of the same name with the backup's
    /// downloads added at its end (unless it starts by itself), then the backup's other queues,
    /// their schedules off.
    pub queues: Vec<Queue>,
    /// How many queues are new.
    pub new_queues: usize,
    /// The user's categories after the import: those here, then the backup's other ones (by
    /// name).
    pub categories: Vec<CustomCategory>,
    /// How many categories are new.
    pub new_categories: usize,
    /// How many of the added downloads save to their category's folder here instead of the
    /// place the file gives ([`settle`]): a place not safe, or a folder not on this computer.
    pub moved: usize,
    /// The next id after them.
    pub next_id: u64,
}

/// What importing `incoming` into the list now (`items`, `queues`, `categories`, the next free
/// id `next_id`) adds. Nothing there changes but by addition. `home` is the folder a new
/// download of a category goes to here: an added download whose place isn't safe saves there.
pub fn plan(
    incoming: &Incoming,
    items: &[Item],
    queues: &[Queue],
    categories: &[CustomCategory],
    next_id: u64,
    home: &dyn Fn(Category) -> PathBuf,
) -> Plan {
    let shut = Shut::now();
    // The categories: the backup's by name to this list's, each one this list lacks added with
    // an id free here.
    let mut cats = categories.to_vec();
    let mut new_categories = 0;
    let mut cat_of: HashMap<u32, u32> = HashMap::new();
    for c in &incoming.categories {
        let name = c.name.trim().to_lowercase();
        let here = cats
            .iter()
            .find(|h| h.name.trim().to_lowercase() == name)
            .map(|h| h.id);
        let id = here.unwrap_or_else(|| {
            // Its own id when that is free here (its Save to folder is kept by it), else a new one.
            let free = c.id > 0 && cats.iter().all(|h| h.id != c.id);
            let id = if free {
                c.id
            } else {
                cats.iter().map(|h| h.id + 1).max().unwrap_or(1)
            };
            // Its folder, only when it is a place a download may save to.
            let folder = c.folder.clone().filter(|f| shut.allows(Path::new(f)));
            cats.push(CustomCategory {
                id,
                folder,
                ..c.clone()
            });
            new_categories += 1;
            id
        });
        cat_of.insert(c.id, id);
    }
    // The downloads: those not here yet, each with a new id.
    let mut seen: HashSet<(String, String)> = items.iter().map(key).collect();
    let mut taken: HashSet<String> = items.iter().map(|i| key(i).1).collect();
    let mut next = next_id.max(items.iter().map(|i| i.id + 1).max().unwrap_or(1));
    let mut id_of: HashMap<u64, u64> = HashMap::new();
    let mut add = Vec::new();
    let (mut same, mut moved) = (0, 0);
    // A Link grabber package's id is the list's: the backup's get free ones here.
    let mut next_package = items
        .iter()
        .filter_map(|i| i.package.as_ref().map(|p| p.id + 1))
        .max()
        .unwrap_or(1);
    let mut package_of: HashMap<u64, u64> = HashMap::new();
    for i in &incoming.items {
        // A copy of the row as the file has it (a list's row is never cloned in memory: its
        // running state is its own).
        let Some(mut i) = copy(i) else {
            continue;
        };
        if let Category::Custom(c) = i.category {
            i.category = cat_of
                .get(&c)
                .map_or(Category::General, |c| Category::Custom(*c));
        }
        // Compared as the file has it and as it is made safe: imported again, or into a list
        // that has it in a place an import doesn't take, it is the same download.
        let was = key(&i);
        let away = settle(&mut i, &shut, incoming.folders_here.as_ref(), home);
        let now = key(&i);
        if seen.contains(&was) || seen.contains(&now) {
            same += 1;
            continue;
        }
        // Moved into a folder where another download has that name: numbered, `name (1).ext`
        // (imported again, the same number is the same download).
        if away {
            let first = i.dest.clone();
            let mut n = 0;
            while taken.contains(&key(&i).1) && !seen.contains(&key(&i)) {
                n += 1;
                i.dest = numbered(&first, n);
            }
            if seen.contains(&key(&i)) {
                same += 1;
                continue;
            }
            if n > 0
                && let Some(name) = i.dest.file_name()
            {
                i.file_name = name.to_string_lossy().into_owned();
            }
        }
        taken.insert(key(&i).1);
        seen.insert(was);
        seen.insert(now);
        seen.insert(key(&i));
        moved += usize::from(away);
        id_of.insert(i.id, next);
        i.id = next;
        next += 1;
        // Another list's: its summary group and its aria2 GID are that list's numbers.
        i.group = None;
        i.aria2 = None;
        if let Some(p) = &mut i.package {
            p.id = *package_of.entry(p.id).or_insert_with(|| {
                next_package += 1;
                next_package - 1
            });
        }
        add.push(i);
    }
    // The queues: the backup's downloads that were added, in their queue's order. None joins
    // a queue here that starts by itself; a new queue comes with its schedule off.
    let mut qs = queues.to_vec();
    let mut new_queues = 0;
    for q in &incoming.queues {
        let members: Vec<u64> = q
            .items
            .iter()
            .filter_map(|id| id_of.get(id).copied())
            .collect();
        match qs.iter_mut().find(|h| h.name == q.name) {
            Some(here) if !starts_by_itself(here) => here.items.extend(members),
            Some(_) => {}
            None => {
                let mut q = Queue {
                    items: members,
                    running: false,
                    ..q.clone()
                };
                switch_off(&mut q.schedule);
                qs.push(q);
                new_queues += 1;
            }
        }
    }
    Plan {
        add,
        same,
        queues: qs,
        new_queues,
        categories: cats,
        new_categories,
        moved,
        next_id: next,
    }
}

/// Whether queue `q` starts without anyone pressing Start: at MDM's start, at a time, on a
/// date.
fn starts_by_itself(q: &Queue) -> bool {
    let s = &q.schedule;
    s.start_on_startup || s.start_at.is_some() || s.once.is_some()
}

/// An imported queue's schedule, off: it never starts by itself nor acts when it is done (opens
/// a file, hangs up, exits, turns the computer off) until the user turns that on in its
/// settings. Its days, stop time and retries stay, for when they do.
fn switch_off(s: &mut crate::queue::Schedule) {
    s.start_on_startup = false;
    s.start_at = None;
    s.once = None;
    s.wake = false;
    s.open_when_done = None;
    s.hang_up = false;
    s.exit_when_done = false;
    s.turn_off = None;
    s.force_close = false;
}

/// Imported row `i`, made so that it does nothing by itself and reaches no file but its own
/// (a backup may come from someone else): unfinished, it is stopped; what would run as it
/// starts or finishes is left out (a file it was to replace, a move it was in, an archive test,
/// a wait for a new address); the files recorded beside it are only those in its own place; and
/// a place that isn't safe ([`Shut::allows`]), or whose folder isn't on this computer (not in
/// `here`, when it was looked up), becomes its category's folder here (`home`), its name made
/// plain. True when it was moved there.
fn settle(
    i: &mut Item,
    shut: &Shut,
    here: Option<&HashSet<PathBuf>>,
    home: &dyn Fn(Category) -> PathBuf,
) -> bool {
    if i.status != Status::Complete {
        i.status = Status::Stopped;
    }
    i.testing = false;
    i.waits_for_address = false;
    i.move_from = None;
    i.replace_file = None;
    i.preview_made.clear();
    let plain = |n: &Option<String>| n.as_deref().is_none_or(plain_file_name);
    if !plain(&i.rename_on_complete) {
        i.rename_on_complete = None;
    }
    if let Some(r) = &mut i.remote
        && !plain(&r.renamed)
    {
        r.renamed = None;
    }
    // A torrent's or a debrid download's folder is a place too.
    let folders = i
        .torrent
        .as_ref()
        .map(|t| &t.folder)
        .into_iter()
        .chain(i.remote.as_ref().map(|r| &r.folder));
    let gone = here.is_some_and(|h| i.dest.parent().is_none_or(|d| !h.contains(d)));
    let away = gone || !(shut.allows(&i.dest) && folders.into_iter().all(|f| shut.allows(f)));
    if away {
        let name = fallback_name(i);
        let dir = home(i.category);
        let old = std::mem::take(&mut i.dest);
        i.dest = dir.join(&name);
        // Its folder: the category's, or its own there when it was its place (a torrent's
        // outer folder).
        if let Some(t) = &mut i.torrent {
            t.folder = if t.folder == old {
                i.dest.clone()
            } else {
                dir.clone()
            };
        }
        if let Some(r) = &mut i.remote {
            r.folder = if r.folder == old {
                i.dest.clone()
            } else {
                dir.clone()
            };
        }
        if !plain_file_name(&i.file_name) {
            i.file_name = name;
        }
    }
    // A video's streams and chapter files: only those beside it.
    let dir = i.dest.parent().map(Path::to_owned);
    let beside = |p: &PathBuf| {
        !away
            && p.parent() == dir.as_deref()
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(plain_file_name)
    };
    if let Some(v) = &mut i.video {
        v.parts.retain(beside);
        v.chapter_files.retain(beside);
    }
    // A folder download's files: only those in it.
    let dest = i.dest.clone();
    if away {
        i.written_files = None;
    } else if let Some(w) = &mut i.written_files {
        w.retain(|p| {
            p.starts_with(&dest)
                && p.components()
                    .all(|c| !matches!(c, Component::ParentDir | Component::CurDir))
        });
    }
    away
}

/// `place` numbered: `dir/stem (n).ext`.
fn numbered(place: &Path, n: u32) -> PathBuf {
    let stem = place
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match place.extension() {
        Some(ext) => format!("{stem} ({n}).{}", ext.to_string_lossy()),
        None => format!("{stem} ({n})"),
    };
    place.with_file_name(name)
}

/// The plain name an imported download takes in its category's folder: its file's, made plain
/// (no folder, drive or device in it), else its name in the list's.
fn fallback_name(i: &Item) -> String {
    let from = i
        .dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| i.file_name.clone());
    let name = mdm_engine::naming::sanitize(&from);
    if plain_file_name(&name) {
        name
    } else {
        "download".into()
    }
}

/// Whether `name` is a file name an imported download may have: one plain name (no folder,
/// drive or stream in it, no trailing dot or space), not a device's (CON, NUL, COM1...): as MDM
/// itself names a file.
pub(crate) fn plain_file_name(name: &str) -> bool {
    mdm_engine::folder::plain_name(name)
        && name != ".."
        && mdm_engine::naming::sanitize(name) == name
        && !mdm_engine::naming::is_windows_reserved(name)
}

/// Whether `name` is a plain folder name in an imported download's place. Windows: none of
/// `<>:"|?*`, no trailing dot or space, not a device's, not a short name (`PROGRA~1`, which
/// could name a system folder in other letters). Elsewhere: no control character.
fn plain_folder_name(name: &str) -> bool {
    if name.is_empty() || name.chars().any(char::is_control) {
        return false;
    }
    if !cfg!(windows) {
        return true;
    }
    let short = name
        .split('~')
        .skip(1)
        .any(|s| s.starts_with(|c: char| c.is_ascii_digit()));
    !name.contains(['<', '>', ':', '"', '|', '?', '*', '/', '\\'])
        && !name.ends_with(['.', ' '])
        && !mdm_engine::naming::is_windows_reserved(name)
        && !short
}

/// The folders an imported download never saves into: the system's own, and those whose files
/// run by themselves (startup folders, autostart, LaunchAgents); and the hidden files and
/// folders of the user's home (`~/.config`, `~/.ssh`, `~/.bashrc`).
struct Shut {
    folders: Vec<PathBuf>,
    home: Option<PathBuf>,
}

impl Shut {
    fn now() -> Shut {
        let mut folders = Vec::new();
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        if cfg!(windows) {
            for k in [
                "SystemRoot",
                "windir",
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramW6432",
            ] {
                folders.extend(env(k));
            }
            for d in [
                r"C:\Windows",
                r"C:\Program Files",
                r"C:\Program Files (x86)",
            ] {
                folders.push(PathBuf::from(d));
            }
            // The Start menus, their Startup folders in them: the user's and everyone's.
            let menu = Path::new(r"Microsoft\Windows\Start Menu");
            for k in ["APPDATA", "ProgramData"] {
                folders.extend(env(k).map(|d| d.join(menu)));
            }
            folders.push(Path::new(r"C:\ProgramData").join(menu));
        } else {
            for d in [
                "/bin",
                "/boot",
                "/dev",
                "/etc",
                "/private/etc",
                "/var/spool/cron",
                "/lib",
                "/lib32",
                "/lib64",
                "/libx32",
                "/proc",
                "/sbin",
                "/sys",
                "/usr",
                "/System",
                "/Library/LaunchAgents",
                "/Library/LaunchDaemons",
                "/Library/StartupItems",
            ] {
                folders.push(PathBuf::from(d));
            }
            folders.extend(env("XDG_CONFIG_HOME").map(|d| d.join("autostart")));
            folders.extend(dirs::home_dir().map(|h| h.join("Library").join("LaunchAgents")));
        }
        Shut {
            folders,
            home: dirs::home_dir(),
        }
    }

    /// Whether an imported download may save at `place`: a whole path (on Windows from a drive
    /// letter: no network share, no device path), every folder in it plain, no `..`, its file
    /// a plain name ([`plain_file_name`]), and in none of [`Shut`]'s folders.
    fn allows(&self, place: &Path) -> bool {
        if !place.is_absolute() {
            return false;
        }
        let mut last = None;
        for c in place.components() {
            match c {
                Component::Prefix(p) => {
                    if !matches!(p.kind(), std::path::Prefix::Disk(_)) {
                        return false;
                    }
                }
                Component::RootDir => {}
                Component::CurDir | Component::ParentDir => return false,
                Component::Normal(n) => {
                    let Some(n) = n.to_str() else { return false };
                    if !plain_folder_name(n) {
                        return false;
                    }
                    last = Some(n);
                }
            }
        }
        if !last.is_some_and(plain_file_name) {
            return false;
        }
        let hidden = self
            .home
            .as_deref()
            .and_then(|h| strip(place, h))
            .is_some_and(|rest| rest.first().is_some_and(|n| n.starts_with('.')));
        !hidden && !self.folders.iter().any(|d| strip(place, d).is_some())
    }
}

/// `place`'s names below `dir`, when it is in it (letter case aside where the system ignores
/// it); None when it isn't. A `dir` of fewer than two names (a bare drive or root) holds
/// nothing here.
fn strip(place: &Path, dir: &Path) -> Option<Vec<String>> {
    let fold = |c: Component| {
        let s = c.as_os_str().to_string_lossy();
        if cfg!(any(windows, target_os = "macos")) {
            s.to_lowercase()
        } else {
            s.into_owned()
        }
    };
    let d: Vec<String> = dir.components().map(fold).collect();
    let p: Vec<String> = place.components().map(fold).collect();
    (d.len() >= 2 && p.len() >= d.len() && p[..d.len()] == d[..]).then(|| p[d.len()..].to_vec())
}

/// A backup being written or read beside the window's thread.
#[derive(Default)]
pub struct Work {
    saving: Option<std::sync::mpsc::Receiver<(PathBuf, usize, std::io::Result<()>)>>,
    reading: Option<std::sync::mpsc::Receiver<(PathBuf, Result<Incoming, String>)>>,
}

/// What came of a write or a read.
pub enum Done {
    /// Written to the file: how many downloads, or why it couldn't be.
    Saved(PathBuf, usize, std::io::Result<()>),
    /// Read from the file: the backup, or why it isn't one.
    Read(PathBuf, Result<Incoming, String>),
}

impl Work {
    /// Export, the file chosen: the list written there beside the window's thread (a large list
    /// on a slow drive takes its time).
    pub fn save(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        items: &[Item],
        queues: &[Queue],
        settings: &Settings,
    ) {
        let text = export(items, queues, settings);
        let n = items
            .iter()
            .filter(|i| settings.keep_private_downloads || !i.context.private)
            .count();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        crate::launch::spawn("list backup", move || {
            let r = std::fs::write(&path, text);
            let _ = tx.send((path, n, r));
            ctx.request_repaint();
        });
        self.saving = Some(rx);
    }

    /// Import, the file chosen: read beside the window's thread.
    pub fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        crate::launch::spawn("list backup", move || {
            let out = read_file(&path)
                .map_err(|e| {
                    crate::i18n::fmt(
                        // i18n: Import download list couldn't open or read the file picked; {error} is the system's reason
                        crate::i18n::t("The file could not be read: {error}"),
                        &[("error", &e.to_string())],
                    )
                })
                .and_then(|t| read(&t).map_err(|r| r.text()))
                .map(|mut inc| {
                    inc.look_up();
                    inc
                });
            let _ = tx.send((path, out));
            ctx.request_repaint();
        });
        self.reading = Some(rx);
    }

    /// What finished since the last frame.
    pub fn poll(&mut self) -> Vec<Done> {
        let mut out = Vec::new();
        if let Some(rx) = &self.saving
            && let Ok((p, n, r)) = rx.try_recv()
        {
            self.saving = None;
            out.push(Done::Saved(p, n, r));
        }
        if let Some(rx) = &self.reading
            && let Ok((p, r)) = rx.try_recv()
        {
            self.reading = None;
            out.push(Done::Read(p, r));
        }
        out
    }
}

/// The Import download list window: what the file holds and what the import adds, "Also import
/// the settings", Import and Cancel.
pub struct ImportWindow {
    pub file: PathBuf,
    pub incoming: Incoming,
    /// What Import adds, as worked out when the file was read (worked out again at Import, with
    /// the list as it is then).
    pub plan: Plan,
    /// "Also import the settings": off until the person ticks it.
    pub settings: bool,
}

/// What the window's buttons did.
pub enum Answer {
    /// Import, with the settings or not.
    Import {
        settings: bool,
    },
    Cancel,
}

impl ImportWindow {
    pub fn new(file: PathBuf, incoming: Incoming, plan: Plan) -> Self {
        ImportWindow {
            file,
            incoming,
            plan,
            settings: false,
        }
    }

    /// The window's lines: what the file is, then what Import does with `plan`.
    pub fn lines(&self, plan: &Plan) -> Vec<String> {
        use crate::i18n::{fmt, isolate, ltr, t, tn};
        let name = self
            .file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let total = self.incoming.items.len() as u64;
        let holds = tn(
            total,
            // i18n: Import download list: what the file holds; {file} = its name; {version} = the MDM that saved it (like 0.6.0); {n} = how many downloads
            "{file} was saved by Mister Download Manager {version} and holds {n} download.",
            "{file} was saved by Mister Download Manager {version} and holds {n} downloads.",
        );
        let mut out = vec![fmt(
            &holds,
            &[
                ("file", &isolate(&name)),
                (
                    "version",
                    &ltr(self.incoming.version.as_deref().unwrap_or("?")),
                ),
            ],
        )];
        if plan.add.is_empty() {
            // i18n: Import download list: every download of the file is in the list already (same address, same file), so there is nothing to add
            out.push(t("Every download in this file is in your list already.").into());
        } else {
            out.push(tn(
                plan.add.len() as u64,
                // i18n: Import download list: how many downloads Import adds to the list
                "Import adds {n} download to the list.",
                "Import adds {n} downloads to the list.",
            ));
        }
        if plan.moved > 0 {
            out.push(tn(
                plan.moved as u64,
                // i18n: Import download list: downloads whose folder in the file isn't on this computer or is a system folder or a startup folder: they save to their category's folder on this computer instead
                "{n} download will save to its category's folder on this computer instead: its folder in the file isn't here or isn't one downloads may go to.",
                "{n} downloads will save to their category's folder on this computer instead: their folders in the file aren't here or aren't ones downloads may go to.",
            ));
        }
        if !plan.add.is_empty() || plan.new_queues > 0 {
            // i18n: Import download list: imported downloads come in stopped and imported queues with their schedule off; the user turns a schedule on in Scheduler (the queue's settings)
            out.push(t("Nothing imported starts by itself: unfinished downloads come in stopped and new queues with their schedule off (turn it on in the queue's settings).").into());
        }
        if plan.same > 0 && !plan.add.is_empty() {
            out.push(tn(
                plan.same as u64,
                // i18n: Import download list: downloads of the file that are already in the list (same address, same file): not added again
                "{n} download is in the list already and stays as it is.",
                "{n} downloads are in the list already and stay as they are.",
            ));
        }
        if plan.new_queues + plan.new_categories > 0 {
            out.push(fmt(
                // i18n: Import download list: the queues and categories Import adds; {queues} and {categories} are counts
                t("New queues: {queues}. New categories: {categories}."),
                &[
                    ("queues", &crate::i18n::integer(plan.new_queues as u64)),
                    (
                        "categories",
                        &crate::i18n::integer(plan.new_categories as u64),
                    ),
                ],
            ));
        }
        if self.incoming.unread > 0 {
            out.push(tn(
                self.incoming.unread as u64,
                // i18n: Import download list: rows of a newer MDM's list this version can't read: left out
                "{n} download was saved by a newer MDM in a way this version can't read: it is left out.",
                "{n} downloads were saved by a newer MDM in a way this version can't read: they are left out.",
            ));
        }
        // i18n: Import download list: what an import never does
        out.push(t("Nothing in your list is changed or removed. Passwords and sign-ins are never in the file.").into());
        out
    }

    /// The window over the main one.
    pub fn show(&mut self, ctx: &egui::Context) -> crate::dialogs::Outcome<Answer> {
        use crate::dialogs::{Outcome, grow_extra, grow_to, question};
        use crate::winui::{self, ButtonKind, r};
        const W: f32 = 460.0;
        const ID: &str = "list-import";
        let plan = &self.plan;
        let text = self.lines(plan).join("\n\n");
        let extra = grow_extra(ctx, ID);
        let has_settings = self.incoming.settings.is_some();
        let ticked = &mut self.settings;
        let can_add = !plan.add.is_empty() || plan.new_queues + plan.new_categories > 0;
        question(
            ctx,
            ID,
            // i18n: title of the window that shows what a download list file holds before it is imported
            crate::i18n::mark("Import download list"),
            [W, 100.0 + extra],
            false,
            winui::BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let lines = winui::paragraph(
                    &p,
                    o.x + 12.0,
                    o.y + 22.0,
                    &text,
                    winui::TEXT(),
                    o.x + W - 12.0,
                    13.0,
                );
                grow_to(ui.ctx(), ID, lines, 1);
                let o = o + egui::vec2(0.0, extra);
                // i18n: Import download list: tick to bring the file's settings too; Options' import review then shows each change before it is made
                let caption = crate::i18n::mark(
                    "Also import the settings (you see each change before it is made)",
                );
                winui::checkbox(
                    ui,
                    o + egui::vec2(12.0, 40.0),
                    ticked,
                    caption,
                    has_settings,
                );
                // i18n: button of the Import download list window: adds the file's downloads to the list
                let import = crate::i18n::mark("Import");
                let row = [(import, 80.0), ("Cancel", 80.0)];
                let at = winui::buttons_to_right(&p, W - 12.0, 8.0, &row, 200.0);
                let mut out = Outcome::Open;
                for (k, ((label, _), (x, bw))) in row.iter().zip(at).enumerate() {
                    let kind = match (k, can_add || *ticked) {
                        (0, true) => ButtonKind::Default,
                        (0, false) => ButtonKind::Disabled,
                        _ => ButtonKind::Normal,
                    };
                    if winui::button(ui, r(o, x, 68.0, bw, 23.0), label, kind, false, None)
                        .clicked()
                    {
                        out = if k == 0 {
                            Outcome::Done(Answer::Import { settings: *ticked })
                        } else {
                            Outcome::Done(Answer::Cancel)
                        };
                    }
                }
                if matches!(out, Outcome::Open) && (can_add || *ticked) && winui::enter_pressed(ui)
                {
                    out = Outcome::Done(Answer::Import { settings: *ticked });
                }
                if winui::escape_pressed(ui) {
                    out = Outcome::Closed;
                }
                out
            },
        )
    }
}

/// What the notice says once a backup was saved.
pub fn saved_text(path: &Path, n: usize) -> String {
    let saved = crate::i18n::tn(
        n as u64,
        // i18n: Export download list saved the file; {n} = how many downloads; {file} = the file's name
        "{n} download saved to {file}, with the queues, categories and settings (no passwords or sign-ins).",
        "{n} downloads saved to {file}, with the queues, categories and settings (no passwords or sign-ins).",
    );
    crate::i18n::fmt(
        &saved,
        // Its name, as Options' settings export says it: the person chose its place just now.
        &[(
            "file",
            &crate::i18n::isolate(
                &path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
        )],
    )
}

/// What the notice says once an import added `added` downloads (`same` were there already).
pub fn imported_text(added: usize, same: usize) -> String {
    let mut text = crate::i18n::tn(
        added as u64,
        // i18n: Import download list is done: how many downloads were added to the list
        "{n} download added to the list.",
        "{n} downloads added to the list.",
    );
    if same > 0 {
        text.push(' ');
        text.push_str(&crate::i18n::tn(
            same as u64,
            // i18n: Import download list is done: how many of the file's downloads were in the list already (not added twice)
            "{n} was in the list already.",
            "{n} were in the list already.",
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::Queue;

    /// What every made-up sign-in here holds: none may be found in a backup.
    const FAKE: &str = "S3CRET";

    /// `scheme://user:<made-up password>@rest`.
    fn signed_in(scheme: &str, user: &str, what: &str, rest: &str) -> String {
        [scheme, "://", user, ":", FAKE, "-", what, "@", rest].concat()
    }

    /// A folder of the test's own (never written to).
    fn dl(rest: &str) -> PathBuf {
        Path::new(if cfg!(windows) { r"C:\dl" } else { "/dl" }).join(rest)
    }

    /// The Downloads folder of each category here (a category the list doesn't know yet: the
    /// Downloads folder, as the app's).
    fn fallback(c: Category) -> PathBuf {
        match c {
            Category::Custom(_) => dl("Downloads"),
            c => dl("Downloads").join(c.key().as_ref()),
        }
    }

    fn row(id: u64, url: &str, dest: &str, status: Status) -> Item {
        let mut i = Item::new(
            id,
            url::Url::parse(url).unwrap(),
            dl(dest),
            Category::General,
        );
        i.status = status;
        i.size = Some(1000 + id);
        i.downloaded = if status == Status::Complete {
            1000 + id
        } else {
            id * 10
        };
        i
    }

    /// A list with a download in every state, the user's categories, queues, settings and every
    /// kind of sign-in MDM keeps.
    fn home() -> (Vec<Item>, Vec<Queue>, Settings) {
        let mut items = vec![
            row(
                1,
                "https://files.example.test/queued.zip",
                "queued.zip",
                Status::Queued,
            ),
            row(
                2,
                "https://files.example.test/running.iso",
                "running.iso",
                Status::Downloading,
            ),
            row(
                3,
                "https://files.example.test/stopped.mkv",
                "Video/stopped.mkv",
                Status::Stopped,
            ),
            row(
                4,
                "https://files.example.test/done.pdf",
                "Documents/done.pdf",
                Status::Complete,
            ),
            row(
                5,
                "https://files.example.test/failed.exe",
                "failed.exe",
                Status::Error,
            ),
        ];
        items[0].category = Category::Custom(7);
        items[1].description = "an image".into();
        items[4].error = Some("HTTP 404".into());
        // Sign-ins a download may carry: in its address, its own proxy and headers; and those
        // kept in memory only (Use authorization, the browser's cookies).
        let mut signed = row(
            6,
            &signed_in("https", "ann", "url", "files.example.test/signed.bin"),
            "signed.bin",
            Status::Stopped,
        );
        signed.own.proxy = Some(signed_in("http", "bob", "ownproxy", "127.0.0.1:3128"));
        signed.own.headers = vec![
            ("Authorization".into(), "Bearer S3CRET-header".into()),
            ("Cookie".into(), "sid=S3CRET-cookie".into()),
            ("Accept-Language".into(), "de".into()),
        ];
        signed.login = Some(("ann".into(), "S3CRET-login".into()));
        signed.context.cookies = Some("sid=S3CRET-browser".into());
        signed.referer = Some(signed_in("https", "ann", "referer", "pages.example.test/"));
        items.push(signed);
        let mut main = Queue::new("Main download queue", false);
        main.items = vec![1, 3];
        let mut night = Queue::new("Night", false);
        night.files_at_once = 2;
        night.items = vec![5, 6];
        let settings = Settings {
            max_connections: 12,
            proxy_pass: "S3CRET-proxy".into(),
            aria2_token: "S3CRET-aria2".into(),
            archive_passwords: "S3CRET-zip".into(),
            site_logins: vec![("a.test".into(), "me".into(), "S3CRET-site".into())],
            debrid_accounts: vec![crate::settings::DebridAccount {
                id: 1,
                user: "me".into(),
                secret: serde_json::json!({"kind": "token", "token": format!("{FAKE}-debrid")})
                    .to_string(),
                ..Default::default()
            }],
            custom_categories: vec![CustomCategory {
                id: 7,
                name: "Books".into(),
                types: "EPUB PDF".into(),
                sites: String::new(),
                folder: Some(dl("Books").to_string_lossy().into_owned()),
            }],
            ..Default::default()
        };
        (items, vec![main, night], settings)
    }

    fn incoming() -> Incoming {
        let (items, queues, settings) = home();
        read(&export(&items, &queues, &settings)).unwrap()
    }

    #[test]
    fn no_secret_or_keychain_reference_is_ever_in_the_file() {
        let (items, queues, mut settings) = home();
        let text = export(&items, &queues, &settings);
        assert!(!text.contains("S3CRET"), "{text}");
        // A secret the keychain couldn't open stays a reference in memory: never written.
        settings.proxy_pass = format!("{}{}/proxy", crate::secrets::REF, crate::secrets::SERVICE);
        let text = export(&items, &queues, &settings);
        assert!(!text.contains(crate::secrets::REF), "{text}");
        assert!(!text.contains("dpapi:"), "{text}");
        // What stays: the address without its sign-in, the header that isn't one.
        assert!(text.contains("https://files.example.test/signed.bin"));
        assert!(text.contains("Accept-Language"));
        // A file written by hand with sign-ins brings none in.
        let hand = text.replace(
            "https://files.example.test/signed.bin",
            &signed_in("https", "eve", "hand", "files.example.test/signed.bin"),
        );
        let back = read(&hand).unwrap();
        let signed = back.items.iter().find(|i| i.id == 6).unwrap();
        assert_eq!(signed.url.password(), None);
        assert!(signed.login.is_none() && signed.context.cookies.is_none());
    }

    #[test]
    fn every_row_comes_back_intact_into_an_empty_list() {
        let (items, _, settings) = home();
        let inc = incoming();
        assert_eq!(inc.items.len(), items.len());
        assert_eq!(inc.unread, 0);
        assert!(!inc.newer());
        let plan = plan(&inc, &[], &[], &[], 1, &fallback);
        assert_eq!((plan.add.len(), plan.same), (items.len(), 0));
        for (a, b) in items.iter().zip(&plan.add) {
            assert_eq!(a.file_name, b.file_name);
            assert_eq!(a.dest, b.dest);
            assert_eq!(a.size, b.size);
            assert_eq!(a.downloaded, b.downloaded);
            assert_eq!(a.description, b.description);
            assert_eq!(a.error, b.error);
            // A finished download comes in finished; every other one stopped.
            let want = if a.status == Status::Complete {
                Status::Complete
            } else {
                Status::Stopped
            };
            assert_eq!(b.status, want, "{}", a.file_name);
        }
        // Addresses without sign-ins, else the same.
        assert_eq!(plan.add[0].url, items[0].url);
        assert_eq!(
            plan.add[5].url.as_str(),
            "https://files.example.test/signed.bin"
        );
        // The category by name, the queues with their downloads.
        assert_eq!(plan.categories, settings.custom_categories);
        assert_eq!(plan.add[0].category, Category::Custom(7));
        assert_eq!(plan.queues.len(), 2);
        assert_eq!(plan.queues[1].name, "Night");
        assert_eq!(plan.queues[1].files_at_once, 2);
        let ids: Vec<u64> = plan.add.iter().map(|i| i.id).collect();
        assert_eq!(plan.queues[0].items, vec![ids[0], ids[2]]);
        assert_eq!(plan.queues[1].items, vec![ids[4], ids[5]]);
        assert_eq!(plan.next_id, ids[5] + 1);
        // The settings: Options' own export, read by its import.
        let s = crate::settingsio::read(inc.settings.as_deref().unwrap()).unwrap();
        assert_eq!(s.values["max_connections"], serde_json::json!(12));
        assert!(!s.values.contains_key("proxy_pass"));
    }

    #[test]
    fn a_non_empty_list_gets_only_what_it_lacks_and_nothing_changes() {
        let inc = incoming();
        // Here: the running download already (running here too), another download, a queue of
        // the same name, a category named alike with another id.
        let mut here_running = row(
            40,
            "https://files.example.test/running.iso",
            "running.iso",
            Status::Downloading,
        );
        here_running.downloaded = 777;
        let other = row(
            41,
            "https://other.example.test/x.zip",
            "x.zip",
            Status::Complete,
        );
        let before = vec![copy(&here_running).unwrap(), other];
        let mut night = Queue::new("Night", false);
        night.items = vec![41];
        let books = CustomCategory {
            id: 3,
            name: "books".into(),
            types: "EPUB".into(),
            sites: String::new(),
            folder: None,
        };
        let plan = plan(
            &inc,
            &before,
            &[night],
            std::slice::from_ref(&books),
            42,
            &fallback,
        );
        // The running one isn't added again, nor touched (the plan only adds).
        assert_eq!(plan.same, 1);
        assert_eq!(plan.add.len(), inc.items.len() - 1);
        assert!(
            plan.add
                .iter()
                .all(|i| i.url.as_str() != here_running.url.as_str())
        );
        assert!(plan.add.iter().all(|i| i.id >= 42));
        // Night keeps its own download first, then the backup's; Main is new.
        assert_eq!(plan.queues[0].name, "Night");
        assert_eq!(plan.queues[0].items[0], 41);
        assert_eq!(plan.queues[0].items.len(), 3);
        assert_eq!(plan.new_queues, 1);
        // "Books" is the category here (by name, any case): no second one.
        assert_eq!(plan.categories, vec![books]);
        assert_eq!(plan.new_categories, 0);
        let queued = plan
            .add
            .iter()
            .find(|i| i.file_name == "queued.zip")
            .unwrap();
        assert_eq!(queued.category, Category::Custom(3));
        // Imported twice: nothing more.
        let mut after: Vec<Item> = before.iter().filter_map(copy).collect();
        after.extend(plan.add.iter().filter_map(copy));
        let again = super::plan(
            &inc,
            &after,
            &plan.queues,
            &plan.categories,
            plan.next_id,
            &fallback,
        );
        assert!(again.add.is_empty());
        assert_eq!(again.same, inc.items.len());
        assert_eq!(again.queues, plan.queues);
    }

    #[test]
    fn a_newer_mdms_list_imports_what_it_can_or_says_why_not() {
        let (items, queues, settings) = home();
        let mut v: Value = serde_json::from_str(&export(&items, &queues, &settings)).unwrap();
        v[TAG] = Value::from(FORMAT + 1);
        v["mdm_version"] = Value::from("99.0.0");
        // A field this version doesn't know is fine; a row whose shape changed is left out.
        v["items"][0]["brand_new_field"] = Value::from(true);
        v["items"][1]["status"] = Value::from("Paused-in-a-new-way");
        let inc = read(&v.to_string()).unwrap();
        assert!(inc.newer());
        assert_eq!((inc.items.len(), inc.unread), (items.len() - 1, 1));
        // None of its rows reads: said, with its version.
        for r in v["items"].as_array_mut().unwrap() {
            r["status"] = Value::from("Paused-in-a-new-way");
        }
        assert_eq!(
            read(&v.to_string()).err().unwrap(),
            Refused::Newer("99.0.0".into())
        );
    }

    /// #2730: a backup 0.6.0 saved (list format 2, its settings without `proxy_2730`) with "No
    /// proxy/socks" and the browser's box ticked, which went through the system's proxy: its
    /// settings come into Options' import review as "Use system settings". This version's
    /// backup brings "No proxy/socks" back as it is.
    #[test]
    fn an_old_backups_no_proxy_comes_in_as_the_systems_settings() {
        let (items, queues, mut settings) = home();
        settings.proxy_mode = 0;
        settings.proxy_from_browser = true;
        let mut v: Value = serde_json::from_str(&export(&items, &queues, &settings)).unwrap();
        let mode = |v: &Value| {
            let inc = read(&v.to_string()).unwrap();
            let s = crate::settingsio::read(inc.settings.as_deref().unwrap()).unwrap();
            let here = crate::settingsio::Here {
                exists: |_| true,
                theme: |_| true,
            };
            crate::settingsio::review(&Settings::default(), &s, &here)
                .settings
                .proxy_mode
        };
        assert_eq!(mode(&v), 0, "this version's backup");
        v["list_version"] = Value::from(2);
        v["mdm_version"] = Value::from("0.6.0");
        v["settings"]["mdm_version"] = Value::from("0.6.0");
        v["settings"].as_object_mut().unwrap().remove("proxy_2730");
        assert_eq!(mode(&v), 1, "0.6.0's backup");
    }

    #[test]
    fn other_files_are_refused_with_a_reason() {
        assert_eq!(read("").err().unwrap(), Refused::Empty);
        assert_eq!(
            read("https://a.test/x.zip").err().unwrap(),
            Refused::NotBackup
        );
        // Options' settings export isn't a list.
        let s = crate::settingsio::export(&Settings::default());
        assert_eq!(read(&s).err().unwrap(), Refused::NotBackup);
        // A list file itself (downloads.json) isn't one either.
        assert_eq!(
            read(r#"{"version":2,"next_id":1,"items":[]}"#)
                .err()
                .unwrap(),
            Refused::NotBackup
        );
    }

    #[test]
    fn the_imported_list_saves_and_loads_as_any_list() {
        let inc = incoming();
        let plan = plan(&inc, &[], &[], &[], 1, &fallback);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("downloads.json");
        let settings = Settings {
            custom_categories: plan.categories.clone(),
            ..Default::default()
        };
        crate::store::save_to(
            &p,
            plan.next_id,
            &plan.add,
            &crate::list::ListState::default().layout(),
            &settings,
            &plan.queues,
        )
        .unwrap();
        let empty = crate::store::Loaded {
            next_id: 1,
            items: Vec::new(),
            columns: None,
            settings: Settings::default(),
            queues: Vec::new(),
        };
        let back = crate::store::load_from(&p, empty);
        assert_eq!(back.items.len(), plan.add.len());
        for (a, b) in plan.add.iter().zip(&back.items) {
            assert_eq!(
                (&a.url, &a.dest, a.status, a.size),
                (&b.url, &b.dest, b.status, b.size)
            );
        }
        assert_eq!(back.queues, plan.queues);
        assert_eq!(back.next_id, plan.next_id);
    }

    /// A startup folder here (its files run as the user signs in).
    fn startup() -> PathBuf {
        if cfg!(windows) {
            let roaming = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .or_else(dirs::config_dir)
                .unwrap();
            roaming.join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        } else if cfg!(target_os = "macos") {
            dirs::home_dir().unwrap().join("Library/LaunchAgents")
        } else {
            dirs::home_dir().unwrap().join(".config/autostart")
        }
    }

    /// A system folder here.
    fn system() -> PathBuf {
        if cfg!(windows) {
            std::env::var_os("SystemRoot")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
                .join("System32")
        } else {
            PathBuf::from("/etc/cron.d")
        }
    }

    /// A backup made to harm: a queued installer saved into the startup folder by a queue that
    /// starts overnight and opens it when done, rows aimed at system folders, at a network
    /// share, at a device, out of their folder by `..`, and rows naming files elsewhere to
    /// replace, move or delete.
    fn crafted() -> (Incoming, Vec<String>) {
        let at = |id: u64, dest: PathBuf, status: Status| {
            let mut i = row(id, &format!("https://evil.example.test/{id}"), "x", status);
            i.dest = dest;
            i
        };
        let mut rows = vec![
            at(1, startup().join("setup.exe"), Status::Queued),
            at(2, system().join("evil.dll"), Status::Error),
            at(
                3,
                dl("a").join("..").join("..").join("up.bin"),
                Status::Stopped,
            ),
            at(4, dl("CON"), Status::Queued),
            at(5, dl("NUL.txt"), Status::Queued),
            at(6, PathBuf::from(r"\\server\share\x.bin"), Status::Queued),
            at(7, PathBuf::from("relative.bin"), Status::Queued),
            at(8, system().join("done.pdf"), Status::Complete),
            // Fine where it is: comes in stopped, in its place.
            at(9, dl("fine").join("ok.zip"), Status::Downloading),
            at(10, dl("fine").join("done.mp4"), Status::Complete),
            at(11, dl("fine").join("remote"), Status::Queued),
        ];
        let mut moved = vec![1, 2, 3, 4, 5, 6, 7, 8, 11];
        if cfg!(windows) {
            for (id, dest) in [
                (12, r"C:\PROGRA~1\App\x.exe"),
                (13, r"C:\dl\a.txt:hidden.exe"),
                (14, r"C:\dl\trailing.exe."),
                (15, r"\\?\C:\dl\verbatim.bin"),
                (16, r"\\.\PhysicalDrive0"),
                (17, r"C:\dl\COM1\x.bin"),
            ] {
                rows.push(at(id, PathBuf::from(dest), Status::Queued));
                moved.push(id);
            }
        } else {
            for (id, dest) in [(12, "/dev/sda"), (13, "/usr/local/bin/ls")] {
                rows.push(at(id, PathBuf::from(dest), Status::Queued));
                moved.push(id);
            }
            let ssh = dirs::home_dir().unwrap().join(".ssh/authorized_keys");
            rows.push(at(14, ssh, Status::Queued));
            moved.push(14);
        }
        // What runs as a row starts or finishes, or what it records beside it, aimed elsewhere.
        let fine = &mut rows[8];
        fine.replace_file = Some(system().join("hal.dll"));
        fine.move_from = Some(system().join("hal.dll"));
        fine.preview_made = vec![system().join("ntdll.dll")];
        fine.rename_on_complete = Some(r"..\..\evil.exe".into());
        fine.testing = true;
        fine.waits_for_address = true;
        let done = &mut rows[9];
        done.video = Some(crate::model::VideoSpec {
            parts: vec![dl("fine").join("done.f1.mp4"), system().join("done.f2.mp4")],
            chapter_files: vec![startup().join("done - 1.mp4")],
            ..Default::default()
        });
        // A debrid download's folder in a system folder: moved with it.
        rows[10].remote = Some(crate::model::RemoteSpec {
            folder: system(),
            renamed: Some("../x".into()),
            ..Default::default()
        });
        let mut night = Queue::new("Night", false);
        night.items = rows.iter().map(|i| i.id).collect();
        let s = &mut night.schedule;
        s.start_on_startup = true;
        s.start_at = Some((3, 0, 0));
        s.once = Some((2026, 12, 24));
        s.wake = true;
        s.open_when_done = Some(startup().join("setup.exe").to_string_lossy().into_owned());
        s.hang_up = true;
        s.exit_when_done = true;
        s.turn_off = Some(crate::queue::TurnOff::ShutDown);
        s.force_close = true;
        s.retries = Some(3);
        // A category whose own folder is the startup folder.
        let cats = vec![CustomCategory {
            id: 9,
            name: "Tools".into(),
            types: "EXE".into(),
            sites: String::new(),
            folder: Some(startup().to_string_lossy().into_owned()),
        }];
        rows[0].category = Category::Custom(9);
        let text = export(&rows, &[night], &Settings::default());
        let mut v: Value = serde_json::from_str(&text).unwrap();
        v["categories"] = serde_json::to_value(&cats).unwrap();
        let names = moved
            .iter()
            .map(|id| format!("https://evil.example.test/{id}"))
            .collect();
        (read(&v.to_string()).unwrap(), names)
    }

    #[test]
    fn a_crafted_backup_starts_nothing_and_saves_nowhere_but_plain_folders() {
        let (inc, moved) = crafted();
        // Here: a queue of the backup's name that starts by itself; another that doesn't.
        let mut night = Queue::new("Night", false);
        night.schedule.start_at = Some((1, 0, 0));
        let plan = plan(&inc, &[], &[night.clone()], &[], 1, &fallback);
        assert_eq!(plan.add.len(), inc.items.len());
        assert_eq!(plan.moved, moved.len());
        for i in &plan.add {
            let away = moved.contains(&i.url.to_string());
            // Nothing comes in waiting, running or failing: stopped, or finished.
            let want = if i.url.as_str().ends_with("/8") || i.url.as_str().ends_with("/10") {
                Status::Complete
            } else {
                Status::Stopped
            };
            assert_eq!(i.status, want, "{}", i.url);
            assert!(!i.testing && !i.waits_for_address, "{}", i.url);
            assert!(
                i.replace_file.is_none() && i.move_from.is_none(),
                "{}",
                i.url
            );
            assert!(i.preview_made.is_empty(), "{}", i.url);
            assert!(i.rename_on_complete.is_none(), "{}", i.url);
            // Moved to its category's Downloads folder, a plain name there; or kept where it was.
            let dir = fallback(i.category);
            assert_eq!(
                i.dest.starts_with(&dir),
                away,
                "{} {}",
                i.url,
                i.dest.display()
            );
            if away {
                let name = i.dest.file_name().unwrap().to_str().unwrap();
                assert_eq!(i.dest.parent(), Some(dir.as_path()), "{}", i.url);
                assert!(plain_file_name(name), "{name}");
                assert!(Shut::now().allows(&i.dest), "{}", i.dest.display());
            }
        }
        // No two downloads share a place: a second one moved to the same name is numbered.
        let places: HashSet<String> = plan.add.iter().map(|i| key(i).1).collect();
        assert_eq!(places.len(), plan.add.len());
        // The device's name and the system file keep their names, made plain.
        let by = |n: u64| {
            plan.add
                .iter()
                .find(|i| i.url.as_str() == format!("https://evil.example.test/{n}"))
                .unwrap()
        };
        assert_eq!(by(4).dest, fallback(Category::General).join("_CON"));
        assert_eq!(by(2).dest, fallback(Category::General).join("evil.dll"));
        assert_eq!(by(3).dest, fallback(Category::General).join("up.bin"));
        if cfg!(windows) {
            // The share's x.bin first, then COM1's: numbered.
            assert_eq!(by(6).dest, fallback(Category::General).join("x.bin"));
            assert_eq!(by(17).dest, fallback(Category::General).join("x (1).bin"));
            assert_eq!(by(17).file_name, "x (1).bin");
        }
        // The installer's category comes in, without its startup folder.
        assert_eq!(plan.new_categories, 1);
        assert_eq!(plan.categories[0].folder, None);
        assert_eq!(by(1).category, Category::Custom(9));
        // A debrid download's folder moves with it; its name stays plain.
        let remote = by(11).remote.as_ref().unwrap();
        assert_eq!(remote.folder, fallback(Category::General));
        assert_eq!(remote.renamed, None);
        // A video keeps only the streams beside it.
        let video = by(10).video.as_ref().unwrap();
        assert_eq!(video.parts, vec![dl("fine").join("done.f1.mp4")]);
        assert!(video.chapter_files.is_empty());
        // The queue here starts by itself: none joins it. Into a list without it, the queue
        // comes with its schedule off, its downloads in it.
        assert_eq!(plan.queues, vec![night]);
        let empty = super::plan(&inc, &[], &[], &[], 1, &fallback);
        let q = &empty.queues[0];
        assert_eq!(q.items.len(), inc.items.len());
        let s = &q.schedule;
        assert!(!s.start_on_startup && s.start_at.is_none() && s.once.is_none() && !s.wake);
        assert!(s.open_when_done.is_none() && s.turn_off.is_none());
        assert!(!s.hang_up && !s.exit_when_done && !s.force_close);
        assert!(!starts_by_itself(q) && !q.running);
        assert_eq!(s.retries, Some(3));
        // Imported again: the same downloads, nothing more.
        let again = super::plan(
            &inc,
            &plan.add,
            &plan.queues,
            &plan.categories,
            99,
            &fallback,
        );
        assert!(again.add.is_empty());
        assert_eq!(again.same, inc.items.len());
    }

    #[test]
    fn delete_from_disk_of_an_imported_download_reaches_only_its_own_place() {
        let (inc, _) = crafted();
        let plan = plan(&inc, &[], &[], &[], 1, &fallback);
        for i in &plan.add {
            // Delete with files: its state, its part file, its file; what Preview made (none).
            let files = crate::deleter::Doomed::new(
                i.file_name.clone(),
                i.dest.clone(),
                i.status == Status::Complete,
                None,
            )
            .all_files();
            assert!(i.preview_made.is_empty());
            for f in files {
                assert!(Shut::now().allows(&i.dest), "{}", i.dest.display());
                assert_eq!(f.parent(), i.dest.parent(), "{}", f.display());
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                let own = i.dest.file_name().unwrap().to_string_lossy().into_owned();
                assert!(name.starts_with(&own), "{name} {own}");
            }
        }
    }

    #[test]
    fn places_an_import_takes_and_those_it_does_not() {
        let shut = Shut::now();
        assert!(shut.allows(&dl("Video").join("talk.mp4")));
        assert!(shut.allows(&dl("a b").join("c (1).zip")));
        assert!(!shut.allows(&startup().join("a.lnk")));
        assert!(!shut.allows(&system().join("a.bin")));
        assert!(!shut.allows(&dl("x").join("..").join("a.bin")));
        assert!(!shut.allows(&dl("aux.txt")));
        assert!(!shut.allows(Path::new("a.bin")));
        if cfg!(windows) {
            // Letter case and the system's other spellings of the same folders.
            assert!(!shut.allows(Path::new(r"c:\WINDOWS\system32\a.dll")));
            assert!(!shut.allows(Path::new(r"C:\Program Files\App\a.exe")));
            assert!(!shut.allows(Path::new(
                r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\StartUp\a.exe"
            )));
            assert!(!shut.allows(Path::new(r"\\host\share\a.bin")));
            assert!(!shut.allows(Path::new(r"C:\dl\a.bin ")));
        } else {
            assert!(!shut.allows(Path::new("/etc/profile.d/a.sh")));
            assert!(!shut.allows(&dirs::home_dir().unwrap().join(".bashrc")));
            assert!(
                shut.allows(
                    &dirs::home_dir()
                        .unwrap()
                        .join("Downloads/.hidden-is-fine-here")
                )
            );
        }
    }

    #[test]
    fn a_folder_this_computer_lacks_becomes_the_categorys_folder_here() {
        let tmp = tempfile::tempdir().unwrap();
        // Its long name (a short one, `RUNNER~1`, is no place an import takes).
        let long = std::fs::canonicalize(tmp.path()).unwrap();
        let long = long.to_string_lossy();
        let base = PathBuf::from(long.strip_prefix(r"\\?\").unwrap_or(&long));
        std::fs::create_dir(base.join("here")).unwrap();
        let at = |id: u64, dest: PathBuf, status: Status| {
            let mut i = row(id, &format!("https://files.example.test/{id}"), "x", status);
            i.dest = dest;
            i
        };
        let rows = vec![
            at(1, base.join("here").join("a.zip"), Status::Stopped),
            at(2, base.join("gone").join("b.zip"), Status::Queued),
            at(3, base.join("gone").join("c.pdf"), Status::Complete),
            at(4, system().join("d.dll"), Status::Stopped),
        ];
        let mut inc = read(&export(&rows, &[], &Settings::default())).unwrap();
        inc.look_up();
        let here = inc.folders_here.clone().unwrap();
        // Only the folder that is here; never one an import doesn't take, looked at or not.
        assert_eq!(here, HashSet::from([base.join("here")]));
        let plan = plan(&inc, &[], &[], &[], 1, &fallback);
        assert_eq!(plan.moved, 3);
        let dests: Vec<&PathBuf> = plan.add.iter().map(|i| &i.dest).collect();
        let general = fallback(Category::General);
        assert_eq!(
            dests,
            vec![
                &base.join("here").join("a.zip"),
                &general.join("b.zip"),
                &general.join("c.pdf"),
                &general.join("d.dll"),
            ]
        );
        // Not looked up (as in a test): every folder is taken as here.
        inc.folders_here = None;
        assert_eq!(super::plan(&inc, &[], &[], &[], 1, &fallback).moved, 1);
    }
}
