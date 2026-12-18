//! #3345: a new window never waits for the graphics card. A download finished, its Download
//! complete opened a window of its own, and wgpu, before it makes a new window's surface, waits
//! with no time limit for every piece of work already sent to the card to finish; a card held up
//! (its driver, another program) froze MDM's window for 8 s and more. The real app, off the screens
//! (MDM_OFFSCREEN), drawing with Direct3D 12's software renderer (WARP: the work is the
//! processors', never the computer's graphics card), with a data folder of its own: about
//! [`BUSY_MS`] of work is queued on the renderer (`/show gpu-busy`, a compute shader), then
//! Download complete opens. Its window opens once the work is done, and no frame of the window
//! waits for it meanwhile.
//!
//! Windows only: WARP is Direct3D 12's. It opens windows, so it runs on request:
//! `cargo test -p mdm-app --test window_beside_gpu -- --ignored`.

#![cfg(windows)]

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_misterdownloadmanager");

/// How long the renderer is kept busy: past a freeze's first sign (the slow frame the log names
/// at 500 ms) many times over, short of the freeze report (8 s), so the test ends in time.
const BUSY_MS: u64 = 3_000;

/// The longest a frame may take meanwhile: the window's own frame waits for the card at most a
/// second (wgpu's frame timeout) and is then skipped; well short of [`BUSY_MS`].
const SLOWEST_MS: u64 = 2_000;

/// The app's and its monitor's logs so far (every file of `logs/`).
fn log(data: &Path) -> String {
    let mut all = String::new();
    if let Ok(dir) = std::fs::read_dir(data.join("logs")) {
        for f in dir.flatten() {
            all += &std::fs::read_to_string(f.path()).unwrap_or_default();
        }
    }
    all
}

/// Wait until `done` holds, failing if the app quits first or `wait` passes.
fn wait_until(app: &mut Child, data: &Path, what: &str, wait: Duration, done: impl Fn() -> bool) {
    let until = Instant::now() + wait;
    loop {
        let text = log(data);
        assert!(!text.contains("panicked"), "the app panicked:\n{text}");
        if done() {
            return;
        }
        if let Some(status) = app.try_wait().unwrap() {
            panic!("the app closed ({status}) before {what}:\n{text}");
        }
        assert!(Instant::now() < until, "no {what} after {wait:?}:\n{text}");
        // sleep-ok: the pause between two looks at the log
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A second launch with `args`: it hands them to the running app and quits.
fn second_launch(data: &Path, args: &[&str]) {
    let status = Command::new(APP)
        .args(args)
        .env("MDM_DATA_DIR", data)
        .env("MDM_OFFSCREEN", "1")
        .status()
        .unwrap();
    assert!(status.success(), "second launch {args:?}: {status}");
}

/// The milliseconds of each slow frame the log names (`a slow frame: its <part> took <ms> ms`).
fn slow_frames(text: &str) -> Vec<u64> {
    text.lines()
        .filter_map(|l| {
            let rest = l.split("a slow frame: its ").nth(1)?;
            let ms = rest.split(" took ").nth(1)?.split(" ms").next()?;
            ms.trim().parse().ok()
        })
        .collect()
}

#[test]
#[ignore = "opens the app's windows (off-screen) with Direct3D 12's WARP; run with --ignored"]
fn download_complete_does_not_wait_for_the_graphics_card() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let files = dir.path().join("Downloads");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    let done = files.join("sample.bin");
    std::fs::write(&done, b"finished").unwrap();
    let q = |p: &Path| serde_json::to_string(&p.to_string_lossy()).unwrap();
    std::fs::write(
        data.join("downloads.json"),
        format!(
            r#"{{"next_id":2,"version":2,"items":[{{"id":1,"url":"http://127.0.0.1:9/sample.bin",
            "file_name":"sample.bin","dest":{dest},"size":8,"downloaded":8,"status":"Complete",
            "category":"General","description":"","last_try":null,"error":null,"resumable":true}}],
            "settings":{{"language":"en","language_asked":true,"helpers_asked":true,
            "extension_never_ask":true,"update_check":false,"torrent_incoming":false,
            "torrent_upnp":false,"torrent_dht":false,"torrent_lsd":false,
            "category_dirs":[["General",{dir}]]}}}}"#,
            dest = q(&done),
            dir = q(&files),
        ),
    )
    .unwrap();
    let mut app = Command::new(APP)
        .current_dir(dir.path())
        .env("MDM_DATA_DIR", &data)
        .env("MDM_OFFSCREEN", "1")
        .env("MDM_RENDERER", "warp")
        .env("MDM_TEST_FRAME_STATS", "1")
        .spawn()
        .unwrap();
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wait_until(
            &mut app,
            &data,
            "first frame",
            Duration::from_secs(120),
            || log(&data).contains("first frame drawn"),
        );
        assert!(
            log(&data).contains("drawing with Direct3D 12"),
            "draws with Direct3D 12 (WARP):\n{}",
            log(&data)
        );
        second_launch(&data, &["/show", &format!("gpu-busy:{BUSY_MS}")]);
        wait_until(
            &mut app,
            &data,
            "the renderer's work queued",
            Duration::from_secs(60),
            || log(&data).contains("gpu busy:"),
        );
        let queued = Instant::now();
        second_launch(&data, &["/show", "complete"]);
        wait_until(
            &mut app,
            &data,
            "Download complete's window",
            Duration::from_secs(60),
            || log(&data).contains("window opened: complete-1"),
        );
        let opened = queued.elapsed();
        // The window thread logs a slow frame as the frame ends, before the windows it opened.
        let text = log(&data);
        let after = &text[text.find("gpu busy:").unwrap()..];
        let slow = slow_frames(after);
        eprintln!(
            "Download complete opened {} ms after the work was queued; slow frames since: \
             {slow:?}; the log since:\n{after}",
            opened.as_millis()
        );
        assert!(
            slow.iter().all(|ms| *ms < SLOWEST_MS),
            "a frame waited for the graphics card ({slow:?} ms, {SLOWEST_MS} ms at most):\n{after}"
        );
        assert!(
            !after.contains("stopped responding"),
            "a freeze while the card was busy:\n{after}"
        );
        // It waited for the card, and opened once the card was done (not at the wait's end).
        assert!(
            after.contains("a new window waits for the graphics card"),
            "Download complete waited for the card:\n{after}"
        );
        assert!(
            after.contains("a new window opens: the graphics card finished"),
            "Download complete opened once the card was done:\n{after}"
        );
    }));
    second_launch(&data, &["/exit"]);
    let until = Instant::now() + Duration::from_secs(60);
    while app.try_wait().unwrap().is_none() && Instant::now() < until {
        // sleep-ok: the pause between two looks at the app's exit
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = app.kill();
    if let Err(e) = ended {
        std::panic::resume_unwind(e);
    }
}
