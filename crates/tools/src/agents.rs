//! The browser identities (User-Agents) a video look-up may ask with (#2559).
//!
//! A site may answer an old or a phone's User-Agent with a page yt-dlp can't read (TikTok's
//! "Video not available, status code 0", #2557), and yt-dlp's own identity only changes with
//! yt-dlp (on Android, with the app). So a look-up that fails in a way the identity can cause
//! ([`may_fix`]) is tried again as each of a short list of current computer browsers, newest
//! first, then as yt-dlp's own ([`try_agents`]). The one that worked is remembered for the site
//! (its registrable domain) and tried first the next time; it is forgotten when it stops working.
//!
//! The list is `data/user-agents.json` in MDM's repository, which a daily workflow rebuilds from
//! Chrome's and Firefox's release feeds (`tools/useragents/update.py`). The app ships a copy
//! ([`built_in`]) and, once a day at most and only when a video is looked up, fetches the current
//! one ([`refresh_soon`]): no cookies, its ETag, a short wait. Every entry is checked
//! ([`valid`]); a missing, unreachable or malformed file leaves the one kept before, else the
//! built-in one.
//!
//! What is kept (the downloaded list, the sites' identities) lives in MDM's tools folder, once
//! the app or the command line turned it on ([`use_tools_folder`]); without it (tests, other
//! programs), look-ups still try the built-in list but nothing is fetched or remembered.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::proc::{AgentPick, ProcError, is_mobile_agent};

/// Where the current list is fetched from.
pub const LIST_URL: &str =
    "https://raw.githubusercontent.com/anefzaoui/misterdownloadmanager/main/data/user-agents.json";
/// The list the app ships, from the same file at its release.
const BUILT_IN: &str = include_str!("../../../data/user-agents.json");
/// The file's format this app reads.
const SCHEMA: u32 = 1;
/// How often the list is asked for, at most.
const REFRESH_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long its server is waited for.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
/// The most a list may weigh, and the most entries read from it.
const MAX_LIST_BYTES: usize = 64 * 1024;
const MAX_AGENTS: usize = 12;
/// The longest User-Agent taken.
const MAX_AGENT_LEN: usize = 256;
/// The most sites remembered: past it, the first in name order goes.
const MAX_SITES: usize = 512;
/// A try isn't started with less than this left of the look-up's time.
const MIN_TRY: Duration = Duration::from_secs(10);

/// The kept list and the sites' identities, in the tools folder.
const KEPT_FILE: &str = "user-agents.json";
const SITES_FILE: &str = "user-agent-sites.json";

/// One browser's User-Agent, as the list gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub ua: String,
    #[serde(default)]
    pub browser: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub since: String,
}

/// The list: its format, the day a browser in it last changed, its User-Agents newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub version: u32,
    #[serde(default)]
    pub updated: String,
    pub agents: Vec<Agent>,
}

impl List {
    /// Its User-Agents, in the order they are tried.
    pub fn agents(&self) -> Vec<String> {
        self.agents.iter().map(|a| a.ua.clone()).collect()
    }
}

/// Whether `ua` may be asked with: printable ASCII, at most [`MAX_AGENT_LEN`] long, a browser's
/// (`Mozilla/5.0 (`), a computer's (no phone's or tablet's token: those get mobile pages).
pub fn valid(ua: &str) -> bool {
    ua.len() <= MAX_AGENT_LEN
        && ua.starts_with("Mozilla/5.0 (")
        && ua.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && !is_mobile_agent(ua)
}

/// The list in `text`, with only its valid entries (at most [`MAX_AGENTS`]); None when it isn't
/// one (not JSON, another format, too big) or has no valid entry left.
pub fn parse(text: &str) -> Option<List> {
    if text.len() > MAX_LIST_BYTES {
        return None;
    }
    let mut list: List = serde_json::from_str(text).ok()?;
    if list.version != SCHEMA {
        return None;
    }
    list.agents.retain(|a| valid(&a.ua));
    list.agents.dedup_by(|a, b| a.ua == b.ua);
    list.agents.truncate(MAX_AGENTS);
    (!list.agents.is_empty()).then_some(list)
}

/// The list the app ships.
pub fn built_in() -> List {
    parse(BUILT_IN).expect("data/user-agents.json is a valid list")
}

/// Where the list in use came from (said in MDM's log with each look-up that tries it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Fetched from [`LIST_URL`]; the day a browser in it last changed.
    Fetched(String),
    BuiltIn,
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Source::Fetched(day) => write!(f, "the fetched list (updated {day})"),
            Source::BuiltIn => f.write_str("the built-in list"),
        }
    }
}

/// What is kept of the fetched list: the list, its ETag, when it was last asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    etag: Option<String>,
    /// Seconds since 1970 of the last ask, answered or not.
    #[serde(default)]
    checked: u64,
    #[serde(default)]
    list: Option<List>,
}

/// The tools folder, once turned on.
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// One refresh at a time.
static REFRESHING: AtomicBool = AtomicBool::new(false);
/// Reads and writes of the kept files, one at a time.
static FILES: Mutex<()> = Mutex::new(());

/// Keep the fetched list and the sites' identities in MDM's tools folder (the app and the
/// command line; cheap when already on).
pub fn use_tools_folder() {
    let mut folder = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    if folder.is_none() {
        *folder = crate::tools_dir();
    }
}

fn folder() -> Option<PathBuf> {
    FOLDER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn now_secs(now: SystemTime) -> u64 {
    now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn read_kept(dir: &Path) -> Kept {
    std::fs::read_to_string(dir.join(KEPT_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Kept>(&t).ok())
        .map(|mut k| {
            // Checked again as it is read: the file is the app's, but a list is a list.
            k.list = k.list.and_then(|l| parse(&serde_json::to_string(&l).ok()?));
            k
        })
        .unwrap_or_default()
}

/// `value` written to `dir/name` whole (a file beside it, then moved over it).
fn write_json<T: Serialize>(dir: &Path, name: &str, value: &T) {
    let Ok(text) = serde_json::to_string_pretty(value) else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let part = dir.join(format!("{name}.part"));
    if std::fs::write(&part, text).is_ok() && std::fs::rename(&part, dir.join(name)).is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

/// The list to try and where it came from: the fetched one kept, else the built-in one.
pub fn current() -> (List, Source) {
    folder().map_or_else(|| (built_in(), Source::BuiltIn), |dir| current_in(&dir))
}

fn current_in(dir: &Path) -> (List, Source) {
    let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    match read_kept(dir).list {
        Some(list) => {
            let day = list.updated.clone();
            (list, Source::Fetched(day))
        }
        None => (built_in(), Source::BuiltIn),
    }
}

/// A look-up is starting: fetch the list in the background if a day went by since it was last
/// asked for (never more often, also when that ask failed). The look-up doesn't wait for it.
pub fn refresh_soon() {
    let Some(dir) = folder() else { return };
    if !due(&dir, SystemTime::now()) || REFRESHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("user-agents".into())
        .spawn(move || {
            refresh_from(
                LIST_URL,
                &dir,
                SystemTime::now(),
                &crate::proc::helper_net(),
            );
            REFRESHING.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        REFRESHING.store(false, Ordering::Release);
    }
}

fn due(dir: &Path, now: SystemTime) -> bool {
    let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    now_secs(now).saturating_sub(read_kept(dir).checked) >= REFRESH_EVERY.as_secs()
}

/// What asking for the list gave.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refreshed {
    /// Not asked: asked less than a day ago.
    NotDue,
    /// A new list, kept.
    New,
    /// The same as kept (`304 Not Modified`).
    Same,
    /// No usable answer (offline, an error, a malformed list): the kept one stays.
    Failed(String),
}

/// Ask `url` for the list, if due, and keep what it answers in `dir` (blocking: its own thread).
pub(crate) fn refresh_from(
    url: &str,
    dir: &Path,
    now: SystemTime,
    net: &mdm_engine::Options,
) -> Refreshed {
    let kept = {
        let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let kept = read_kept(dir);
        if now_secs(now).saturating_sub(kept.checked) < REFRESH_EVERY.as_secs() {
            return Refreshed::NotDue;
        }
        // Counted as asked before the answer: a slow or failing server is asked once a day.
        let mut asked = kept.clone();
        asked.checked = now_secs(now);
        write_json(dir, KEPT_FILE, &asked);
        kept
    };
    let etag = kept.list.as_ref().and(kept.etag.as_deref());
    let outcome = match fetch(url, etag, net) {
        Ok(Fetch::NotModified) => Refreshed::Same,
        Ok(Fetch::Body(text, etag)) => match parse(&text) {
            Some(list) => {
                let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
                write_json(
                    dir,
                    KEPT_FILE,
                    &Kept {
                        etag,
                        checked: now_secs(now),
                        list: Some(list),
                    },
                );
                Refreshed::New
            }
            None => Refreshed::Failed("not a valid list".into()),
        },
        Err(e) => Refreshed::Failed(e),
    };
    match &outcome {
        Refreshed::Failed(e) => tracing::info!("user-agent list not updated: {e}"),
        other => tracing::info!("user-agent list asked for: {other:?}"),
    }
    outcome
}

enum Fetch {
    NotModified,
    /// The list's text and its ETag.
    Body(String, Option<String>),
}

/// GET `url` through MDM's own connection (the user's proxy, DNS and adapter), with no cookies
/// (`hop_client`: no jar) and `etag` as If-None-Match, within [`FETCH_TIMEOUT`].
fn fetch(url: &str, etag: Option<&str>, net: &mdm_engine::Options) -> Result<Fetch, String> {
    let url = url::Url::parse(url).map_err(|e| e.to_string())?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let client = mdm_engine::hop_client(net, &url).map_err(|e| e.to_string())?;
        let mut request = client.get(url).timeout(FETCH_TIMEOUT);
        if let Some(etag) = etag {
            let etag = mdm_engine::header_value(etag).map_err(|e| e.to_string())?;
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let mut answer = request.send().await.map_err(|e| e.to_string())?;
        if answer.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(Fetch::NotModified);
        }
        if !answer.status().is_success() {
            return Err(format!("HTTP {}", answer.status()));
        }
        let etag = answer
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|e| e.to_string())? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_LIST_BYTES {
                return Err("the list is too big".into());
            }
        }
        let text = String::from_utf8(body).map_err(|_| "not text".to_owned())?;
        Ok(Fetch::Body(text, etag))
    })
}

/// The site `url` is on, as its identity is remembered: its registrable domain
/// (`www.tiktok.com` and `m.tiktok.com` are one).
pub fn site_of(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    Some(mdm_engine::download::registrable_domain(&host).to_owned())
}

fn read_sites(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(dir.join(SITES_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<BTreeMap<String, String>>(&t).ok())
        .unwrap_or_default()
}

/// The User-Agent that last worked for `site`, if any (and still a valid one).
pub fn remembered(site: &str) -> Option<String> {
    remembered_in(&folder()?, site)
}

/// `ua` worked for `site`: tried first the next time.
pub fn remember(site: &str, ua: &str) {
    if let Some(dir) = folder() {
        remember_in(&dir, site, ua);
    }
}

/// What `site` was remembered with stopped working (or yt-dlp's own works): forgotten.
pub fn forget(site: &str) {
    if let Some(dir) = folder() {
        forget_in(&dir, site);
    }
}

fn remembered_in(dir: &Path, site: &str) -> Option<String> {
    let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    read_sites(dir).remove(site).filter(|ua| valid(ua))
}

fn remember_in(dir: &Path, site: &str, ua: &str) {
    if !valid(ua) {
        return;
    }
    let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = read_sites(dir);
    if !sites.contains_key(site) && sites.len() >= MAX_SITES {
        let first = sites.keys().next().cloned();
        if let Some(first) = first {
            sites.remove(&first);
        }
    }
    sites.insert(site.to_owned(), ua.to_owned());
    write_json(dir, SITES_FILE, &sites);
}

fn forget_in(dir: &Path, site: &str) {
    let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = read_sites(dir);
    if sites.remove(site).is_some() {
        write_json(dir, SITES_FILE, &sites);
    }
}

/// Whether another User-Agent may fix a look-up's failure: the answers a site gives a client it
/// doesn't take for a current browser (TikTok's "status code 0", an unexpected or refused page,
/// a page whose shape yt-dlp doesn't find). Never what no identity changes: a sign-in, a private
/// or removed video, one not shown in the country, an age check.
pub fn may_fix(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    const NEVER: &[&str] = &[
        "sign in",
        "log in",
        "login",
        "private",
        "members-only",
        "members only",
        "removed",
        "deleted",
        "terminated",
        "copyright",
        "geo",
        "country",
        "region",
        "confirm your age",
        "age-restricted",
        "not a bot",
        "unsupported url",
    ];
    const MAY: &[&str] = &[
        "status code 0",
        "unexpected response from webpage",
        "http error 403",
        "unable to extract",
        "unable to find",
    ];
    !NEVER.iter().any(|n| lower.contains(n)) && MAY.iter().any(|m| lower.contains(m))
}

/// What a look-up's tries taught about its site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Learned {
    Nothing,
    /// This one worked after the first try failed: remember it.
    Remember(String),
    /// The remembered one failed (and yt-dlp's own or nothing worked): forget it.
    Forget,
}

/// A look-up's tries (#2559). The first is as before ([`AgentPick::Auto`]: the browser's own
/// User-Agent, else the one remembered for the site, else yt-dlp's own), `first` being the
/// User-Agent that asks with (None: yt-dlp's own). When it fails in a way another identity may
/// fix ([`may_fix`]), the next are the remembered one (if not just tried), `list` in its order,
/// then yt-dlp's own, each once, while `deadline` leaves [`MIN_TRY`]. The first error is the
/// one returned when none worked; an error no identity fixes ends the tries at once.
pub fn try_agents<T>(
    first: Option<&str>,
    remembered: Option<&str>,
    list: &[String],
    deadline: Instant,
    mut attempt: impl FnMut(AgentPick, Duration) -> Result<T, ProcError>,
) -> (Result<T, ProcError>, Learned) {
    let left = || deadline.saturating_duration_since(Instant::now());
    let first_error = match attempt(AgentPick::Auto, left()) {
        Ok(found) => return (Ok(found), Learned::Nothing),
        Err(e) => e,
    };
    if !may_fix(&first_error.to_string()) {
        return (Err(first_error), Learned::Nothing);
    }
    let remembered_failed = remembered.is_some() && remembered == first;
    let mut next: Vec<Option<&str>> = Vec::new();
    for candidate in remembered
        .into_iter()
        .chain(list.iter().map(String::as_str))
        .map(Some)
        .chain([None])
    {
        if candidate != first && !next.contains(&candidate) {
            next.push(candidate);
        }
    }
    let forget_or_nothing = || {
        if remembered_failed {
            Learned::Forget
        } else {
            Learned::Nothing
        }
    };
    for candidate in next {
        let time = left();
        if time < MIN_TRY {
            break;
        }
        let pick = candidate.map_or(AgentPick::Own, |ua| AgentPick::Given(ua.to_owned()));
        match attempt(pick, time) {
            Ok(found) => {
                let learned = match candidate {
                    // The remembered one, after the browser's own failed: still the right one.
                    Some(ua) if Some(ua) == remembered => Learned::Nothing,
                    Some(ua) => Learned::Remember(ua.to_owned()),
                    None if remembered.is_some() => Learned::Forget,
                    None => Learned::Nothing,
                };
                return (Ok(found), learned);
            }
            Err(e) if may_fix(&e.to_string()) => {}
            Err(e) => return (Err(e), forget_or_nothing()),
        }
    }
    (Err(first_error), forget_or_nothing())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
        (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
    const FIREFOX: &str =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:161.0) Gecko/20100101 Firefox/161.0";
    const BROWSER: &str =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7) AppleWebKit/605.1.15 Safari/605.1.15";

    fn failed(message: &str) -> ProcError {
        ProcError::Failed {
            tool: "yt-dlp".into(),
            message: message.into(),
        }
    }

    const STATUS_0: &str = "[TikTok] 1: Video not available, status code 0";

    /// The tries' order, and what each outcome teaches: `works` is the identity a fake site
    /// takes (None: yt-dlp's own), everything else answered with `refusal`.
    fn run(
        first: Option<&str>,
        remembered: Option<&str>,
        works: Option<Option<&str>>,
        refusal: &str,
    ) -> (Vec<String>, Result<(), String>, Learned) {
        let list = vec![CHROME.to_owned(), FIREFOX.to_owned()];
        let mut asked = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(90);
        let (result, learned) = try_agents(first, remembered, &list, deadline, |pick, _| {
            let ua = match pick {
                AgentPick::Auto => first.map(str::to_owned),
                AgentPick::Given(ua) => Some(ua),
                AgentPick::Own => None,
            };
            asked.push(ua.clone().unwrap_or_else(|| "own".into()));
            if works == Some(ua.as_deref()) {
                Ok(())
            } else {
                Err(failed(refusal))
            }
        });
        (asked, result.map_err(|e| e.to_string()), learned)
    }

    #[test]
    fn the_first_try_working_changes_nothing() {
        let (asked, result, learned) = run(Some(BROWSER), None, Some(Some(BROWSER)), STATUS_0);
        assert_eq!(asked, [BROWSER]);
        assert!(result.is_ok());
        assert_eq!(learned, Learned::Nothing);
    }

    #[test]
    fn a_refused_identity_tries_the_list_in_order_then_ytdlps_own() {
        // The browser's, then the list's newest first, then yt-dlp's own; none works.
        let (asked, result, learned) = run(Some(BROWSER), None, None, STATUS_0);
        assert_eq!(asked, [BROWSER, CHROME, FIREFOX, "own"]);
        assert!(
            result.unwrap_err().contains("status code 0"),
            "the first error"
        );
        assert_eq!(learned, Learned::Nothing);
        // yt-dlp's own first (no browser's): the list next, its own not again.
        let (asked, _, _) = run(None, None, None, "HTTP Error 403: Forbidden");
        assert_eq!(asked, ["own", CHROME, FIREFOX]);
    }

    #[test]
    fn the_one_that_works_is_remembered() {
        let (asked, result, learned) = run(None, None, Some(Some(FIREFOX)), STATUS_0);
        assert_eq!(asked, ["own", CHROME, FIREFOX]);
        assert!(result.is_ok());
        assert_eq!(learned, Learned::Remember(FIREFOX.into()));
    }

    #[test]
    fn the_remembered_one_comes_next_and_is_kept_or_forgotten() {
        // The browser's own failed, the remembered one works: kept, nothing to learn.
        let (asked, _, learned) = run(Some(BROWSER), Some(FIREFOX), Some(Some(FIREFOX)), STATUS_0);
        assert_eq!(asked, [BROWSER, FIREFOX]);
        assert_eq!(learned, Learned::Nothing);
        // The remembered one was the first try and failed, another works: that one instead.
        let (asked, _, learned) = run(Some(FIREFOX), Some(FIREFOX), Some(Some(CHROME)), STATUS_0);
        assert_eq!(asked, [FIREFOX, CHROME]);
        assert_eq!(learned, Learned::Remember(CHROME.into()));
        // ...yt-dlp's own works: forgotten (yt-dlp's own is the first try then).
        let (asked, _, learned) = run(Some(FIREFOX), Some(FIREFOX), Some(None), STATUS_0);
        assert_eq!(asked, [FIREFOX, CHROME, "own"]);
        assert_eq!(learned, Learned::Forget);
        // ...nothing works: forgotten.
        let (_, result, learned) = run(Some(FIREFOX), Some(FIREFOX), None, STATUS_0);
        assert!(result.is_err());
        assert_eq!(learned, Learned::Forget);
    }

    #[test]
    fn what_no_identity_fixes_isnt_tried_again() {
        for refusal in [
            "[youtube] x: Sign in to confirm you're not a bot",
            "[youtube] x: Private video. Sign in if you've been granted access",
            "[youtube] x: This video has been removed by the uploader",
            "[youtube] x: The uploader has not made this video available in your country",
            "[TikTok] 1: This post may not be comfortable for some audiences. Log in for access",
            "Unsupported URL: https://example.test/",
            "[generic] x: Unable to download webpage: <urlopen error timed out>",
        ] {
            let (asked, result, learned) = run(Some(BROWSER), Some(BROWSER), None, refusal);
            assert_eq!(asked, [BROWSER], "{refusal}");
            assert!(result.is_err());
            assert_eq!(
                learned,
                Learned::Nothing,
                "a remembered one stays: {refusal}"
            );
        }
        for maybe in [
            STATUS_0,
            "HTTP Error 403: Forbidden",
            "[generic] Unexpected response from webpage",
            "[Instagram] x: Unable to extract shared data; please report this issue",
        ] {
            assert!(may_fix(maybe), "{maybe}");
        }
    }

    #[test]
    fn the_tries_end_with_the_lookups_time() {
        let list = vec![CHROME.to_owned(), FIREFOX.to_owned()];
        let mut asked = 0;
        let deadline = Instant::now() + MIN_TRY / 2;
        let (result, _) = try_agents(None, None, &list, deadline, |_, _| -> Result<(), _> {
            asked += 1;
            Err(failed(STATUS_0))
        });
        assert!(result.is_err());
        assert_eq!(asked, 1, "no time left for another try");
    }

    #[test]
    fn only_a_computers_browser_is_taken() {
        assert!(valid(CHROME) && valid(FIREFOX));
        for bad in [
            "",
            "curl/8.0",
            "Mozilla/5.0",
            "Mozilla/5.0 (Linux; Android 14; K; wv) AppleWebKit/537.36 Mobile Safari/537.36",
            "Mozilla/5.0 (iPhone; CPU iPhone OS 19_1 like Mac OS X) Mobile/15E148",
            "Mozilla/5.0 (Windows NT 10.0)\r\nX-Evil: 1",
            "Mozilla/5.0 (Windows NT 10.0) Chrome/159 \u{e9}",
        ] {
            assert!(!valid(bad), "{bad:?}");
        }
        let long = format!(
            "Mozilla/5.0 (Windows NT 10.0) {}",
            "x".repeat(MAX_AGENT_LEN)
        );
        assert!(!valid(&long));
    }

    #[test]
    fn a_list_keeps_its_valid_entries_only() {
        let text = format!(
            r#"{{"version": 1, "updated": "2026-12-05", "agents": [
                {{"ua": "{CHROME}", "browser": "Chrome 159", "os": "Windows", "since": "2026-12-02"}},
                {{"ua": "Mozilla/5.0 (Linux; Android 14) Mobile Safari/537.36"}},
                {{"ua": "javascript:alert(1)"}},
                {{"ua": "Mozilla/5.0 (X) {long}"}},
                {{"ua": "{FIREFOX}"}}
            ]}}"#,
            long = "y".repeat(300)
        );
        let list = parse(&text).unwrap();
        assert_eq!(list.agents(), [CHROME, FIREFOX]);
        assert_eq!(list.updated, "2026-12-05");
        // Not a list: garbage, another format, nothing valid left, too big.
        assert!(parse("garbage").is_none());
        assert!(parse(r#"{"version": 2, "agents": [{"ua": "x"}]}"#).is_none());
        assert!(parse(r#"{"version": 1, "agents": [{"ua": "curl/8"}]}"#).is_none());
        let big = format!(
            r#"{{"version": 1, "agents": [{{"ua": "{CHROME}"}}], "pad": "{}"}}"#,
            "z".repeat(MAX_LIST_BYTES)
        );
        assert!(parse(&big).is_none());
    }

    /// The daily workflow records where each entry was tested (`tested`, at the top and in each
    /// entry); a build that doesn't know those fields reads the list all the same, and so must
    /// every later one with fields added after it.
    #[test]
    fn a_list_with_fields_it_doesnt_know_is_read() {
        let text = format!(
            r#"{{"version": 1, "updated": "2026-12-05",
                "tested": {{"day": "2026-12-05", "yt_dlp": "2026.11.23", "environments": ["windows", "android"]}},
                "agents": [
                {{"ua": "{CHROME}", "browser": "Chrome 159", "os": "Windows", "since": "2026-12-02",
                  "tested": {{"day": "2026-12-05", "passed": {{"windows": ["tiktok:1", "youtube:jNQXAC9IVRw"]}}}},
                  "added_later": [1, 2, {{"x": null}}]}},
                {{"ua": "{FIREFOX}", "tested": {{}}}}
            ], "added_later": true}}"#
        );
        let list = parse(&text).unwrap();
        assert_eq!(list.agents(), [CHROME, FIREFOX]);
        assert_eq!(list.agents[0].browser, "Chrome 159");
        assert_eq!(list.updated, "2026-12-05");
    }

    #[test]
    fn the_built_in_list_is_valid() {
        let list = built_in();
        assert!(!list.agents.is_empty());
        assert!(list.agents().iter().all(|ua| valid(ua)));
    }

    #[test]
    fn a_site_is_its_registrable_domain() {
        assert_eq!(
            site_of("https://www.tiktok.com/@a/video/1").as_deref(),
            Some("tiktok.com")
        );
        assert_eq!(
            site_of("https://m.tiktok.com/v/1").as_deref(),
            Some("tiktok.com")
        );
        assert_eq!(
            site_of("https://www.bbc.co.uk/iplayer").as_deref(),
            Some("bbc.co.uk")
        );
        assert_eq!(site_of("not a url"), None);
    }

    #[test]
    fn a_sites_identity_is_remembered_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        assert_eq!(remembered_in(d, "tiktok.com"), None);
        remember_in(d, "tiktok.com", FIREFOX);
        remember_in(d, "vimeo.com", CHROME);
        assert_eq!(remembered_in(d, "tiktok.com").as_deref(), Some(FIREFOX));
        remember_in(d, "tiktok.com", CHROME);
        assert_eq!(remembered_in(d, "tiktok.com").as_deref(), Some(CHROME));
        forget_in(d, "tiktok.com");
        assert_eq!(remembered_in(d, "tiktok.com"), None);
        assert_eq!(remembered_in(d, "vimeo.com").as_deref(), Some(CHROME));
        // Never a phone's, nor one written into the file by hand that isn't valid.
        remember_in(
            d,
            "x.test",
            "Mozilla/5.0 (Linux; Android 14) Mobile Safari/537.36",
        );
        assert_eq!(remembered_in(d, "x.test"), None);
        std::fs::write(d.join(SITES_FILE), r#"{"y.test": "curl/8"}"#).unwrap();
        assert_eq!(remembered_in(d, "y.test"), None);
        // A full memory makes room.
        for i in 0..MAX_SITES + 5 {
            remember_in(d, &format!("site{i:04}.test"), CHROME);
        }
        assert_eq!(read_sites(d).len(), MAX_SITES);
        assert!(remembered_in(d, &format!("site{:04}.test", MAX_SITES + 4)).is_some());
    }

    /// A server on 127.0.0.1 standing in for raw.githubusercontent.com: it answers `body` with
    /// `etag`, 304 to a request that names it, and counts the requests and their cookies.
    struct ListServer {
        url: String,
        asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    fn list_server(status: u16, body: &'static str, etag: &'static str) -> ListServer {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/data/user-agents.json",
            listener.local_addr().unwrap()
        );
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut head = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let lower = head.to_ascii_lowercase();
                log.lock().unwrap().push(head);
                let answer = if lower.contains(&format!("if-none-match: \"{etag}\"")) {
                    format!(
                        "HTTP/1.1 304 Not Modified\r\nETag: \"{etag}\"\r\n\
                         Content-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                } else {
                    format!(
                        "HTTP/1.1 {status} X\r\nETag: \"{etag}\"\r\n\
                         Content-Type: application/json\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        ListServer { url, asked }
    }

    const SERVED: &str = r#"{"version": 1, "updated": "2026-12-06", "agents": [
        {"ua": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/160.0.0.0 Safari/537.36"},
        {"ua": "Mozilla/5.0 (Linux; Android 15) Mobile Safari/537.36"}]}"#;

    fn net() -> mdm_engine::Options {
        crate::net(mdm_engine::Proxy::None)
    }

    #[test]
    fn the_list_is_asked_for_once_a_day_with_its_etag_and_no_cookies() {
        let server = list_server(200, SERVED, "v1");
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let day = SystemTime::now();
        // Nothing kept: the built-in list.
        assert_eq!(current_in(d).1, Source::BuiltIn);
        assert_eq!(refresh_from(&server.url, d, day, &net()), Refreshed::New);
        let (list, source) = current_in(d);
        assert_eq!(source, Source::Fetched("2026-12-06".into()));
        assert_eq!(list.agents().len(), 1, "the phone's entry dropped");
        assert!(list.agents()[0].contains("Chrome/160"));
        // The same day: not asked again.
        let later = day + Duration::from_secs(23 * 60 * 60);
        assert_eq!(
            refresh_from(&server.url, d, later, &net()),
            Refreshed::NotDue
        );
        assert_eq!(server.asked.lock().unwrap().len(), 1);
        // A day on: asked with its ETag, answered 304, the kept list stays.
        let next = day + REFRESH_EVERY;
        assert_eq!(refresh_from(&server.url, d, next, &net()), Refreshed::Same);
        let asked = server.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2);
        assert!(
            asked[1]
                .to_ascii_lowercase()
                .contains("if-none-match: \"v1\"")
        );
        assert!(
            asked
                .iter()
                .all(|h| !h.to_ascii_lowercase().contains("\ncookie:"))
        );
        assert_eq!(current_in(d).1, Source::Fetched("2026-12-06".into()));
    }

    #[test]
    fn offline_or_a_bad_list_keeps_what_was_there() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let day = SystemTime::now();
        // Nothing listens there: the built-in list, and not asked again that day.
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/data/user-agents.json", l.local_addr().unwrap())
        };
        assert!(matches!(
            refresh_from(&closed, d, day, &net()),
            Refreshed::Failed(_)
        ));
        assert_eq!(current_in(d).1, Source::BuiltIn);
        assert_eq!(refresh_from(&closed, d, day, &net()), Refreshed::NotDue);
        // A good list kept, then a server answering garbage or an error: the good one stays.
        let good = list_server(200, SERVED, "v1");
        let next = day + REFRESH_EVERY;
        assert_eq!(refresh_from(&good.url, d, next, &net()), Refreshed::New);
        let garbage = list_server(200, "<html>not a list</html>", "v2");
        let after = next + REFRESH_EVERY;
        assert!(matches!(
            refresh_from(&garbage.url, d, after, &net()),
            Refreshed::Failed(_)
        ));
        assert_eq!(current_in(d).1, Source::Fetched("2026-12-06".into()));
        let error = list_server(500, "", "v3");
        let then = after + REFRESH_EVERY;
        assert!(matches!(
            refresh_from(&error.url, d, then, &net()),
            Refreshed::Failed(_)
        ));
        assert_eq!(current_in(d).1, Source::Fetched("2026-12-06".into()));
        // A kept file mangled by hand: the built-in list.
        std::fs::write(d.join(KEPT_FILE), "{ mangled").unwrap();
        assert_eq!(current_in(d).1, Source::BuiltIn);
    }
}
