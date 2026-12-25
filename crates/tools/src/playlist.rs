//! A page's list of videos (#69): a playlist, a channel, an album. Listed by yt-dlp flat (each
//! entry its address, title and length, no video looked up) and lazily (`--lazy-playlist`: each
//! entry printed as yt-dlp reads it, one JSON line, never the whole list as one document), so a
//! list of six and one of six thousand cost the same to start, the window shows them as they
//! come, and the listing can be stopped at any point.
//!
//! Bounded on purpose: at most [`MAX_ENTRIES`] entries are kept, a line longer than
//! [`MAX_LINE`] is skipped, and nothing here recurses.

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::Deserialize;

use crate::proc::{self, ProcError, Spawned};

/// Entries kept at most (about 200 bytes each: a few MB). YouTube's own playlists stop at
/// 5,000; a channel is listed a page at a time ([`PAGE`]).
pub const MAX_ENTRIES: usize = 20_000;
/// A flat entry is a few hundred bytes; a line far past that is not one.
const MAX_LINE: usize = 256 * 1024;
/// A list whose size isn't known (a channel: its newest first) is listed this many at a time.
pub const PAGE: u64 = 50;

/// One video of the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Its place in the list, from 1 (0: a video on its own, which has no number).
    pub index: u64,
    /// The video's own page (what a download looks up).
    pub url: String,
    pub title: String,
    /// Seconds, when the site says.
    pub duration: Option<f64>,
    /// Private, deleted or otherwise not downloadable, by what the site lists.
    pub unavailable: bool,
    /// The video's id on its site, when the list says.
    pub id: Option<String>,
    /// Its channel or uploader, when the list says (a channel's page: the channel's own).
    pub channel: Option<String>,
    /// Its upload date, `2026-12-06`, when the list says (YouTube's lists don't).
    pub date: Option<String>,
}

/// Where a listing is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// Entries listed so far.
    pub listed: usize,
    /// The list's size, when the site says.
    pub total: Option<u64>,
    /// The list's title, from its entries.
    pub title: Option<String>,
    /// yt-dlp has finished (or was stopped).
    pub done: bool,
    /// More were there than [`MAX_ENTRIES`]: the listing stopped there.
    pub capped: bool,
    pub error: Option<String>,
    /// yt-dlp's last warning, when it ended by itself without an error (#2731): a list that came
    /// short ("Incomplete data received. Giving up after 3 retries", "unavailable videos are
    /// hidden") says why there, and nowhere else.
    pub warning: Option<String>,
}

#[derive(Deserialize)]
struct RawEntry {
    id: Option<String>,
    url: Option<String>,
    webpage_url: Option<String>,
    title: Option<String>,
    duration: Option<f64>,
    playlist_index: Option<u64>,
    playlist_count: Option<u64>,
    playlist_title: Option<String>,
    availability: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    playlist_channel: Option<String>,
    playlist_uploader: Option<String>,
    upload_date: Option<String>,
    release_date: Option<String>,
    timestamp: Option<f64>,
    release_timestamp: Option<f64>,
}

/// A date as yt-dlp writes it (`20261206`), as a file name shows it: `2026-12-06`.
fn day(raw: &str) -> Option<String> {
    let d = raw.trim();
    (d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]))
}

/// The day (UTC) of a Unix time, `2026-12-06` (days to a civil date, Howard Hinnant's method).
fn day_of(secs: f64) -> Option<String> {
    if !secs.is_finite() || !(0.0..1.0e11).contains(&secs) {
        return None;
    }
    let z = (secs as i64).div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// A text the site sent, trimmed; none when empty.
fn said(s: Option<String>) -> Option<String> {
    s.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Titles YouTube gives the entries it won't show.
const GONE: [&str; 3] = ["[Private video]", "[Deleted video]", "[Unavailable video]"];

/// A length as a clock reads it: `9:18`, `1:02:05`.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// One line of `--flat-playlist -j`: the entry, and what it says of the list.
fn parse_line(line: &[u8], fallback_index: u64) -> Option<(Entry, Option<u64>, Option<String>)> {
    let raw: RawEntry = serde_json::from_slice(line).ok()?;
    let url = raw
        .webpage_url
        .or(raw.url)
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))?;
    let id = said(raw.id);
    let title = said(raw.title)
        .or_else(|| id.clone())
        .unwrap_or_else(|| url.clone());
    // The video's own channel; on a channel's page (whose entries don't say) the channel's.
    let channel = said(raw.channel)
        .or(said(raw.uploader))
        .or(said(raw.playlist_channel))
        .or(said(raw.playlist_uploader));
    let date = [raw.upload_date, raw.release_date]
        .into_iter()
        .flatten()
        .find_map(|d| day(&d))
        .or_else(|| {
            [raw.timestamp, raw.release_timestamp]
                .into_iter()
                .flatten()
                .find_map(day_of)
        });
    let unavailable = GONE.contains(&title.as_str())
        || matches!(
            raw.availability.as_deref(),
            Some("private" | "premium_only" | "subscriber_only" | "needs_auth")
        );
    Some((
        Entry {
            index: raw.playlist_index.unwrap_or(fallback_index),
            url,
            title,
            duration: raw.duration.filter(|d| d.is_finite() && *d >= 0.0),
            unavailable,
            id,
            channel,
            date,
        },
        raw.playlist_count,
        raw.playlist_title,
    ))
}

/// One video's page as yt-dlp looks it up (`-J`), as the entry a name template is filled from
/// ([`fill`]): its place 0 until it is given one.
pub fn entry_of_page(json: &[u8]) -> Option<Entry> {
    let (entry, ..) = parse_line(json, 0)?;
    Some(Entry { index: 0, ..entry })
}

/// The file name template a playlist's videos are named with at first (#2653): the title alone,
/// as before templates.
pub const TEMPLATE: &str = "{title}";

/// The fields a template takes, as they are typed in it: the video's number in the list, its
/// title, channel (or uploader), upload date and id.
pub const FIELDS: [&str; 5] = ["{number}", "{title}", "{channel}", "{date}", "{id}"];

/// How many digits the numbers of a list of `size` get, so that its files sort in order: as many
/// as its size has, at least two (`01`…`09` for six, `001`…`120` for 120).
pub fn number_width(size: u64) -> usize {
    size.max(1).to_string().len().max(2)
}

/// A piece of a template: its own text, or a field with what it gives for one video (none: the
/// list doesn't say).
enum Piece<'a> {
    Text(&'a str),
    Field(Option<String>),
}

/// Text of the template's own that is only punctuation and spaces (`[`, `) `, ` - `).
fn only_marks(s: &str) -> bool {
    !s.chars().any(char::is_alphanumeric)
}

/// `template` filled for `entry`, its number `width` digits wide ([`number_width`]). A field the
/// list doesn't give is left out with the text that joins it to its neighbour (`{channel} -
/// {title}` without a channel: the title alone), and with the brackets around it (`{title}
/// [{id}]`). A `{word}` that isn't a field stays as typed. Never empty: the title then. The result
/// is not yet a file name: it goes through the usual cleaning ([`mdm_engine::naming::sanitize`]).
pub fn fill(template: &str, entry: &Entry, width: usize) -> String {
    let mut pieces = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else {
            break;
        };
        let name = rest[open + 1..open + len].to_ascii_lowercase();
        let value = match name.as_str() {
            "number" => Some((entry.index > 0).then(|| format!("{:0width$}", entry.index))),
            "title" => Some(Some(entry.title.clone())),
            "channel" => Some(entry.channel.clone()),
            "date" => Some(entry.date.clone()),
            "id" => Some(entry.id.clone()),
            _ => None,
        };
        match value {
            Some(v) => {
                if open > 0 {
                    pieces.push(Piece::Text(&rest[..open]));
                }
                pieces.push(Piece::Field(v.filter(|v| !v.trim().is_empty())));
                rest = &rest[open + len + 1..];
            }
            None => {
                // Not a field: kept as text, up to and with its `}`.
                pieces.push(Piece::Text(&rest[..open + len + 1]));
                rest = &rest[open + len + 1..];
            }
        }
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest));
    }
    let field = |i: usize| matches!(pieces.get(i), Some(Piece::Field(_)));
    let any_field = |r: std::ops::Range<usize>| r.into_iter().any(field);
    let mut dropped = vec![false; pieces.len()];
    for i in 0..pieces.len() {
        if !matches!(pieces[i], Piece::Field(None)) {
            continue;
        }
        dropped[i] = true;
        // The text joining it to a field before it, else to the one after it.
        let left = i
            .checked_sub(1)
            .filter(|&l| !dropped[l] && matches!(pieces[l], Piece::Text(_)) && any_field(0..l));
        let right = (i + 1 < pieces.len()).then_some(i + 1).filter(|&r| {
            !dropped[r] && matches!(pieces[r], Piece::Text(_)) && any_field(r + 1..pieces.len())
        });
        if let Some(j) = left.or(right) {
            dropped[j] = true;
        }
        // Brackets around it at the template's start or end (`[{id}] …`, `… ({date})`).
        for j in [i.checked_sub(1), Some(i + 1)].into_iter().flatten() {
            if let Some(Piece::Text(t)) = pieces.get(j)
                && only_marks(t)
                && (!any_field(0..j) || !any_field(j + 1..pieces.len()))
            {
                dropped[j] = true;
            }
        }
    }
    let mut out = String::new();
    for (p, gone) in pieces.iter().zip(&dropped) {
        match p {
            _ if *gone => {}
            Piece::Text(t) => out.push_str(t),
            Piece::Field(Some(v)) => out.push_str(v),
            Piece::Field(None) => {}
        }
    }
    let out = out.trim();
    if only_marks(out) {
        entry.title.clone()
    } else {
        out.to_owned()
    }
}

#[derive(Default)]
struct Shared {
    entries: Vec<Entry>,
    progress: Progress,
}

/// A listing running in the background: entries come in as yt-dlp prints them.
pub struct Listing {
    shared: Arc<Mutex<Shared>>,
    child: Arc<Mutex<Option<Spawned>>>,
}

impl Listing {
    /// List `url`'s entries `from` to `to` (from 1; `to` None: to the end), flat and lazily.
    pub fn start(
        exe: &Path,
        url: &str,
        browser: &proc::FromBrowser,
        from: u64,
        to: Option<u64>,
    ) -> Result<Listing, ProcError> {
        let from = from.max(1);
        let range = match to {
            Some(t) => format!("{from}:{}", t.max(from)),
            None => format!("{from}:"),
        };
        let mut args: Vec<String> = [
            "--flat-playlist",
            "--lazy-playlist",
            "-j",
            "--playlist-items",
            &range,
        ]
        .map(String::from)
        .to_vec();
        let (theirs, cookies) = browser.args(url)?;
        args.extend(theirs);
        let cmd = proc::ytdlp(exe, &[], &args, url)?;
        let mut spawned = proc::spawn(cmd, "yt-dlp")?;
        let stdout = spawned.child.stdout.take().expect("piped");
        let shared = Arc::new(Mutex::new(Shared::default()));
        let child = Arc::new(Mutex::new(Some(spawned)));
        {
            let (shared, child) = (shared.clone(), child.clone());
            std::thread::spawn(move || {
                let _cookies = cookies;
                // To yt-dlp's end (#1521: not to that of whatever it started).
                let mut output = proc::Output::read(stdout, MAX_LINE);
                read(|| output.next_line(|| proc::ended(&child)), &shared, from);
                if output.held_open() {
                    proc::note_held_open("yt-dlp");
                }
                // yt-dlp's end: its own failure (a wrong address, a site that stopped answering).
                let capped = shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .progress
                    .capped;
                // Capped, nobody reads it any more: ended, not waited for.
                if capped && let Some(s) = child.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
                {
                    s.kill();
                }
                // Polled with the lock free in between, so `cancel` never waits on it. Its
                // failure, else its last warning (#2731: yt-dlp that gives up on a list's next
                // page only warns, and ends as if the list were whole).
                let (failure, warning) = loop {
                    let mut slot = child.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(s) = slot.as_mut() else {
                        break (None, None);
                    };
                    match s.child.try_wait() {
                        // Its last words read outside the lock (`failure` may wait for them).
                        Ok(Some(st)) => {
                            let ended = slot.take().expect("checked");
                            drop(slot);
                            break if st.success() {
                                (None, ended.last_warning())
                            } else {
                                (Some(ended.failure().to_string()), None)
                            };
                        }
                        Ok(None) => {}
                        Err(_) => break (None, None),
                    }
                    drop(slot);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                };
                child.lock().unwrap_or_else(|e| e.into_inner()).take();
                let mut sh = shared.lock().unwrap_or_else(|e| e.into_inner());
                // Told even part-way (a site that stopped answering): what was listed stays, and
                // the window says where it stopped. Stopped by us (capped, cancelled): no error.
                if !sh.progress.capped {
                    sh.progress.error = failure;
                    sh.progress.warning = warning;
                }
                sh.progress.done = true;
            });
        }
        Ok(Listing { shared, child })
    }

    pub fn progress(&self) -> Progress {
        self.shared.lock().unwrap().progress.clone()
    }

    /// The entries listed after the first `seen` (the window takes them as they come).
    pub fn entries_from(&self, seen: usize) -> Vec<Entry> {
        let sh = self.shared.lock().unwrap();
        sh.entries
            .get(seen..)
            .map(<[Entry]>::to_vec)
            .unwrap_or_default()
    }

    /// Stop listing (what was listed stays).
    pub fn cancel(&self) {
        if let Some(mut s) = self.child.lock().unwrap().take() {
            s.kill();
        }
        self.shared.lock().unwrap().progress.done = true;
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Read yt-dlp's lines into `shared` until it ends, the list is capped, or it's stopped.
fn read(mut next: impl FnMut() -> Option<Vec<u8>>, shared: &Mutex<Shared>, from: u64) {
    let mut next_index = from;
    // The rest of a line longer than MAX_LINE (it comes MAX_LINE bytes at a time): skipped.
    let mut skipping = false;
    while let Some(buf) = next() {
        let whole = buf.last() == Some(&b'\n');
        if skipping || (buf.len() >= MAX_LINE && !whole) {
            skipping = !whole;
            continue;
        }
        let Some((entry, total, title)) = parse_line(&buf, next_index) else {
            continue;
        };
        next_index = entry.index.saturating_add(1);
        let mut sh = shared.lock().unwrap();
        if sh.progress.done {
            return;
        }
        if sh.entries.len() >= MAX_ENTRIES {
            sh.progress.capped = true;
            return;
        }
        if sh.progress.total.is_none() {
            sh.progress.total = total;
        }
        if sh.progress.title.is_none() {
            sh.progress.title = title.filter(|t| !t.trim().is_empty());
        }
        sh.entries.push(entry);
        sh.progress.listed = sh.entries.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = r#"{"_type": "url", "ie_key": "Youtube", "id": "Zezt6EsG9WE", "url": "https://www.youtube.com/watch?v=Zezt6EsG9WE", "title": "NASA Moon Base", "duration": 558, "playlist_index": 7, "playlist_count": 3912, "playlist_title": "NASA - Videos"}"#;

    #[test]
    fn lengths_read_as_clocks() {
        assert_eq!(clock(558.0), "9:18");
        assert_eq!(clock(3725.4), "1:02:05");
        assert_eq!(clock(7.0), "0:07");
    }

    #[test]
    fn an_entry_and_what_it_says_of_its_list() {
        let (e, total, title) = parse_line(LINE.as_bytes(), 1).unwrap();
        assert_eq!(e.index, 7);
        assert_eq!(e.url, "https://www.youtube.com/watch?v=Zezt6EsG9WE");
        assert_eq!(e.title, "NASA Moon Base");
        assert_eq!(e.duration, Some(558.0));
        assert!(!e.unavailable);
        assert_eq!(
            (total, title.as_deref()),
            (Some(3912), Some("NASA - Videos"))
        );
        // A private one is kept, marked; a line that is no entry (or no web address) isn't.
        let private = r#"{"url": "https://www.youtube.com/watch?v=x", "title": "[Private video]"}"#;
        let (p, _, _) = parse_line(private.as_bytes(), 9).unwrap();
        assert!(p.unavailable);
        assert_eq!(p.index, 9, "no index of its own: the one after the last");
        assert!(parse_line(b"not json", 1).is_none());
        assert!(parse_line(br#"{"url": "file:///etc/passwd", "title": "x"}"#, 1).is_none());
    }

    /// #2653: what a list says of each video's channel and date, as a template uses them. A
    /// channel's page says its channel only for the list; a date comes as yt-dlp's `20261206` or
    /// as a time.
    #[test]
    fn channel_and_date_from_the_list() {
        let (e, _, _) = parse_line(LINE.as_bytes(), 1).unwrap();
        assert_eq!(e.id.as_deref(), Some("Zezt6EsG9WE"));
        assert_eq!((e.channel, e.date), (None, None), "this line says neither");
        let own = r#"{"url": "https://v.example/1", "title": "A", "channel": "Lab", "playlist_channel": "List owner", "upload_date": "20261206"}"#;
        let (e, _, _) = parse_line(own.as_bytes(), 1).unwrap();
        assert_eq!(e.channel.as_deref(), Some("Lab"));
        assert_eq!(e.date.as_deref(), Some("2026-12-06"));
        let listed = r#"{"url": "https://v.example/2", "title": "B", "channel": " ", "playlist_uploader": "Lab", "timestamp": 1765065600}"#;
        let (e, _, _) = parse_line(listed.as_bytes(), 1).unwrap();
        assert_eq!(e.channel.as_deref(), Some("Lab"), "the channel page's own");
        assert_eq!(e.date.as_deref(), Some("2025-12-07"));
        let odd = r#"{"url": "https://v.example/3", "title": "C", "upload_date": "2026", "timestamp": -5}"#;
        let (e, _, _) = parse_line(odd.as_bytes(), 1).unwrap();
        assert_eq!(e.date, None, "no date rather than a wrong one");
        assert_eq!(day_of(0.0).as_deref(), Some("1970-01-01"));
        assert_eq!(day_of(951_782_400.0).as_deref(), Some("2000-02-29"));
    }

    fn video(index: u64, title: &str) -> Entry {
        Entry {
            index,
            url: format!("https://v.example/{index}"),
            title: title.into(),
            id: Some(format!("id{index}")),
            channel: Some("Lab channel".into()),
            date: Some("2026-12-06".into()),
            ..Default::default()
        }
    }

    /// #2653: the template filled for a video, numbered with leading zeros to the list's size;
    /// the default is the title alone, as before.
    #[test]
    fn a_template_filled_for_a_video() {
        let e = video(7, "Moon base");
        assert_eq!(fill(TEMPLATE, &e, 2), "Moon base");
        assert_eq!(
            fill("{number} - {title}", &e, number_width(6)),
            "07 - Moon base"
        );
        assert_eq!(
            fill("{number} - {title}", &e, number_width(120)),
            "007 - Moon base"
        );
        assert_eq!(number_width(5000), 4);
        assert_eq!(
            fill("{channel} - {date} - {title} [{id}]", &e, 2),
            "Lab channel - 2026-12-06 - Moon base [id7]"
        );
        assert_eq!(
            fill("{Number}. {TITLE}", &e, 3),
            "007. Moon base",
            "any case"
        );
        assert_eq!(
            fill("{title} {size} {", &e, 2),
            "Moon base {size} {",
            "not a field: kept as typed"
        );
        assert_eq!(fill("Talk {number}", &e, 2), "Talk 07");
    }

    /// #2653: a field the list doesn't give is left out with its separator and its brackets;
    /// a template left with nothing gives the title.
    #[test]
    fn a_missing_field_is_left_out_with_its_separator() {
        let e = Entry {
            index: 3,
            title: "Moon base".into(),
            ..Default::default()
        };
        let cases = [
            ("{channel} - {date} - {title}", "Moon base"),
            ("{number} - {channel} - {title}", "03 - Moon base"),
            ("{title} - {channel}", "Moon base"),
            ("{title} ({date})", "Moon base"),
            ("[{id}] {title}", "Moon base"),
            ("{date}_{number}_{title}", "03_Moon base"),
            ("{channel}", "Moon base"),
            ("{id} - ", "Moon base"),
            ("", "Moon base"),
            (" - ", "Moon base"),
        ];
        for (template, want) in cases {
            assert_eq!(fill(template, &e, 2), want, "{template:?}");
        }
    }

    /// `text` read as yt-dlp's output is ([`proc::Output`]).
    fn read_text(text: String, shared: &Mutex<Shared>) {
        let mut output = proc::Output::read(std::io::Cursor::new(text.into_bytes()), MAX_LINE);
        read(|| output.next_line(|| false), shared, 1);
    }

    /// Thousands of lines, a giant one among them, and garbage: read in order, the giant one
    /// skipped, the list capped at MAX_ENTRIES, and quickly (no quadratic step).
    #[test]
    fn a_long_list_is_read_in_order_and_capped() {
        let lines = |n: usize, giant: bool| {
            let mut text = String::new();
            for i in 1..=n {
                text.push_str(&format!(
                    r#"{{"url": "https://v.example/{i}", "title": "Video {i}", "playlist_index": {i}}}"#
                ));
                text.push('\n');
                if giant && i == 3 {
                    text.push_str(&format!(
                        "{{\"title\": \"{}\"}}\n",
                        "x".repeat(MAX_LINE * 2)
                    ));
                    text.push_str("garbage\n");
                }
            }
            text
        };
        let text = lines(MAX_ENTRIES + 500, true);
        let shared = Mutex::new(Shared::default());
        read_text(text, &shared);
        let sh = shared.lock().unwrap();
        assert_eq!(sh.entries.len(), MAX_ENTRIES);
        assert!(sh.progress.capped);
        assert_eq!(
            sh.entries[3].title, "Video 4",
            "the giant line skipped, order kept"
        );
        // A list 16 times as long costs about as much as 16 short lists (a square: 16 times as
        // much), on any machine; the long one under the cap, read to its end.
        mdm_labserver::growth::assert_linear(
            (MAX_ENTRIES - 1) / mdm_labserver::growth::SCALE,
            |n| (lines(n, false), Mutex::new(Shared::default())),
            |(text, shared)| read_text(text, &shared),
        );
    }
}
