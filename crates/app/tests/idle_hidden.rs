//! #3538: MDM hidden in the notification area with nothing to do lets the computer rest. Its
//! clock ran twice a second there, for nothing; now it looks every 10 s (`App::hidden_tick`).
//! The real app, off the screens (MDM_OFFSCREEN), with a data folder of its own and its tray
//! icon (MDM_TEST_TRAY: off-screen copies have none otherwise), hidden there (`/show tray`, no
//! input), an empty list: the window thread's stretches (MDM_TEST_FRAME_STATS's count, every
//! 10 s) stay a handful per 10 s, where they were 20.
//!
//! It opens windows, which needs OpenGL or Direct3D, so it runs on request:
//! `cargo test -p mdm-app --test idle_hidden -- --ignored`.

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_misterdownloadmanager");

/// The app's log so far (every file of `logs/`).
fn log(data: &Path) -> String {
    let mut all = String::new();
    if let Ok(dir) = std::fs::read_dir(data.join("logs")) {
        for f in dir.flatten() {
            all += &std::fs::read_to_string(f.path()).unwrap_or_default();
        }
    }
    all
}

fn env<'a>(cmd: &'a mut Command, data: &Path) -> &'a mut Command {
    cmd.env("MDM_DATA_DIR", data)
        .env("MDM_OFFSCREEN", "1")
        .env("MDM_TEST_FRAME_STATS", "1")
        .env("MDM_TEST_TRAY", "1")
        .env("MDM_TEST_TRAY_VISIBLE", "1")
}

/// Wait until `done` holds, failing if the app quits first or `wait` passes.
fn wait_until(
    app: &mut Child,
    data: &Path,
    what: &str,
    wait: Duration,
    done: impl Fn(&str) -> bool,
) {
    let until = Instant::now() + wait;
    loop {
        let text = log(data);
        assert!(!text.contains("panic"), "the app panicked:\n{text}");
        if done(&text) {
            return;
        }
        if let Some(status) = app.try_wait().unwrap() {
            panic!("the app closed ({status}) before {what}:\n{text}");
        }
        assert!(Instant::now() < until, "no {what} after {wait:?}:\n{text}");
        // sleep-ok: polling the app's log for a line, bounded by `wait`
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The stretches of each "frame stats" line after the first `skip` ones.
fn stretches(text: &str, after: usize) -> Vec<u64> {
    text.lines()
        .filter_map(|l| l.split("frame stats: ").nth(1))
        .skip(after)
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .collect()
}

#[test]
#[ignore = "opens the app's windows (off-screen): needs OpenGL or Direct3D; run with --ignored"]
fn an_idle_hidden_app_rests() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let list = serde_json::json!({
        "version": 2, "next_id": 1, "items": [],
        "settings": {
            "language": "en", "language_asked": true, "helpers_asked": true,
            "extension_never_ask": true, "update_check": false,
            "torrent_dht": false, "torrent_lsd": false, "torrent_upnp": false,
            "torrent_incoming": false,
        },
    });
    std::fs::write(data.join("downloads.json"), list.to_string()).unwrap();
    let mut app = env(&mut Command::new(APP), &data).spawn().unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let wait = Duration::from_secs(60);
        wait_until(&mut app, &data, "main window", wait, |t| {
            t.contains("window opened: main")
        });
        let status = env(Command::new(APP).args(["/show", "tray"]), &data)
            .status()
            .unwrap();
        assert!(status.success(), "/show tray: {status}");
        wait_until(&mut app, &data, "the window hidden", wait, |t| {
            t.contains("hidden in the notification area")
        });
        // The stats lines from the one after the hiding: whole 10 s spans hidden.
        let before = stretches(&log(&data), 0).len() + 1;
        wait_until(&mut app, &data, "two spans of 10 s hidden", wait, |t| {
            stretches(t, before).len() >= 2
        });
        let counts = stretches(&log(&data), before);
        println!("hidden and idle, stretches per 10 s: {counts:?}");
        assert!(
            counts.iter().all(|&n| n <= 6),
            "hidden and idle, the window thread ran {counts:?} stretches per 10 s"
        );
    }));
    let _ = env(Command::new(APP).arg("/exit"), &data).status();
    let until = Instant::now() + Duration::from_secs(15);
    while app.try_wait().unwrap().is_none() && Instant::now() < until {
        // sleep-ok: waiting for the app to exit, bounded by 15 s
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = app.kill();
    let _ = app.wait();
    if let Err(e) = outcome {
        std::panic::resume_unwind(e);
    }
}
