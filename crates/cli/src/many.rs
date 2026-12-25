//! Many videos in one command: the addresses in a file (`video-get --from-file`) and a list's
//! (`playlist-get`). Each is said as it ends, one that fails never stops the rest, and the end
//! says how many worked, and which didn't and why.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use mdm_tools::ownfiles::{OwnFile, all_own, found};
use mdm_tools::video::{Progress, State, SubReason};
use serde_json::{Value, json};

use crate::{Reported, emit};

/// Some of what was asked for was saved, not all of it: exit code 3 (1: nothing was).
#[derive(Debug)]
pub(crate) struct Partial;

impl std::fmt::Display for Partial {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("not everything was saved")
    }
}

impl std::error::Error for Partial {}

/// The most of a file of addresses that is read (a line is an address of 2,000 letters at most).
const FILE_MAX: u64 = 64 * 1024 * 1024;

/// The addresses in `file` (`-`: standard input), as [`addresses`] reads them.
pub(crate) fn read_addresses(file: &Path) -> anyhow::Result<Vec<String>> {
    let mut bytes = Vec::new();
    if file == Path::new("-") {
        std::io::stdin()
            .take(FILE_MAX)
            .read_to_end(&mut bytes)
            .context("the addresses on standard input can't be read")?;
    } else {
        std::fs::File::open(file)
            .and_then(|f| f.take(FILE_MAX).read_to_end(&mut bytes))
            .with_context(|| format!("{} can't be read", file.display()))?;
    }
    let found = addresses(&bytes);
    if found.is_empty() {
        anyhow::bail!("no address in {} (one on each line)", file.display());
    }
    Ok(found)
}

/// One address a line; empty lines and those starting with `#` are skipped. UTF-8, or UTF-16
/// with its mark (what Windows PowerShell's `>` writes).
fn addresses(bytes: &[u8]) -> Vec<String> {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| unit(*c))
            .collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// A video of the list, as it is named to the person.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    /// Its place, from 1.
    pub index: u64,
    pub url: String,
    pub title: Option<String>,
}

impl Item {
    fn name(&self) -> String {
        match &self.title {
            Some(t) => format!("{}  {}", shown(&self.url), shown(t)),
            None => shown(&self.url),
        }
    }

    fn json(&self) -> Value {
        json!({ "index": self.index, "url": self.url, "title": self.title })
    }
}

/// A site's text as a terminal may show it: no control characters, which could move its cursor,
/// recolour it or hide what stands before.
pub(crate) fn shown(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    mdm_engine::naming::clean_display_text(&line, 1000)
}

/// `item`, and `why` in brackets.
fn named(item: &Item, why: Option<&str>) -> String {
    let why = why.map_or(String::new(), |w| format!("  ({})", shown(w)));
    format!("{}{why}", item.name())
}

/// How one video of the list ended.
#[derive(Debug)]
pub(crate) enum Ended {
    Saved {
        path: PathBuf,
        side_files: Vec<PathBuf>,
        problems: Vec<mdm_tools::video::SubProblem>,
    },
    /// Saved by an earlier run of the same command, and still there; and what still didn't come
    /// with it, when this run asked for that alone.
    AlreadySaved(PathBuf, Option<String>),
    /// It has none of those asked for; why, when more is known.
    NoSubtitles(Option<String>),
    Failed(String),
    /// Its site refuses requests for now: not asked.
    NotTried,
}

/// How a download of [`Item`] ended, from its job's last word. `subs_only`: of its subtitles.
pub(crate) fn ended(p: Progress, subs_only: bool) -> Ended {
    let failure = p.failure();
    match p.state {
        State::Done(path) => Ended::Saved {
            path,
            side_files: p.side_files,
            problems: p.sub_problems,
        },
        State::Failed(e) if subs_only && e == mdm_tools::video::NO_SUBTITLES => {
            Ended::NoSubtitles(None)
        }
        State::Failed(e) if subs_only && e.contains(mdm_tools::video::NONE_OWN) => {
            let why = p.sub_problems.first().map_or(e, why);
            Ended::NoSubtitles(Some(why))
        }
        other => Ended::Failed(failure.unwrap_or_else(|| format!("{other:?}"))),
    }
}

/// Whether `url`'s site refuses requests for now, after every wait: asking it for the next video
/// would only make that last longer.
pub(crate) fn given_up(url: &str) -> bool {
    mdm_tools::subs::gave_up(&mdm_tools::subs::site_of(url))
}

/// `s`'s why, in words.
pub(crate) fn why(s: &mdm_tools::video::SubProblem) -> String {
    match &s.reason {
        SubReason::TooManyRequests => "the site refused (too many requests)".to_owned(),
        SubReason::Other(w) => w.clone(),
    }
}

/// The languages that didn't come, and why, in words.
pub(crate) fn missing(problems: &[mdm_tools::video::SubProblem]) -> Option<String> {
    let of: Vec<String> = problems
        .iter()
        .filter(|p| !p.beside)
        .map(|p| format!("{} ({}): {}", p.name, p.code, why(p)))
        .collect();
    (!of.is_empty()).then(|| of.join("; "))
}

/// The languages the site refused, as `--json` gives them.
pub(crate) fn problems_json(problems: &[mdm_tools::video::SubProblem]) -> Vec<Value> {
    problems
        .iter()
        .map(|p| json!({ "code": p.code, "name": p.name, "reason": why(p), "beside": p.beside }))
        .collect()
}

/// What became of the list so far.
#[derive(Default)]
pub(crate) struct Tally {
    json: bool,
    /// Subtitles alone are asked for: a language refused is then part of what was asked. Beside
    /// a video it is said, and the video counts as saved.
    subs_only: bool,
    /// How many there are.
    of: usize,
    said: usize,
    saved: usize,
    already: usize,
    without: Vec<(Item, Option<String>)>,
    failed: Vec<(Item, String)>,
    not_tried: Vec<Item>,
    /// Saved without a language the site refused.
    incomplete: Vec<(Item, String)>,
    /// Listed, but private, deleted or for members only: never asked for, and no failure.
    left_out: Vec<Item>,
}

/// The languages of [`Short`] asked for alone, their download ended so: what came is saved now,
/// and else the video is as it was.
pub(crate) fn ended_short(ended: Ended, short: &Short) -> Ended {
    let video = short.files.first().cloned().unwrap_or_default();
    match ended {
        Ended::Saved {
            path,
            side_files,
            problems,
        } => {
            let mut new = std::iter::once(path)
                .chain(side_files)
                .filter(|f| !short.files.contains(f));
            match new.next() {
                Some(path) => Ended::Saved {
                    path,
                    side_files: new.collect(),
                    problems,
                },
                None => Ended::AlreadySaved(video, missing(&problems)),
            }
        }
        Ended::Failed(e) | Ended::NoSubtitles(Some(e)) => {
            Ended::AlreadySaved(video, Some(format!("{}: {e}", short.missing.join(", "))))
        }
        // It has them no more.
        _ => Ended::AlreadySaved(video, None),
    }
}

impl Tally {
    pub(crate) fn new(json: bool, subs_only: bool, of: usize) -> Self {
        Tally {
            json,
            subs_only,
            of,
            ..Default::default()
        }
    }

    pub(crate) fn failures(&self) -> usize {
        self.failed.len()
    }

    pub(crate) fn leave_out(&mut self, item: Item) {
        self.left_out.push(item);
    }

    /// `item` ended: said at once, and kept for the end.
    pub(crate) fn add(&mut self, item: Item, ended: Ended) {
        self.said += 1;
        let at = format!("[{}/{}]", self.said, self.of);
        let (event, more, text) = match &ended {
            Ended::Saved {
                path,
                side_files,
                problems,
            } => (
                "done",
                json!({
                    "path": path,
                    "subtitles": side_files,
                    "subtitle_problems": problems_json(problems),
                }),
                Some(format!("{at} saved {}", path.display())),
            ),
            Ended::AlreadySaved(path, missing) => (
                "skipped",
                json!({ "path": path, "error": missing }),
                Some(format!("{at} already saved: {}", path.display())),
            ),
            Ended::NoSubtitles(why) => (
                "no_subtitles",
                json!({ "error": why }),
                Some(format!(
                    "{at} no subtitles: {}",
                    named(&item, why.as_deref())
                )),
            ),
            Ended::Failed(e) => {
                let name = shown(item.title.as_deref().unwrap_or(&item.url));
                (
                    "failed",
                    json!({ "error": e }),
                    Some(format!("{at} failed: {name} ({})", shown(e))),
                )
            }
            // Named at the end, together.
            Ended::NotTried => ("not_tried", json!({}), None),
        };
        if self.json {
            let mut line = item.json();
            line["event"] = event.into();
            if let (Some(line), Some(more)) = (line.as_object_mut(), more.as_object()) {
                line.extend(more.clone());
            }
            emit(line);
        } else if let Some(text) = text {
            println!("{text}");
        }
        match ended {
            Ended::Saved {
                side_files,
                problems,
                ..
            } => {
                self.saved += 1;
                if !self.json {
                    for f in side_files {
                        println!("{at} saved {}", f.display());
                    }
                }
                if let Some(refused) = missing(&problems) {
                    self.incomplete.push((item, refused));
                }
            }
            Ended::AlreadySaved(_, missing) => {
                self.already += 1;
                if let Some(refused) = missing {
                    self.incomplete.push((item, refused));
                }
            }
            Ended::NoSubtitles(why) => self.without.push((item, why)),
            Ended::Failed(e) => self.failed.push((item, e)),
            Ended::NotTried => self.not_tried.push(item),
        }
    }

    /// The end of the list: how many worked, which didn't and why. An error when not all did:
    /// [`Partial`], or [`Reported`] when none did.
    pub(crate) fn finish(self) -> anyhow::Result<()> {
        let items = |of: &[Item]| of.iter().map(Item::json).collect::<Vec<_>>();
        let whys = |of: &[(Item, String)]| {
            of.iter()
                .map(|(i, why)| {
                    let mut v = i.json();
                    v["error"] = why.as_str().into();
                    v
                })
                .collect::<Vec<_>>()
        };
        if self.json {
            emit(json!({
                "event": "finished",
                "saved": self.saved,
                "skipped": self.already,
                "no_subtitles": self
                    .without
                    .iter()
                    .map(|(i, why)| {
                        let mut v = i.json();
                        v["error"] = why.as_deref().into();
                        v
                    })
                    .collect::<Vec<_>>(),
                "failed": whys(&self.failed),
                "not_tried": items(&self.not_tried),
                "incomplete": whys(&self.incomplete),
                "left_out": items(&self.left_out),
            }));
        } else {
            print!("{}", self.words());
        }
        let incomplete = if self.subs_only {
            self.incomplete.len()
        } else {
            0
        };
        let short = self.without.len() + self.failed.len() + self.not_tried.len() + incomplete;
        match (short, self.saved + self.already) {
            (0, _) => Ok(()),
            (_, 0) => anyhow::bail!(Reported),
            _ => anyhow::bail!(Partial),
        }
    }

    fn words(&self) -> String {
        let mut counts = vec![format!("{} saved", self.saved)];
        for (n, what) in [
            (self.already, "already saved"),
            (self.without.len(), "without subtitles"),
            (self.failed.len(), "failed"),
            (self.not_tried.len(), "not tried"),
        ] {
            if n > 0 {
                counts.push(format!("{n} {what}"));
            }
        }
        let mut out = format!("\n{} of {}\n", counts.join(", "), self.of);
        let mut part = |title: &str, lines: Vec<String>| {
            if !lines.is_empty() {
                out.push_str(&format!("{title}:\n"));
                for l in lines {
                    out.push_str(&format!("  {l}\n"));
                }
            }
        };
        let whys = |of: &[(Item, String)]| of.iter().map(|(i, why)| named(i, Some(why))).collect();
        part(
            "Without subtitles",
            self.without
                .iter()
                .map(|(i, why)| named(i, why.as_deref()))
                .collect(),
        );
        part("Failed", whys(&self.failed));
        let without = "Saved without a language the site refused; run the same command again later";
        part(without, whys(&self.incomplete));
        part(
            "Not tried, as the site refuses more for now; run the same command again later",
            self.not_tried.iter().map(Item::name).collect(),
        );
        part(
            "Left out: private, deleted or for members only",
            self.left_out.iter().map(Item::name).collect(),
        );
        out
    }
}

/// What earlier runs saved, so that the same command started again goes on where it stopped.
/// Two videos can share a title, so the files' names alone can't tell: a file in MDM's data
/// folder does, one JSON object a line, added to as each video starts and ends.
pub(crate) struct Saved {
    file: Option<PathBuf>,
    folder: String,
    /// What is asked of each video (its quality, its subtitles): asked otherwise, it is saved
    /// again.
    want: String,
    pages: HashMap<String, Page>,
    /// By name: the page that had it last.
    names: HashMap<String, String>,
    /// The file's last line was cut short by a stop: the next one starts below it.
    cut: bool,
    /// Held while this run saves into the folder: two lists at once would give two videos of one
    /// title one name.
    _lock: Option<std::fs::File>,
}

/// What [`Saved`] knows of a page.
struct Page {
    /// The name it was given.
    name: String,
    /// Its files, once it was saved whole.
    files: Option<Vec<String>>,
    /// Until then: what there was of it when last noted.
    begun: Vec<OwnFile>,
    /// The languages the site refused: saved without them, and they alone are asked for again.
    missing: Vec<String>,
}

/// A video saved without some of its subtitles.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Short {
    pub name: String,
    pub files: Vec<PathBuf>,
    pub missing: Vec<String>,
}

/// How [`Saved`]'s file is written once the command is stopped: what the video under way has.
type LastNote = Box<dyn Fn() + Send>;
static LAST_NOTE: std::sync::Mutex<Option<LastNote>> = std::sync::Mutex::new(None);

/// The command is ending: the list goes on to no other video.
static STOPPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn stopping() -> bool {
    STOPPING.load(std::sync::atomic::Ordering::Relaxed)
}

/// The command was stopped (Ctrl+C): the video under way is stopped and noted as it is, so that
/// the next run goes on from it.
pub(crate) fn note_last() {
    STOPPING.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut last) = LAST_NOTE.lock()
        && let Some(note) = last.take()
    {
        note();
    }
}

fn set_last_note(note: Option<LastNote>) {
    if let Ok(mut last) = LAST_NOTE.lock() {
        *last = note;
    }
}

/// The file of [`Saved`] in the data folder.
const SAVED_FILE: &str = "video-lists.jsonl";
/// Past this many lines, only the newest half is kept.
const SAVED_LINES: usize = 100_000;

/// A folder's lock files, in the data folder.
const LOCKS: &str = "video-lists";

/// `folder` held by this run ([`Saved`]'s lock) until its file closes, however the run ends. None:
/// this system has no such locks, or the data folder can't be written.
fn lock_folder(locks: &Path, folder: &str) -> anyhow::Result<Option<std::fs::File>> {
    use std::hash::{Hash, Hasher};
    // The same for every run of this build; two builds at once are told apart at worst.
    let mut hash = std::hash::DefaultHasher::new();
    if cfg!(windows) {
        folder.to_lowercase().hash(&mut hash);
    } else {
        folder.hash(&mut hash);
    }
    let path = locks.join(format!("{:016x}.lock", hash.finish()));
    let file = std::fs::create_dir_all(locks).and_then(|()| {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
    });
    let Ok(file) = file else { return Ok(None) };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!(
            "another list is being saved into {folder}: run this one once that has ended, or \
             choose another folder (-o)"
        ),
        Err(std::fs::TryLockError::Error(_)) => Ok(None),
    }
}

/// A line of [`Saved`]'s file.
fn line(
    folder: &str,
    want: &str,
    page: &str,
    name: &str,
    files: Option<&[String]>,
    begun: &[OwnFile],
    missing: &[String],
) -> Value {
    json!({
        "folder": folder, "want": want, "page": page, "name": name, "files": files,
        "begun": begun, "missing": missing,
    })
}

fn append(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?
        .write_all(text.as_bytes())
}

impl Saved {
    /// An error while another list is being saved into `folder`.
    pub(crate) fn open(
        data: Option<PathBuf>,
        folder: &Path,
        want: String,
    ) -> anyhow::Result<Saved> {
        let folder = mdm_tools::workdir::absolute(folder)
            .to_string_lossy()
            .into_owned();
        let lock = match &data {
            Some(d) => lock_folder(&d.join(LOCKS), &folder)?,
            None => None,
        };
        let mut saved = Saved {
            _lock: lock,
            file: data.map(|d| d.join(SAVED_FILE)),
            folder,
            want,
            pages: HashMap::new(),
            names: HashMap::new(),
            cut: false,
        };
        let text = saved
            .file
            .as_deref()
            .and_then(|f| std::fs::read(f).ok())
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        saved.cut = !text.is_empty() && !text.ends_with('\n');
        for line in text.lines() {
            // A line cut short by a stop is no line.
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let said = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
            if said("folder") != saved.folder {
                continue;
            }
            let (page, name) = (said("page"), said("name"));
            saved
                .names
                .insert(name.clone(), format!("{} {page}", said("want")));
            if said("want") == saved.want {
                let files = v["files"].as_array().map(|f| {
                    f.iter()
                        .filter_map(|f| f.as_str().map(str::to_owned))
                        .collect()
                });
                let begun = serde_json::from_value(v["begun"].clone()).unwrap_or_default();
                let missing = serde_json::from_value(v["missing"].clone()).unwrap_or_default();
                let known = Page {
                    name,
                    files,
                    begun,
                    missing,
                };
                saved.pages.insert(page, known);
            }
        }
        let lines = text.lines().count();
        if lines > SAVED_LINES
            && let Some(file) = &saved.file
        {
            let kept: String = text
                .lines()
                .skip(lines - SAVED_LINES / 2)
                .flat_map(|l| [l, "\n"])
                .collect();
            let beside = file.with_extension("new");
            let _ = std::fs::write(&beside, kept).and_then(|()| std::fs::rename(&beside, file));
        }
        Ok(saved)
    }

    /// `page`'s files when an earlier run saved it and every one is still there.
    fn files(&self, page: &str) -> Option<(&Page, Vec<PathBuf>)> {
        let known = self.pages.get(page)?;
        let folder = Path::new(&self.folder);
        let files: Vec<PathBuf> = known
            .files
            .as_ref()?
            .iter()
            .map(|f| folder.join(f))
            .collect();
        (!files.is_empty() && files.iter().all(|p| p.is_file())).then_some((known, files))
    }

    /// `page`'s first file when an earlier run saved it whole and every file is still there.
    pub(crate) fn there(&self, page: &str) -> Option<PathBuf> {
        let (known, mut files) = self.files(page)?;
        known.missing.is_empty().then(|| files.swap_remove(0))
    }

    /// `page` as an earlier run saved it without a language the site refused, every file still
    /// there.
    pub(crate) fn short(&self, page: &str) -> Option<Short> {
        let (known, files) = self.files(page)?;
        (!known.missing.is_empty()).then(|| Short {
            name: known.name.clone(),
            files,
            missing: known.missing.clone(),
        })
    }

    /// The name an earlier run gave `page` and didn't finish: what is there of it is its own,
    /// and is gone on from. None once another video took the name, in a list or not: the files
    /// there are then another's, which this one would write over or take for its own.
    pub(crate) fn begun(&self, page: &str) -> Option<&str> {
        let p = self.pages.get(page)?;
        let owner = self.names.get(&p.name)?;
        (p.files.is_none()
            && *owner == format!("{} {page}", self.want)
            && all_own(&found(Path::new(&self.folder), &p.name), &p.begun))
        .then_some(p.name.as_str())
    }

    /// While `page` is being saved, and once it failed: what it has now (`now`, as its job knows
    /// its own files), noted when a next run couldn't tell it by what was noted before.
    pub(crate) fn note_begun(&mut self, page: &str, now: Vec<OwnFile>) {
        let Some(p) = self.pages.get(page) else {
            return;
        };
        if p.files.is_none() && !all_own(&now, &p.begun) {
            let name = p.name.clone();
            self.write(page, &name, None, now, &[]);
        }
    }

    /// From here until [`Saved::note_ended`], a stop of the command notes what `page` has
    /// (`now`, which stops it) as it ends ([`note_last`]).
    pub(crate) fn watch(
        &self,
        page: &str,
        name: &str,
        now: impl Fn() -> Vec<OwnFile> + Send + 'static,
    ) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let (folder, want) = (self.folder.clone(), self.want.clone());
        let (page, name) = (page.to_owned(), name.to_owned());
        set_last_note(Some(Box::new(move || {
            let line = line(&folder, &want, &page, &name, None, &now(), &[]);
            // Below a line this stop may have cut short.
            let _ = append(&file, &format!("\n{line}\n"));
        })));
    }

    pub(crate) fn note_ended(&self) {
        set_last_note(None);
    }

    /// `page` starts under `name` (all there is of that name is its own), or (`files`) was saved,
    /// without the languages `missing`.
    pub(crate) fn note(
        &mut self,
        page: &str,
        name: &str,
        files: Option<&[PathBuf]>,
        missing: &[String],
    ) {
        let begun = match files {
            Some(_) => Vec::new(),
            None => found(Path::new(&self.folder), name),
        };
        self.write(page, name, files, begun, missing);
    }

    fn write(
        &mut self,
        page: &str,
        name: &str,
        files: Option<&[PathBuf]>,
        begun: Vec<OwnFile>,
        missing: &[String],
    ) {
        let files: Option<Vec<String>> = files.map(|f| {
            f.iter()
                .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
                .collect()
        });
        let line = line(
            &self.folder,
            &self.want,
            page,
            name,
            files.as_deref(),
            &begun,
            missing,
        );
        self.names
            .insert(name.to_owned(), format!("{} {page}", self.want));
        let known = Page {
            name: name.to_owned(),
            files,
            begun,
            missing: missing.to_vec(),
        };
        self.pages.insert(page.to_owned(), known);
        let Some(file) = &self.file else { return };
        let above = if std::mem::take(&mut self.cut) {
            "\n"
        } else {
            ""
        };
        if let Err(e) = append(file, &format!("{above}{line}\n")) {
            eprintln!(
                "what is saved can't be noted for the next run ({}: {e})",
                file.display()
            );
            self.file = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_addresses_is_read_a_line_each() {
        let text = "# talks\r\nhttps://v.example/1\r\n\r\n  https://v.example/2  \n#https://no\n";
        let want = ["https://v.example/1", "https://v.example/2"];
        assert_eq!(addresses(text.as_bytes()), want);
        assert_eq!(addresses(format!("\u{feff}{text}").as_bytes()), want);
        let wide = |mark: [u8; 2], unit: fn(u16) -> [u8; 2]| {
            let mut out = mark.to_vec();
            out.extend(text.encode_utf16().flat_map(unit));
            out
        };
        assert_eq!(addresses(&wide([0xFF, 0xFE], u16::to_le_bytes)), want);
        assert_eq!(addresses(&wide([0xFE, 0xFF], u16::to_be_bytes)), want);
        assert!(addresses(b"").is_empty());
        assert!(addresses(b"\xFF\xFE").is_empty());
    }

    fn item(n: u64) -> Item {
        Item {
            index: n,
            url: format!("https://v.example/{n}"),
            title: None,
        }
    }

    fn done() -> Ended {
        Ended::Saved {
            path: "a.srt".into(),
            side_files: Vec::new(),
            problems: Vec::new(),
        }
    }

    #[test]
    fn the_end_names_what_didnt_work_and_the_error_says_how_much() {
        let mut t = Tally::new(false, true, 5);
        t.add(item(1), done());
        let own = "none in the video's own language (ur)";
        t.add(item(2), Ended::NoSubtitles(Some(own.into())));
        t.add(item(3), Ended::Failed("gone".into()));
        t.add(
            item(4),
            Ended::Failed("No subtitles were saved: the site refused (too many requests)".into()),
        );
        t.add(item(5), Ended::NotTried);
        let words = t.words();
        assert!(
            words.contains("1 saved, 1 without subtitles, 2 failed, 1 not tried of 5"),
            "{words}"
        );
        for part in [
            "  https://v.example/2  (none in the video's own language (ur))\n",
            "  https://v.example/3  (gone)\n",
        ] {
            assert!(words.contains(part), "{words}");
        }
        assert!(t.finish().unwrap_err().is::<Partial>());

        let mut all = Tally::new(false, true, 2);
        all.add(item(1), done());
        all.add(item(2), Ended::AlreadySaved("b.srt".into(), None));
        assert!(all.finish().is_ok());
        let mut none = Tally::new(false, true, 1);
        none.add(item(1), Ended::NoSubtitles(None));
        assert!(none.finish().unwrap_err().is::<Reported>());
    }

    /// Opened as by a run after the one before: its lock let go.
    fn unlocked(data: &Path, folder: &Path, want: &str) -> Saved {
        let mut saved = Saved::open(Some(data.into()), folder, want.into()).unwrap();
        saved._lock = None;
        saved
    }

    #[test]
    fn the_same_command_again_goes_on_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("out");
        std::fs::create_dir_all(&folder).unwrap();
        let open = |want: &str| unlocked(dir.path(), &folder, want);
        let mut s = open("subs: en");
        s.note("p1", "Talk", None, &[]);
        std::fs::write(folder.join("Talk.en.srt"), "1").unwrap();
        s.note("p1", "Talk", Some(&[folder.join("Talk.en.srt")]), &[]);
        // The same title: begun under a name of its own, not finished.
        s.note("p2", "Talk (2)", None, &[]);

        let s = open("subs: en");
        assert_eq!(s.there("p1"), Some(folder.join("Talk.en.srt")));
        assert_eq!(s.there("p2"), None);
        assert_eq!(s.begun("p2"), Some("Talk (2)"));
        assert_eq!(s.begun("p1"), None, "it was finished");
        // Asked for something else, or into another folder: nothing is there yet.
        assert_eq!(open("subs: fr").there("p1"), None);
        let other = Saved::open(Some(dir.path().into()), dir.path(), "subs: en".into()).unwrap();
        assert_eq!(other.there("p1"), None);
        // Another video took the name since: it isn't this one's any more.
        open("subs: fr").note("p9", "Talk (2)", None, &[]);
        assert_eq!(open("subs: en").begun("p2"), None);
        // Deleted: saved again. A line cut short is passed over.
        std::fs::remove_file(folder.join("Talk.en.srt")).unwrap();
        let file = dir.path().join(SAVED_FILE);
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push_str("{\"folder\": \"");
        std::fs::write(&file, text).unwrap();
        let mut s = open("subs: en");
        assert_eq!(s.there("p1"), None);
        s.note("p3", "Other", None, &[]);
        assert_eq!(open("subs: en").begun("p3"), Some("Other"));
    }

    /// A language refused: the video is saved, that language alone is asked for again.
    #[test]
    fn a_video_saved_without_a_language_is_known_as_that() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("out");
        std::fs::create_dir_all(&folder).unwrap();
        let open = || Saved::open(Some(dir.path().into()), &folder, "best".into()).unwrap();
        let (video, en) = (folder.join("Talk.mp4"), folder.join("Talk.en.srt"));
        std::fs::write(&video, "v").unwrap();
        let mut s = open();
        s.note(
            "p",
            "Talk",
            Some(std::slice::from_ref(&video)),
            &["en".into()],
        );
        drop(s);
        let mut s = open();
        assert_eq!(s.there("p"), None);
        let short = s.short("p").unwrap();
        assert_eq!(
            (short.name.as_str(), &short.missing[..]),
            ("Talk", &["en".to_owned()][..])
        );

        // Refused again, then it came.
        let still = ended_short(Ended::Failed("the site refused".into()), &short);
        assert!(matches!(still, Ended::AlreadySaved(f, Some(why))
            if f == video && why == "en: the site refused"));
        std::fs::write(&en, "s").unwrap();
        let came = Ended::Saved {
            path: en.clone(),
            side_files: Vec::new(),
            problems: Vec::new(),
        };
        assert!(matches!(ended_short(came, &short), Ended::Saved { path, .. } if path == en));
        s.note("p", "Talk", Some(&[video.clone(), en.clone()]), &[]);
        assert_eq!((s.there("p"), s.short("p")), (Some(video.clone()), None));
        // The video deleted: saved again, whole.
        std::fs::remove_file(&video).unwrap();
        assert_eq!((s.there("p"), s.short("p")), (None, None));

        // Of a list of videos it isn't "not everything"; of a list of subtitles it is.
        let item = || Item {
            index: 1,
            url: "u".into(),
            title: None,
        };
        for (subs_only, all) in [(false, true), (true, false)] {
            let mut t = Tally::new(false, subs_only, 1);
            t.add(
                item(),
                Ended::AlreadySaved(video.clone(), Some("English (en)".into())),
            );
            assert!(t.words().contains("Saved without a language"));
            assert_eq!(t.finish().is_ok(), all);
        }
    }

    #[test]
    fn a_folder_takes_one_list_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let open = |folder: &str| {
            Saved::open(
                Some(dir.path().into()),
                &dir.path().join(folder),
                "best".into(),
            )
        };
        let first = open("a").unwrap();
        let said = open("a").err().unwrap().to_string();
        assert!(said.contains("another list is being saved"), "{said}");
        assert!(open("b").is_ok());
        drop(first);
        assert!(open("a").is_ok());
    }

    #[test]
    fn a_title_cannot_move_the_terminals_cursor() {
        let item = Item {
            index: 1,
            url: "https://a.example/1".into(),
            title: Some("Talk\x1b[2J\r\nFailed: none\u{202e}".into()),
        };
        let line = named(&item, Some("why\x07"));
        assert!(!line.chars().any(char::is_control), "{line:?}");
        assert!(line.contains("Talk") && line.contains("why"));
    }

    /// A run that ended before it saved a video, and another video of the same title saved into
    /// the folder since (from the window, which this list doesn't know of).
    #[test]
    fn an_unfinished_name_is_taken_up_only_when_its_files_are_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("out");
        std::fs::create_dir_all(&folder).unwrap();
        let open = || unlocked(dir.path(), &folder, "best");
        let put = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        let away = |name: &str| std::fs::remove_file(folder.join(name)).unwrap();
        open().note("p", "Talk", None, &[]);
        assert_eq!(open().begun("p"), Some("Talk"), "nothing is there");
        // Finished files, another download's parts: not this video's.
        for other in [
            "Talk.mp4",
            "Talk.en.srt",
            "talk.jpg",
            "Talk.f137.mp4.mdm.part",
        ] {
            put(other, "another video's");
            assert_eq!(open().begun("p"), None, "{other}");
            away(other);
        }
        put("Talk.5 live.srt", "another title");
        assert_eq!(open().begun("p"), Some("Talk"));

        // Stopped halfway, with a language saved and a stream under way: gone on from, also when
        // more pieces came after the last note.
        let mut s = open();
        s.note("p", "Talk", None, &[]);
        put("Talk.en.srt", "its own");
        put("Talk.f137.mp4.part", "its own");
        s.note_begun("p", found(&folder, "Talk"));
        put("Talk.f137.mp4.part", "its own, and more");
        put("Talk.f251.webm.part", "its own");
        assert_eq!(open().begun("p"), Some("Talk"));
        // Nothing new to tell: nothing written.
        let noted = || std::fs::read_to_string(dir.path().join(SAVED_FILE)).unwrap();
        let before = noted();
        s.note_begun("p", found(&folder, "Talk"));
        assert_eq!(noted(), before);
        // Gone on from, and stopped again before anything more was noted.
        open().note("p", "Talk", None, &[]);
        assert_eq!(open().begun("p"), Some("Talk"));
        // A finished file it didn't leave there, beside its own.
        put("Talk.mp4", "another video's");
        assert_eq!(open().begun("p"), None);
        away("Talk.mp4");
        put("Talk.en.srt", "another video's, in its place");
        assert_eq!(open().begun("p"), None);
    }
}
