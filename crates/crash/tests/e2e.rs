//! A real freeze, panic and crash, end to end on each system: examples/crashy.rs does it, its
//! monitor writes the minidump, reads it with the example's own debug info, and the report names
//! the function where it happened.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// crashy's program name.
const CRASHY: &str = if cfg!(windows) {
    "crashy.exe"
} else {
    "crashy"
};

/// examples/crashy, which `cargo test -p mdm-crash` builds with the tests, from `test`, this
/// test's program. Cargo copies it to the profile's folder (target/debug/examples), which holds
/// the test's program too: in deps/ up to Cargo 1.99, in build/mdm-crash/<hash>/out/ from Cargo
/// 1.100 (#934). With a build folder of its own (Cargo's `build-dir`) that copy is in the target
/// folder only; crashy's own program is then beside the test's, in
/// build/mdm-crash/<another hash>/out/ (the newest, if there are several).
fn find_crashy(test: &Path) -> Option<PathBuf> {
    let copied = test
        .ancestors()
        .map(|dir| dir.join("examples").join(CRASHY))
        .find(|p| p.is_file());
    copied.or_else(|| {
        let built = test.parent()?.parent()?.parent()?;
        std::fs::read_dir(built)
            .ok()?
            .flatten()
            .map(|d| d.path().join("out").join(CRASHY))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .max()
            .map(|(_, p)| p)
    })
}

fn crashy() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    find_crashy(&test).unwrap_or_else(|| {
        panic!(
            "examples/crashy is built with the tests (cargo test -p mdm-crash); none found from {}",
            test.display()
        )
    })
}

/// #934: crashy is found where each Cargo puts it, whichever Cargo runs this.
#[test]
fn crashy_is_found_in_each_layout() {
    let root = tempfile::tempdir().unwrap();
    let file = |rel: &str| {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"").unwrap();
        p
    };
    let crashy = |dir: &str| root.path().join(dir).join(CRASHY);
    // Cargo 1.99 and before.
    let test = file("old/debug/deps/e2e-1a2b");
    file(&format!("old/debug/examples/{CRASHY}"));
    assert_eq!(find_crashy(&test), Some(crashy("old/debug/examples")));
    // Cargo 1.100: the copy in examples/ first.
    let test = file("new/debug/build/mdm-crash/1a2b/out/e2e-1a2b");
    file(&format!("new/debug/build/mdm-crash/3c4d/out/{CRASHY}"));
    file(&format!("new/debug/examples/{CRASHY}"));
    assert_eq!(find_crashy(&test), Some(crashy("new/debug/examples")));
    // A build folder of its own: the newest beside the test.
    let test = file("build/debug/build/mdm-crash/1a2b/out/e2e-1a2b");
    let old = file(&format!("build/debug/build/mdm-crash/5e6f/out/{CRASHY}"));
    let earlier = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(earlier)
        .unwrap();
    file(&format!("build/debug/build/mdm-crash/3c4d/out/{CRASHY}"));
    assert_eq!(
        find_crashy(&test),
        Some(crashy("build/debug/build/mdm-crash/3c4d/out"))
    );
    // None at all: said, not a wrong path.
    assert_eq!(find_crashy(&file("none/debug/deps/e2e-1a2b")), None);
}

/// Run crashy in `mode` and wait (up to 90 s: reading the dump's symbols takes a while in a
/// debug build) for its report.
fn report(mode: &str) -> String {
    report_with(mode, None)
}

/// [`report`], its monitor listening `late` after it starts when given.
fn report_with(mode: &str, late: Option<Duration>) -> String {
    report_env(mode, late, &[])
}

/// [`report_with`], crashy and its monitor started with `env`.
fn report_env(mode: &str, late: Option<Duration>, env: &[(&str, &str)]) -> String {
    reports_env(mode, late, env, 1).remove(0)
}

/// The program, ended and reaped however the test leaves (a failed assert too).
struct Running(std::process::Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What crashy's monitor prints when it is still there long after crashy
/// (examples/crashy.rs `LEFT_BEHIND`).
const LEFT_BEHIND: &str = "the monitor was left behind";

/// Run crashy in `mode` until both it and its monitor have ended: what they printed, and the
/// reports the monitor left, oldest first. Both hold crashy's standard output, which ends with
/// the last of them; a monitor that stays says so there ([`LEFT_BEHIND`]) and is ended.
fn run_to_the_end(mode: &str, env: &[(&str, &str)]) -> (String, Vec<String>) {
    let data = tempfile::tempdir().unwrap();
    let mut cmd = Command::new(crashy());
    cmd.arg(mode).arg(data.path()).stdout(Stdio::piped());
    cmd.envs(env.iter().copied());
    let mut child = Running(
        cmd.spawn()
            .expect("examples/crashy is built with the tests"),
    );
    let mut out = child.0.stdout.take().unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut printed = String::new();
        let read = out.read_to_string(&mut printed);
        let _ = tell.send(read.map(|_| printed));
    });
    // The limit is for a crashy that never ends; a monitor that doesn't is ended sooner.
    let printed = told
        .recv_timeout(Duration::from_secs(300))
        .unwrap_or_else(|_| panic!("crashy {mode} never ended"))
        .unwrap();
    let mut txt: Vec<PathBuf> = std::fs::read_dir(data.path().join("crashes"))
        .map(|dir| dir.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    txt.retain(|p| p.extension().is_some_and(|x| x == "txt"));
    // Named by their time: the oldest first.
    txt.sort();
    let reports = txt
        .iter()
        .map(|t| std::fs::read_to_string(t).unwrap())
        .collect();
    (printed, reports)
}

/// Run crashy in `mode` and wait (up to 90 s) for `count` reports, oldest first.
fn reports_env(
    mode: &str,
    late: Option<Duration>,
    env: &[(&str, &str)],
    count: usize,
) -> Vec<String> {
    let data = tempfile::tempdir().unwrap();
    let mut cmd = Command::new(crashy());
    cmd.arg(mode).arg(data.path());
    if let Some(late) = late {
        cmd.env("CRASHY_MONITOR_LATE_MS", late.as_millis().to_string());
    }
    cmd.envs(env.iter().copied());
    let _child = Running(
        cmd.spawn()
            .expect("examples/crashy is built with the tests"),
    );
    let crashes = data.path().join("crashes");
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let mut txt: Vec<PathBuf> = std::fs::read_dir(&crashes)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x == "txt"))
                    .collect()
            })
            .unwrap_or_default();
        if txt.len() >= count {
            // Written in one go after the dump was read; give the write a moment.
            std::thread::sleep(Duration::from_millis(300));
            // Named by their time: the oldest first.
            txt.sort();
            return txt
                .iter()
                .map(|t| std::fs::read_to_string(t).unwrap())
                .collect();
        }
        if Instant::now() > deadline {
            panic!(
                "{} of {count} reports for {mode} in {}",
                txt.len(),
                crashes.display()
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The report names the functions from the program's own debug info where that is read: x86-64
/// and ARM64 (analyze.rs). A 32-bit program's report has their addresses until the release's
/// symbols are fetched; it is still written, with its signature.
const NAMED: bool = cfg!(any(target_arch = "x86_64", target_arch = "aarch64"));

/// The signature `want` where functions are named, else one of the same kind.
fn signed(r: &str, want: &str) -> bool {
    if NAMED {
        r.contains(want)
    } else {
        // "Signature: freeze …": the kind, wherever the addresses lead.
        r.contains(want.split(" in ").next().unwrap_or(want))
    }
}

#[test]
fn a_freeze_reports_the_frozen_function() {
    let r = report("freeze");
    assert!(r.contains("The window stopped responding"), "{r}");
    assert!(!NAMED || r.contains("crashy_frozen_here"), "{r}");
    assert!(
        signed(&r, "Signature: freeze in crashy::crashy_frozen_here"),
        "{r}"
    );
}

#[test]
fn a_panic_reports_its_message_and_function() {
    let r = report("panic");
    assert!(r.contains("crashy: a test panic"), "{r}");
    assert!(
        signed(&r, "Signature: panic in crashy::crashy_panics_here"),
        "{r}"
    );
}

#[test]
fn a_native_crash_reports_where_it_crashed() {
    let r = report("crash");
    assert!(r.contains("Description: MDM crashed"), "{r}");
    assert!(
        signed(&r, "Signature: crash in crashy::crashy_crashes_here"),
        "{r}"
    );
}

/// A crash on another thread than the main one is reported too: each thread has an alternate
/// signal stack of its own (#1239).
#[test]
fn a_native_crash_on_a_thread_reports_where_it_crashed() {
    let r = report("thread-crash");
    assert!(r.contains("Description: MDM crashed"), "{r}");
    assert!(
        signed(&r, "Signature: crash in crashy::crashy_crashes_here"),
        "{r}"
    );
}

/// A monitor that listens only after the window thread's first try (half a second) is still
/// connected to, from beside the window, and the panic is reported. (The first try's end gave
/// the monitor up, and the session went without crash reports.)
#[test]
fn a_panic_is_reported_when_the_monitor_is_slow_to_start() {
    let r = report_with("panic", Some(Duration::from_millis(1500)));
    assert!(r.contains("crashy: a test panic"), "{r}");
    assert!(
        signed(&r, "Signature: panic in crashy::crashy_panics_here"),
        "{r}"
    );
}

/// A freeze the app lives through doesn't end the watch (#3407): the window answers again, and
/// the crash that comes later is reported too. (The monitor left with the freeze's dump, and
/// nothing after it was reported for the rest of the session.)
#[test]
fn a_crash_after_a_freeze_the_app_lived_through_is_reported() {
    freeze_then_crash(&[]);
}

fn freeze_then_crash(env: &[(&str, &str)]) {
    let all = reports_env("freeze-crash", None, env, 2);
    let of = |what: &str| {
        all.iter()
            .find(|r| r.contains(what))
            .unwrap_or_else(|| panic!("no report with {what:?}: {all:#?}"))
    };
    let freeze = of("Signature: freeze");
    assert!(freeze.contains("The window stopped responding"), "{freeze}");
    let crash = of("Signature: crash");
    assert!(crash.contains("Description: MDM crashed"), "{crash}");
    assert!(
        signed(crash, "Signature: crash in crashy::crashy_crashes_here"),
        "{crash}"
    );
}

/// #3407: the monitor stays for what comes after a freeze, and still ends with the app: when it
/// crashes later, and when it closes normally. By then every report is written.
#[test]
fn the_monitor_ends_with_the_app_after_a_freeze() {
    monitor_ends(&[]);
}

fn monitor_ends(env: &[(&str, &str)]) {
    for (mode, want) in [
        (
            "freeze-crash",
            &["Signature: freeze", "Signature: crash"][..],
        ),
        ("freeze", &["Signature: freeze"][..]),
    ] {
        let (printed, reports) = run_to_the_end(mode, env);
        assert!(!printed.contains(LEFT_BEHIND), "{mode}: {printed}");
        assert_eq!(reports.len(), want.len(), "{mode}: {reports:#?}");
        for signature in want {
            assert!(
                reports.iter().any(|r| r.contains(signature)),
                "{mode}: no {signature:?} in {reports:#?}"
            );
        }
    }
}

/// The check above finds a monitor that stays: one told to.
#[test]
fn a_monitor_that_stays_is_found() {
    let env = [
        ("CRASHY_MONITOR_STAYS", "1"),
        ("CRASHY_LEFT_AFTER_MS", "1000"),
    ];
    let (printed, _) = run_to_the_end("freeze", &env);
    assert!(printed.contains(LEFT_BEHIND), "not found: {printed:?}");
}

/// Where Windows has no Unix domain sockets (Windows 7 and 8.x, Windows 10 before 1803: #2649)
/// the app and its monitor meet on 127.0.0.1: a crash, a panic and a freeze are reported over it
/// as over the socket. (`MDM_TEST_CRASH_LOOPBACK=1` takes that way here; the Windows 7 build
/// always does.)
#[cfg(windows)]
const LOOPBACK: &[(&str, &str)] = &[("MDM_TEST_CRASH_LOOPBACK", "1")];

#[cfg(windows)]
#[test]
fn a_native_crash_is_reported_over_loopback() {
    let r = report_env("crash", None, LOOPBACK);
    assert!(r.contains("Description: MDM crashed"), "{r}");
    assert!(
        signed(&r, "Signature: crash in crashy::crashy_crashes_here"),
        "{r}"
    );
}

#[cfg(windows)]
#[test]
fn a_panic_is_reported_over_loopback_when_the_monitor_is_slow_to_start() {
    let r = report_env("panic", Some(Duration::from_millis(1500)), LOOPBACK);
    assert!(r.contains("crashy: a test panic"), "{r}");
    assert!(
        signed(&r, "Signature: panic in crashy::crashy_panics_here"),
        "{r}"
    );
}

#[cfg(windows)]
#[test]
fn a_freeze_is_reported_over_loopback() {
    let r = report_env("freeze", None, LOOPBACK);
    assert!(r.contains("The window stopped responding"), "{r}");
    assert!(
        signed(&r, "Signature: freeze in crashy::crashy_frozen_here"),
        "{r}"
    );
}

#[cfg(windows)]
#[test]
fn a_crash_after_a_freeze_the_app_lived_through_is_reported_over_loopback() {
    freeze_then_crash(LOOPBACK);
}

#[cfg(windows)]
#[test]
fn the_monitor_ends_with_the_app_after_a_freeze_over_loopback() {
    monitor_ends(LOOPBACK);
}
