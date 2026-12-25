//! Whether a helper still works, for how long it may run ([`crate::proc::look_up`], #2736): on a
//! slow phone with a slow connection, yt-dlp reads YouTube's pages and runs their JavaScript for
//! longer than a look-up's usual time, and was stopped in the middle of it.
//!
//! Read from `/proc`, on Linux and Android: the processor time of the helper's process group
//! (yt-dlp and the JavaScript runtime it starts) and how often its processes woke from a wait
//! (each piece of an answer that arrives wakes it). Windows and macOS have no such figures for a
//! whole group without system calls of their own: a look-up there keeps its usual time.

use std::time::{Duration, Instant};

/// Whether this system says if a helper still works ([`done_by`]).
pub const KNOWN: bool = cfg!(any(target_os = "linux", target_os = "android"));

/// How long a helper may do nothing at all and still count as working: longer than yt-dlp waits
/// for one server (`--socket-timeout`, 20 s of its own), as it does nothing in that wait.
const STILL: Duration = Duration::from_secs(30);

/// How often what a helper has done is read.
const READ_EVERY: Duration = Duration::from_secs(1);

/// How long a helper may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// It is stopped then, unless it still works.
    pub time: Duration,
    /// It is stopped then, working or not.
    pub most: Duration,
    /// How long it may do nothing before it no longer counts as working.
    still: Duration,
}

impl Limit {
    /// `time`, whatever it does.
    pub fn fixed(time: Duration) -> Limit {
        Limit {
            time,
            most: time,
            still: STILL,
        }
    }

    /// `time`, and up to `most` while it still works (where the system says so, [`KNOWN`]).
    pub fn while_working(time: Duration, most: Duration) -> Limit {
        Limit {
            time,
            most: most.max(time),
            still: STILL,
        }
    }
}

/// A running helper's time.
pub struct Watch {
    limit: Limit,
    began: Instant,
    /// What it had done at the last look, and when that last changed.
    done: Option<u64>,
    moved: Option<Instant>,
    looked: Option<Instant>,
    /// It ran past its time and still worked: said in the log once.
    told: bool,
}

impl Watch {
    pub fn new(limit: Limit) -> Watch {
        Watch {
            limit,
            began: Instant::now(),
            done: None,
            moved: None,
            looked: None,
            told: false,
        }
    }

    /// Whether its time is over. `done` reads what the helper has done so far ([`done_by`]);
    /// it is asked only from shortly before the usual time on, once a second at most.
    pub fn over(&mut self, name: &str, done: impl FnOnce() -> Option<u64>) -> bool {
        self.over_at(Instant::now(), name, done)
    }

    fn over_at(&mut self, now: Instant, name: &str, done: impl FnOnce() -> Option<u64>) -> bool {
        let ran = now.saturating_duration_since(self.began);
        if ran >= self.limit.most {
            return true;
        }
        if ran + self.limit.still >= self.limit.time
            && self.looked.is_none_or(|at| now >= at + READ_EVERY)
        {
            self.looked = Some(now);
            let read = done();
            if read.is_some() && read != self.done {
                self.moved = Some(now);
            }
            self.done = read;
        }
        if ran < self.limit.time {
            return false;
        }
        let works = self.done.is_some() && self.moved.is_some_and(|at| now < at + self.limit.still);
        if works && !self.told {
            self.told = true;
            tracing::info!(
                "{name} still works after {} s: given up to {} s",
                ran.as_secs(),
                self.limit.most.as_secs()
            );
        }
        !works
    }
}

/// What the processes of group `group` have done so far, as a figure that changes while they
/// work: their processor time and their wake-ups. None where the system doesn't say, or none of
/// them runs.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn done_by(group: u32) -> Option<u64> {
    let mut sum = None;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = entry.file_name();
        if !name
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let read = |what: &str| std::fs::read_to_string(entry.path().join(what)).ok();
        let Some((of, time)) = read("stat").as_deref().and_then(group_and_time) else {
            continue;
        };
        if of == group {
            let woke = read("status").as_deref().and_then(wake_ups).unwrap_or(0);
            sum = Some(sum.unwrap_or(0u64).wrapping_add(time).wrapping_add(woke));
        }
    }
    sum
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn done_by(_group: u32) -> Option<u64> {
    None
}

/// The process group and the processor time (user and system, in clock ticks) of a
/// `/proc/<pid>/stat` line. The program's name, in parentheses, may hold spaces and parentheses.
#[cfg(any(target_os = "linux", target_os = "android", test))]
fn group_and_time(stat: &str) -> Option<(u32, u64)> {
    // After the name: state, parent, group, ..., user time (12th) and system time (13th).
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let ticks = |at: usize| fields.get(at)?.parse::<u64>().ok();
    Some((fields.get(2)?.parse().ok()?, ticks(11)? + ticks(12)?))
}

/// How often the process of a `/proc/<pid>/status` woke from a wait.
#[cfg(any(target_os = "linux", target_os = "android", test))]
fn wake_ups(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// When `watch` ends a helper that has done `done(second)` at each second.
    fn ended_after(limit: Limit, done: impl Fn(u64) -> Option<u64>) -> u64 {
        let mut watch = Watch::new(limit);
        let began = watch.began;
        (0..10_000)
            .find(|s| watch.over_at(began + S * *s as u32, "stand-in", || done(*s)))
            .expect("it ends")
    }

    /// #2736: a look-up that still works past its usual time goes on; one that does nothing
    /// any more, or that no figure is known for, ends at its usual time; and none runs for ever.
    #[test]
    fn a_working_helper_gets_longer_and_a_stuck_one_does_not() {
        let limit = Limit::while_working(90 * S, 300 * S);
        // Works all along.
        assert_eq!(ended_after(limit, Some), 300);
        // Stopped working long before its usual time.
        assert_eq!(ended_after(limit, |s| Some(s.min(40))), 90);
        // Its connection stops moving later: 30 s after its last sign.
        assert_eq!(ended_after(limit, |s| Some(s.min(150))), 180);
        // One wait for a server (20 s) in the middle doesn't end it.
        assert_eq!(
            ended_after(limit, |s| Some(if (80..100).contains(&s) { 80 } else { s })),
            300
        );
        // No figures here (Windows, macOS): its usual time.
        assert_eq!(ended_after(limit, |_| None), 90);
        // A limit that is no longer than its time.
        assert_eq!(ended_after(Limit::fixed(20 * S), Some), 20);
    }

    /// Whatever a helper does, it ends between its usual time and the most it may take.
    #[test]
    fn every_helper_ends_within_its_limits() {
        // A small generator of its own: the same runs each time.
        let mut seed = 0x2736_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..200 {
            let (time, more) = (next() % 120 + 1, next() % 300);
            let works: Vec<bool> = (0..600).map(|_| next().is_multiple_of(40)).collect();
            let done = |s: u64| Some(works.iter().take(s as usize).filter(|w| **w).count() as u64);
            let limit = Limit::while_working(S * time as u32, S * (time + more) as u32);
            let end = ended_after(limit, done);
            assert!(
                (time..=time + more).contains(&end),
                "{limit:?} ended after {end} s"
            );
        }
    }

    #[test]
    fn a_process_group_and_its_time_are_read_from_its_stat_line() {
        let stat = "4321 (lib) (py thon.so) S 77 4300 4300 0 -1 4194560 900 0 3 0 250 31 0 0 20 0 2 0 99 1 1";
        assert_eq!(group_and_time(stat), Some((4300, 281)));
        assert_eq!(group_and_time("4321 (python) S 77"), None);
        assert_eq!(
            wake_ups(
                "Name:\tpython\nvoluntary_ctxt_switches:\t412\nnonvoluntary_ctxt_switches:\t9\n"
            ),
            Some(412)
        );
        assert_eq!(wake_ups("Name:\tpython\n"), None);
    }
}
