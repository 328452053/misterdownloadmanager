//! Subtitles saved for many videos: how fast a site is asked for them, how long MDM waits when
//! it answers "too many requests", and the times of a site's automatic subtitles.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// The pause between one video's subtitles and the next one's, on the same site.
const GAP: Duration = Duration::from_secs(2);
/// Videos refused in a row before it means that the site slows MDM down. One alone doesn't:
/// YouTube answers "too many requests" for some of its machine translations every time.
pub const SEVERAL: u32 = 3;
/// How often a site that slows MDM down is waited for before it is given up on.
pub const TRIES: u32 = 3;
/// A longer wait than this isn't waited out: the subtitles are given up for now, said so.
pub const LONGEST: Duration = Duration::from_secs(15 * 60);

/// Where one site stands.
struct Site {
    /// Nothing is asked of it before.
    next: Instant,
    /// It said "too many requests": those whose turn came meanwhile wait until then too.
    held: Instant,
    /// Videos in a row that it refused.
    refused: u32,
    /// The waits since it began to.
    waits: u32,
    /// It still refused after the last of them, or asked for a longer one than is waited.
    given_up: bool,
    /// Its last refusal: long ago ([`LONGEST`]), it counts no more.
    last: Instant,
}

/// What a site's "too many requests" for one video means ([`refused`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// This video's alone, as far as is known: the others go on.
    One,
    /// Several in a row: the site slows MDM down, and is asked again after this wait.
    Wait(Duration),
    /// It is given up on for now; the wait it asked for when that was too long.
    GiveUp(Option<Duration>),
}

/// How fast each site is asked for subtitles, by every download of this process together: a
/// playlist's videos are downloads of their own in the window, several at once.
#[derive(Default)]
struct Pace(HashMap<String, Site>);

impl Pace {
    fn site(&mut self, site: &str, now: Instant) -> &mut Site {
        self.0.entry(site.to_owned()).or_insert(Site {
            next: now,
            held: now,
            refused: 0,
            waits: 0,
            given_up: false,
            last: now,
        })
    }

    /// The wait before `site` may be asked, its turn taken: the one after it comes [`GAP`] later.
    fn turn(&mut self, site: &str, now: Instant) -> Duration {
        let s = self.site(site, now);
        let at = s.next.max(now);
        s.next = at + GAP;
        at - now
    }

    /// `site` answered "too many requests" for a video (`again`: for one it had refused already).
    /// Once several in a row were, everyone waits before it is asked again: longer each time
    /// (`base`, 3 times that, 9 times that), and never less than the site asked for (`after`,
    /// its `Retry-After`).
    fn refused(
        &mut self,
        site: &str,
        again: bool,
        after: Option<Duration>,
        base: Duration,
        now: Instant,
    ) -> Refused {
        let s = self.site(site, now);
        if now.saturating_duration_since(s.last) > LONGEST {
            (s.refused, s.waits, s.given_up) = (0, 0, false);
        }
        s.last = now;
        s.refused += u32::from(!again);
        if s.given_up {
            return Refused::GiveUp(None);
        }
        if s.refused < SEVERAL {
            return Refused::One;
        }
        // Refused while a wait is on already (several were under way in the window): the same
        // wait, not one more of the few.
        if s.held > now {
            let left = s.held - now;
            let wait = left.max(after.unwrap_or_default());
            if wait <= LONGEST {
                s.held = now + wait;
                s.next = s.next.max(s.held);
                s.last = s.held;
                return Refused::Wait(wait);
            }
        }
        let wait = (base * 3u32.pow(s.waits)).max(after.unwrap_or_default());
        if s.waits >= TRIES || wait > LONGEST {
            s.given_up = true;
            return Refused::GiveUp((wait > LONGEST).then_some(wait));
        }
        s.waits += 1;
        // Counted from the end of the wait.
        s.last = now + wait;
        s.held = s.held.max(now + wait);
        s.next = s.next.max(s.held);
        Refused::Wait(wait)
    }

    /// For how long yet `site` isn't asked, once given up on.
    fn given_up_for(&mut self, site: &str, now: Instant) -> Option<Duration> {
        let s = self.site(site, now);
        LONGEST
            .checked_sub(now.saturating_duration_since(s.last))
            .filter(|_| s.given_up)
    }

    /// Whether `site` was refusing requests since a turn was taken: another turn is needed.
    fn held(&mut self, site: &str, now: Instant) -> bool {
        self.site(site, now).held > now
    }

    fn answered(&mut self, site: &str) {
        if let Some(s) = self.0.get_mut(site) {
            (s.refused, s.waits, s.given_up) = (0, 0, false);
        }
    }
}

static PACE: Mutex<Option<Pace>> = Mutex::new(None);

fn paced<T>(f: impl FnOnce(&mut Pace) -> T) -> T {
    let mut pace = PACE.lock().unwrap_or_else(|e| e.into_inner());
    f(pace.get_or_insert_default())
}

/// The site `page` is on, as its requests are counted: YouTube's addresses are all one.
pub fn site_of(page: &str) -> String {
    if crate::youtube::is_youtube(page) {
        return "youtube.com".into();
    }
    url::Url::parse(page)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .map(|h| h.strip_prefix("www.").map(str::to_owned).unwrap_or(h))
        .unwrap_or_default()
}

/// Wait until `site` may be asked for one more video's subtitles, with `pause` (false: stopped
/// meanwhile, and so is this).
pub fn wait_turn(site: &str, mut pause: impl FnMut(Duration) -> bool) -> bool {
    loop {
        let wait = paced(|p| p.turn(site, Instant::now()));
        if !wait.is_zero() && !pause(wait) {
            return false;
        }
        if !paced(|p| p.held(site, Instant::now())) {
            return true;
        }
    }
}

/// `site` answered "too many requests" for a video (`again`: for one it had refused already;
/// `after`: its `Retry-After`): what to do, `base` the first wait.
pub fn refused(site: &str, again: bool, after: Option<Duration>, base: Duration) -> Refused {
    paced(|p| p.refused(site, again, after, base, Instant::now()))
}

/// Whether `site` was given up on for now ([`Refused::GiveUp`]).
pub fn gave_up(site: &str) -> bool {
    paced(|p| p.given_up_for(site, Instant::now())).is_some()
}

/// Given up on for so many minutes yet.
pub(crate) fn given_up_for(site: &str) -> Option<u64> {
    let left = paced(|p| p.given_up_for(site, Instant::now()))?;
    Some(left.as_secs().div_ceil(60).max(1))
}

/// Said of a video whose site was given up on: it isn't asked for.
pub(crate) fn refuses_for_now(minutes: u64) -> String {
    format!(
        "The site refuses more for now (too many requests): start it again in {minutes} minutes"
    )
}

/// What is said of a wait for a site that slows MDM down.
pub fn waits(wait: Duration) -> String {
    format!(
        "The site refused several videos in a row (too many requests): asking again in {} s",
        wait.as_secs_f64().ceil()
    )
}

/// Videos are saved one after another by this process, a list of them.
static LISTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From here on a video that alone is refused is set aside at once, for the next one, instead of
/// being asked for again after a pause.
pub fn save_a_list(on: bool) {
    LISTED.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn listed() -> bool {
    LISTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// `site` gave what was asked.
pub fn answered(site: &str) {
    paced(|p| p.answered(site));
}

/// The `Retry-After` in a line of yt-dlp's `--print-traffic`: seconds, or a date. On its output
/// (`header: Retry-After: 30`), or from libcurl on its error output (`< retry-after: 30`), for
/// the sites yt-dlp asks as a browser would (curl_cffi).
pub(crate) fn retry_after(line: &str) -> Option<Duration> {
    let header = line
        .strip_prefix("header: ")
        .or_else(|| line.strip_prefix("< "))?;
    let (name, value) = header.split_once(':')?;
    if !name.trim().eq_ignore_ascii_case("retry-after") {
        return None;
    }
    let value = value.trim();
    if let Ok(secs) = value.parse() {
        return Some(Duration::from_secs(secs));
    }
    let when = httpdate::parse_http_date(value).ok()?;
    Some(when.duration_since(SystemTime::now()).unwrap_or_default())
}

/// Whether `line`, on the error output of a run asked for its traffic, is yt-dlp's own and not
/// libcurl's, whose lines hold the request's headers, the browser's cookies among them. Told by
/// what yt-dlp writes, not by libcurl's marks: it marks only the first line of a request (`> GET
/// /...`), and `cookie: ...` follows bare. No header's name begins with a `[` or holds a space.
pub(crate) fn said_by_ytdlp(line: &str) -> bool {
    let usage = |l: &str| {
        l.split_once(": error: ")
            .is_some_and(|(program, _)| matches!(program, "yt-dlp" | "yt-dlp.exe" | "yt_dlp"))
    };
    ["WARNING:", "ERROR:", "["]
        .iter()
        .any(|own| line.starts_with(own))
        || usage(line)
}

/// An error of yt-dlp's that says the site was asked too often.
pub fn too_many_requests(error: &str) -> bool {
    error.contains("HTTP Error 429")
}

/// A time of an SRT file (`00:01:02,345`) in milliseconds.
fn millis(t: &str) -> Option<u64> {
    let (clock, ms) = t.trim().split_once([',', '.'])?;
    let mut parts = clock.split(':').map(|p| p.parse::<u64>().ok());
    let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
    (parts.next().is_none() && ms.len() == 3)
        .then(|| ms.parse::<u64>().ok())?
        .map(|ms| ((h * 60 + m) * 60 + s) * 1000 + ms)
}

/// The SRT file `text` with each line gone when the next one comes, or none when no line stays
/// longer. For a site's automatic subtitles, which overlap (YouTube's: a line ends at 00:07.14,
/// the next begins at 00:03.18) and then show in two places at once. Only end times change.
pub(crate) fn without_overlaps(text: &str) -> Option<String> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let cues: Vec<(usize, u64, u64)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let (from, rest) = l.split_once(" --> ")?;
            let to = rest.split_whitespace().next()?;
            Some((i, millis(from)?, millis(to)?))
        })
        .collect();
    let mut changed = false;
    for (n, &(at, from, to)) in cues.iter().enumerate() {
        // Two lines that begin together are shown together.
        let Some(&(next_at, next, _)) = cues[n + 1..].iter().find(|c| c.1 != from) else {
            continue;
        };
        if next <= from || next >= to {
            continue;
        }
        let begins = lines[next_at].split(" --> ").next().unwrap_or_default();
        let begins = begins.trim().to_owned();
        let Some((start, rest)) = lines[at].split_once(" --> ") else {
            continue;
        };
        let after = rest
            .find(|c: char| c.is_whitespace())
            .map_or("", |i| &rest[i..]);
        lines[at] = format!("{start} --> {begins}{after}");
        changed = true;
    }
    changed.then(|| lines.join("\n"))
}

/// [`without_overlaps`] for the file `srt`, put in place whole; one that isn't UTF-8, or can't
/// be written, stays as the site gave it.
pub(crate) fn end_lines_in_turn(srt: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(srt) else {
        return;
    };
    let Some(better) = without_overlaps(&text) else {
        return;
    };
    let mut beside = srt.as_os_str().to_owned();
    beside.push(".mdm-new");
    let beside = std::path::PathBuf::from(beside);
    let done = std::fs::write(&beside, better).and_then(|()| std::fs::rename(&beside, srt));
    if let Err(e) = done {
        tracing::warn!("a subtitle file's times stay as they came: {e}");
        let _ = std::fs::remove_file(&beside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn a_site_is_asked_in_turn_and_waits_grow() {
        let mut p = Pace::default();
        let t = Instant::now();
        assert_eq!(p.turn("a", t), Duration::ZERO);
        assert_eq!(p.turn("a", t), GAP, "the second waits");
        assert_eq!(p.turn("b", t), Duration::ZERO, "another site doesn't");
        // Later than its turn: at once.
        let t = t + 60 * S;
        assert_eq!(p.turn("a", t), Duration::ZERO);

        // One video refused, or two, is no reason to wait; nor is one asked for twice.
        let base = 20 * S;
        let none = |p: &mut Pace, again: bool| p.refused("a", again, None, base, t);
        assert_eq!(none(&mut p, false), Refused::One);
        assert_eq!(none(&mut p, true), Refused::One);
        assert_eq!(none(&mut p, false), Refused::One);
        p.answered("a");
        assert_eq!(none(&mut p, false), Refused::One, "not in a row");
        assert_eq!(none(&mut p, false), Refused::One);
        assert_eq!(p.turn("a", t), GAP, "nobody waits longer");
        assert!(!p.held("a", t));
        // The third in a row.
        assert_eq!(none(&mut p, false), Refused::Wait(20 * S));
        assert_eq!(p.turn("a", t), 20 * S, "every other download waits too");
        assert!(p.held("a", t + 19 * S), "one that had its turn as well");
        assert!(!p.held("a", t + 20 * S));
        // Others under way meanwhile, refused too: the same wait, none of the three used up.
        for _ in 0..5 {
            let other = p.refused("a", false, None, base, t + 5 * S);
            assert_eq!(other, Refused::Wait(15 * S));
        }
        let t = t + 20 * S;
        let none = |p: &mut Pace, again: bool| p.refused("a", again, None, base, t);
        assert_eq!(none(&mut p, true), Refused::Wait(60 * S), "it grows");
        let t = t + 60 * S;
        let said = p.refused("a", true, Some(300 * S), base, t);
        assert_eq!(said, Refused::Wait(300 * S), "the site's own");
        assert_eq!(p.given_up_for("a", t), None);
        let t = t + 300 * S;
        let none = |p: &mut Pace, again: bool| p.refused("a", again, None, base, t);
        assert_eq!(none(&mut p, true), Refused::GiveUp(None));
        assert_eq!(p.given_up_for("a", t), Some(LONGEST));
        assert_eq!(p.given_up_for("b", t), None);
        assert_eq!(none(&mut p, false), Refused::GiveUp(None), "no more waits");
        // Until it answers, or a while later.
        assert_eq!(p.given_up_for("a", t + 2 * LONGEST), None);
        let later = p.refused("a", false, None, base, t + 2 * LONGEST);
        assert_eq!(later, Refused::One);
        p.answered("a");
        assert_eq!(p.given_up_for("a", t), None);
        // A day asked for: told, and nobody is held that long.
        let day = |p: &mut Pace| p.refused("c", false, Some(86_400 * S), base, t);
        assert_eq!((day(&mut p), day(&mut p)), (Refused::One, Refused::One));
        assert_eq!(day(&mut p), Refused::GiveUp(Some(86_400 * S)));
        assert_eq!(p.turn("c", t), Duration::ZERO);
    }

    #[test]
    fn a_sites_addresses_are_one_site() {
        for y in [
            "https://www.youtube.com/watch?v=1",
            "https://youtu.be/1",
            "https://m.youtube.com/watch?v=1",
        ] {
            assert_eq!(site_of(y), "youtube.com");
        }
        assert_eq!(site_of("https://www.Video.example/1"), "video.example");
    }

    #[test]
    fn retry_after_is_read_from_the_traffic() {
        assert_eq!(retry_after("header: Retry-After: 30"), Some(30 * S));
        assert_eq!(retry_after("header: retry-after: 0"), Some(Duration::ZERO));
        let date = httpdate::fmt_http_date(SystemTime::now() + 90 * S);
        let said = retry_after(&format!("header: Retry-After: {date}")).unwrap();
        assert!(said > 80 * S && said <= 90 * S, "{said:?}");
        assert_eq!(retry_after("header: Content-Length: 30"), None);
        assert_eq!(retry_after("Retry-After: 30"), None);
        // libcurl's, on the error output: what the site answered, not what it was asked.
        assert_eq!(retry_after("< retry-after: 30"), Some(30 * S));
        assert_eq!(retry_after("> retry-after: 30"), None);
    }

    #[test]
    fn libcurls_lines_are_not_yt_dlps() {
        for own in [
            "WARNING: Unable to download video subtitles for 'en': HTTP Error 429",
            "ERROR: [youtube] abc: Private video",
            "[PYI-1234:ERROR] Failed to load Python DLL",
            "yt-dlp.exe: error: no such option: --foo",
        ] {
            assert!(said_by_ytdlp(own), "{own}");
        }
        for curls in [
            "* Connected to video.example (192.0.2.1) port 443",
            "> GET /api/timedtext HTTP/2",
            "Host: video.example",
            "cookie: SID=made-up",
            "cookie: a: error: SID=made-up",
            "< set-cookie: SID=made-up",
            "",
        ] {
            assert!(!said_by_ytdlp(curls), "{curls}");
        }
    }

    #[test]
    fn automatic_lines_end_where_the_next_begins() {
        let came = "1\r\n00:00:00,080 --> 00:00:05,200 align:start\r\nthis is\r\n\r\n\
                    2\r\n00:00:03,180 --> 00:00:07,140\r\nthe talk --> here\r\n\r\n\
                    3\r\n00:00:07,140 --> 00:00:09,000\r\nand more\r\n";
        let better = without_overlaps(came).unwrap();
        assert_eq!(
            better,
            came.replace("00:00:05,200 align", "00:00:03,180 align"),
            "one time, nothing else"
        );
        assert_eq!(without_overlaps(&better), None, "nothing left to do");
        // Two at once, then a third: both go when it comes.
        let two = "1\n00:00:01,000 --> 00:00:09,000\na\n\n2\n00:00:01,000 --> 00:00:08,000\nb\n\n\
                   3\n00:00:04,000 --> 00:00:06,000\nc\n";
        let better = without_overlaps(two).unwrap();
        assert_eq!(better.matches("00:00:01,000 --> 00:00:04,000").count(), 2);
        // Out of order, or not an SRT: left alone.
        let back = "1\n00:00:05,000 --> 00:00:09,000\na\n\n2\n00:00:01,000 --> 00:00:02,000\nb\n";
        assert_eq!(without_overlaps(back), None);
        assert_eq!(without_overlaps("WEBVTT\n\nhello"), None);
    }
}
