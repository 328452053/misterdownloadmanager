//! Thousands of downloads deleted with their files, and MDM ended in the middle of it: their rows
//! are off the list by then, so the files left on the disk were nobody's any more. The real app,
//! headless, with a data folder and a download folder of its own: killed as soon as its list is
//! saved without the rows, then started again. The next start deletes the rest, and nothing else.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const APP: &str = env!("CARGO_BIN_EXE_misterdownloadmanager");
const MANY: usize = 3_000;
/// A deadlock breaker for waits on the app, never the time a check is about.
const STUCK: Duration = Duration::from_secs(120);

/// A program ended with the test, whatever happens.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn app(data: &Path) -> Command {
    let mut c = Command::new(APP);
    c.env("MDM_DATA_DIR", data)
        .env("MDM_REMOTE", "off")
        .env("MDM_LOOPBACK_ONLY", "1")
        .env("MDM_OFFSCREEN", "1")
        .stdout(Stdio::null());
    c
}

fn headless(data: &Path, downloads: &Path) -> Running {
    let mut c = app(data);
    c.args(["--headless", "--data"])
        .arg(data)
        .arg("--downloads")
        .arg(downloads);
    Running(c.spawn().unwrap())
}

fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// `what` until it holds, looked at often; whether it did within `most`.
fn until(most: Duration, mut what: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + most;
    while !what() {
        if Instant::now() > end {
            return false;
        }
        // sleep-ok: a poll interval
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

#[test]
fn files_left_by_an_end_in_the_middle_of_a_delete_go_at_the_next_start() {
    let root = tempfile::tempdir().unwrap();
    let (data, downloads) = (root.path().join("data"), root.path().join("downloads"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&downloads).unwrap();
    let items: Vec<serde_json::Value> = (1..=MANY)
        .map(|id| {
            let name = format!("Lesson {id:05} of a long course.mp4");
            std::fs::write(downloads.join(&name), b"downloaded").unwrap();
            serde_json::json!({
                "id": id, "url": format!("http://127.0.0.1:9/{id}"), "file_name": name,
                "dest": downloads.join(&name), "size": 10, "downloaded": 10, "status": "Complete",
                "category": "Video", "description": "", "last_try": "2026-12-20 10:00:00",
                "error": null, "resumable": true, "video": { "selector": "best" },
            })
        })
        .collect();
    std::fs::write(downloads.join("notes.txt"), b"the person's").unwrap();
    let settings = serde_json::json!({
        "update_check": false, "helpers_asked": true, "language_asked": true,
        "extension_never_ask": true, "automation_api": true, "delete_for_good": true,
        "torrent_dht": false, "torrent_lsd": false, "torrent_upnp": false,
        "torrent_incoming": false,
    });
    let list = data.join("downloads.json");
    let whole = serde_json::json!({
        "next_id": MANY + 1, "items": items, "version": 2, "settings": settings,
    });
    std::fs::write(&list, whole.to_string()).unwrap();
    let rows = || -> Option<usize> {
        let list: serde_json::Value = serde_json::from_slice(&std::fs::read(&list).ok()?).ok()?;
        Some(list["items"].as_array()?.len())
    };

    let first = headless(&data, &downloads);
    // It answers once it has started: asked again until then.
    let deleted = until(STUCK, || {
        let mut ask = app(&data);
        ask.args(["--cli", "delete"])
            .args((1..=MANY).map(|id| id.to_string()))
            .stderr(Stdio::null());
        ask.status().unwrap().success()
    });
    assert!(deleted, "the delete never reached the app");
    assert!(until(STUCK, || rows() == Some(0)), "rows: {:?}", rows());
    drop(first);
    let at_the_end = names(&downloads).len() - 1;

    // One of those left is given to another file meanwhile.
    let taken = (names(&downloads).into_iter()).rfind(|n| n.ends_with(".mp4"));
    let mut stays = BTreeSet::from(["notes.txt".to_owned()]);
    if let Some(name) = taken {
        std::fs::remove_file(downloads.join(&name)).unwrap();
        std::fs::write(downloads.join(&name), b"the person's own").unwrap();
        stays.insert(name);
    }
    let second = headless(&data, &downloads);
    until(Duration::from_secs(60), || names(&downloads) == stays);
    drop(second);
    let left = names(&downloads);
    assert!(
        left == stays,
        "of {MANY} deleted downloads' files, {at_the_end} were left as MDM ended and {} after its \
         next start",
        left.difference(&stays).count()
    );
}
