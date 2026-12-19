//! #3308 (gathered in #2732): a finished torrent whose file was deleted while MDM was closed is
//! not shared again when MDM starts with "Keep sharing torrents after they finish" on, and
//! nothing fetches the file again unseen. Before, sharing made the deleted file again, empty,
//! and the engine downloaded it out of sight (the list still said Complete, so Stop had
//! nothing to stop). And one whose file changed in place (still MDM's own, so shared again)
//! and needs pieces again is stopped by the list instead of fetching them unseen.
//!
//! The real app, off the screens, with a data folder and a download folder of its own, and a
//! seeder of the test's own on 127.0.0.1 (MDM_LAB_PEERS; no DHT, no trackers, no local peers).
//! It opens windows, which needs OpenGL or Direct3D, so it runs on request:
//! `cargo test -p mdm-app --test finished_torrent_files_gone -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use mdm_torrent::{Config, Phase, Torrents, librqbit};

const NAME: &str = "Demo Pack";

/// The app under test: this build's, or another build given by `MDM_TEST_APP` (the same check
/// against a build from before a fix, to see it fail there).
fn app_exe() -> String {
    std::env::var("MDM_TEST_APP")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_misterdownloadmanager").to_owned())
}

fn log(data: &Path) -> String {
    std::fs::read_to_string(data.join("logs").join("mdm.log")).unwrap_or_default()
}

/// Pseudo-random bytes (xorshift), so no two pieces are alike.
fn write_file(path: &Path, len: usize, seed: u64) {
    let mut x = seed | 1;
    let mut bytes = Vec::with_capacity(len + 8);
    while bytes.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    bytes.truncate(len);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A torrent of two files in `seed`, seeded on 127.0.0.1 by a session of its own: the
/// torrent's bytes, its info hash, the seeder's address and the session (kept alive).
async fn seeder(root: &Path, seed: &Path) -> (Vec<u8>, String, String, Torrents) {
    let data = seed.join(NAME);
    write_file(&data.join("big.bin"), 3 << 20, 0x9E37_79B9_7F4A_7C15);
    write_file(&data.join("small.bin"), 300 << 10, 0x2545_F491_4F6C_DD1D);
    let spawner = librqbit::spawn_utils::BlockingSpawner::new(2);
    let made = librqbit::create_torrent(
        &data,
        librqbit::CreateTorrentOptions {
            name: Some(NAME),
            trackers: Vec::new(),
            piece_length: Some(64 << 10),
        },
        &spawner,
    )
    .await
    .expect("torrent made");
    let torrent = made.as_bytes().expect("torrent written").to_vec();
    let t = Torrents::start(Config {
        dht: false,
        upnp: false,
        lsd: false,
        offline: true,
        require_authorization: false,
        ..Config::new(root.join("seeder"))
    })
    .await
    .expect("seeder started");
    let hash = t
        .add(&torrent, &data, None, Vec::new(), false)
        .await
        .expect("seeding");
    let until = Instant::now() + Duration::from_secs(60);
    while t.stats(&hash).expect("listed").phase != Phase::Finished {
        assert!(Instant::now() < until, "the seeder never checked its files");
        // sleep-ok: a poll interval while the seeder checks its files.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let addr = t.listen_addr().expect("listening");
    assert!(addr.ip().is_loopback(), "the seeder listens on {addr}");
    (torrent, hash, addr.to_string(), t)
}

/// MDM's data folder with the finished torrent in its list (and its kept .torrent), shared
/// after finishing ("Keep sharing", answered yes); the torrent's folder holds its files as
/// MDM left them, then without `big.bin`, deleted while MDM was closed.
fn finished_list(data: &Path, dl: &Path, seed: &Path, torrent: &[u8], hash: &str) -> PathBuf {
    let folder = dl.join(NAME);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(seed.join(NAME).join("small.bin"), folder.join("small.bin")).unwrap();
    let files = data.join("torrents").join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join(format!("{hash}.torrent")), torrent).unwrap();
    let total = (3 << 20) + (300 << 10);
    let item = serde_json::json!({
        "id": 1, "url": format!("magnet:?xt=urn:btih:{hash}&dn=Demo+Pack"), "file_name": NAME,
        "dest": folder, "size": total, "downloaded": total, "status": "Complete",
        "category": "Torrents", "description": "", "last_try": null, "error": null,
        "resumable": null,
        "torrent": { "hash": hash, "files": null, "folder": folder },
    });
    // No update check, no first-start questions; the torrent engine stays on this computer.
    let settings = serde_json::json!({
        "language": "en", "update_check": false, "helpers_asked": true, "language_asked": true,
        "extension_never_ask": true, "clipboard_autostart": false,
        "torrent_dht": false, "torrent_lsd": false, "torrent_upnp": false,
        "torrent_incoming": false, "torrent_keep_sharing": true, "torrent_share_asked": true,
    });
    std::fs::write(
        data.join("downloads.json"),
        serde_json::json!({ "next_id": 2, "items": [item], "version": 2, "settings": settings })
            .to_string(),
    )
    .unwrap();
    folder.join("big.bin")
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens windows; run on request"]
async fn a_finished_torrents_deleted_file_is_not_fetched_again_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (data, dl, seed) = (root.join("data"), root.join("dl"), root.join("seed"));
    for d in [&data, &dl, &seed] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (torrent, hash, peer, _seeding) = seeder(root, &seed).await;
    let deleted = finished_list(&data, &dl, &seed, &torrent, &hash);
    let mut app = Command::new(app_exe())
        .env("MDM_DATA_DIR", &data)
        .env("MDM_OFFSCREEN", "1")
        .env("MDM_DOWNLOADS", &dl)
        .env("MDM_LAB_PEERS", &peer)
        .spawn()
        .unwrap();
    // Sharing at start waits for the connection to be known; it ends in either outcome, and
    // the test waits for the first one (no fixed sleep): the file made again, or MDM saying it
    // left the torrent unshared.
    let refused = format!("torrents: {hash} is not shared again");
    let outcome = tokio::task::spawn_blocking({
        let (data, deleted, refused) = (data.clone(), deleted.clone(), refused.clone());
        move || {
            let until = Instant::now() + Duration::from_secs(120);
            loop {
                if deleted.exists() {
                    // What the engine does with it next, for the failure's message only.
                    // sleep-ok: the test has already failed here; this only reports more.
                    std::thread::sleep(Duration::from_secs(3));
                    let len = std::fs::metadata(&deleted).map_or(0, |m| m.len());
                    return Err(format!(
                        "the deleted file was made again ({len} bytes of it there 3 s later):\n{}",
                        log(&data)
                    ));
                }
                if log(&data).contains(&refused) {
                    return Ok(log(&data));
                }
                if Instant::now() > until {
                    return Err(format!(
                        "neither shared nor refused in 120 s:\n{}",
                        log(&data)
                    ));
                }
                // sleep-ok: a poll interval.
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    })
    .await
    .unwrap();
    // A few seconds more: nothing makes it later either (a retry, another sharing path).
    if outcome.is_ok() {
        // sleep-ok: the point of the check: nothing makes the file in the seconds after either.
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    let gone_still = !deleted.exists();
    let _ = Command::new(app_exe())
        .args(["/exit"])
        .env("MDM_DATA_DIR", &data)
        .env("MDM_OFFSCREEN", "1")
        .status();
    let _ = app.wait();
    let log = outcome.unwrap_or_else(|e| panic!("{e}"));
    assert!(gone_still, "the deleted file was made later:\n{log}");
    let line = log
        .lines()
        .find(|l| l.contains(&refused))
        .unwrap_or_default();
    println!("{line}");
}

/// A finished torrent whose file was cut short while MDM was closed (the same file, changed in
/// place: it is still the one MDM made, so it is shared again) needs pieces again. It must not
/// fetch them under a row that says Complete, where Stop finds nothing running: the list stops
/// it and says so (#3308).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens windows; run on request"]
async fn a_finished_torrent_missing_pieces_is_stopped_not_fetched_unseen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (data, dl, seed) = (root.join("data"), root.join("dl"), root.join("seed"));
    for d in [&data, &dl, &seed] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (torrent, hash, peer, _seeding) = seeder(root, &seed).await;
    let changed = finished_list(&data, &dl, &seed, &torrent, &hash);
    // MDM's file, then cut to a third of its length: the same object, its pieces gone.
    std::fs::copy(seed.join(NAME).join("big.bin"), &changed).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&changed)
        .unwrap()
        .set_len(1 << 20)
        .unwrap();
    let mut app = Command::new(app_exe())
        .env("MDM_DATA_DIR", &data)
        .env("MDM_OFFSCREEN", "1")
        .env("MDM_DOWNLOADS", &dl)
        .env("MDM_LAB_PEERS", &peer)
        .spawn()
        .unwrap();
    // Sharing adds it once the torrent session is open (its first log line); the engine then
    // finds the file changed (its saved piece map no longer holds) and wants pieces. From the
    // session's start, the list has 30 s to stop it (it looks every second or two).
    let stopped = format!("torrents: {hash}, finished, was fetching pieces it no longer had");
    let outcome = tokio::task::spawn_blocking({
        let (data, stopped) = (data.clone(), stopped.clone());
        move || {
            let until = Instant::now() + Duration::from_secs(120);
            let mut found: Option<Instant> = None;
            loop {
                let text = log(&data);
                if text.contains(&stopped) {
                    return Ok(text);
                }
                if found.is_none() && text.contains("mdm_torrent: torrents:") {
                    found = Some(Instant::now());
                }
                if found.is_some_and(|at| at.elapsed() > Duration::from_secs(30)) {
                    return Err(format!(
                        "the torrent session ran 30 s and the list never stopped the finished \
                         torrent that needs pieces again:\n{text}"
                    ));
                }
                if Instant::now() > until {
                    return Err(format!("the torrent session never started:\n{text}"));
                }
                // sleep-ok: a poll interval.
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    })
    .await
    .unwrap();
    let _ = Command::new(app_exe())
        .args(["/exit"])
        .env("MDM_DATA_DIR", &data)
        .env("MDM_OFFSCREEN", "1")
        .status();
    let _ = app.wait();
    let list: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("downloads.json")).unwrap()).unwrap();
    let status = list["items"][0]["status"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let log = outcome.unwrap_or_else(|e| panic!("its row says {status}; {e}"));
    assert_eq!(status, "Stopped", "the row after it stopped:\n{log}");
    let line = log
        .lines()
        .find(|l| l.contains(&stopped))
        .unwrap_or_default();
    println!("{line}");
}
