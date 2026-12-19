//! #3243: a download folder reached through a document provider (Android's folder picked on a
//! removable drive, written only through the access the picker granted, never by its path). A
//! fake provider stands in for Android's: the folder's path (`<temp>/granted/...`) never exists
//! on the disk, its files live in another folder (`<temp>/backing/...`), and it makes and
//! renames as Android's external storage provider does: a taken name gets `name (n).ext` instead.
//! A download must go through the provider for everything (nothing appears at the path), finish
//! under its name, and never overwrite a file that is there.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use mdm_engine::docs::{Entry, Folders};
use mdm_engine::{Destination, Download, Error, Options, Request};
use mdm_labserver::{Config, Faults, LabServer, content};

/// One granted folder per test: its path (never made on the disk) and where its files are.
struct Grant {
    path: PathBuf,
    backing: PathBuf,
    /// Renames of a half-uncompressed file (`....decoding`) refused, as by a drive pulled then.
    refuse_decoded: bool,
}

/// The fake provider: every granted folder, and each call it answered.
#[derive(Default)]
struct Fake {
    grants: Mutex<Vec<Grant>>,
    calls: Mutex<Vec<(&'static str, PathBuf)>>,
}

impl Fake {
    fn backing(&self, path: &Path) -> io::Result<PathBuf> {
        let grants = self.grants.lock().unwrap();
        let g = grants
            .iter()
            .find(|g| path.starts_with(&g.path))
            .ok_or_else(|| io::Error::from(io::ErrorKind::PermissionDenied))?;
        Ok(g.backing.join(path.strip_prefix(&g.path).unwrap()))
    }

    fn log(&self, what: &'static str, path: &Path) {
        self.calls.lock().unwrap().push((what, path.to_owned()));
    }

    /// `name` in `dir`, or the provider's free `name (n).ext` (Android's `buildUniqueFile`).
    fn unique(dir: &Path, name: &str) -> PathBuf {
        let first = dir.join(name);
        if !first.exists() {
            return first;
        }
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        };
        (1u32..)
            .map(|n| dir.join(format!("{stem} ({n}){ext}")))
            .find(|p| !p.exists())
            .unwrap()
    }

    /// The granted path of a backing file.
    fn granted(&self, backing: &Path) -> PathBuf {
        let grants = self.grants.lock().unwrap();
        let g = grants
            .iter()
            .find(|g| backing.starts_with(&g.backing))
            .unwrap();
        g.path.join(backing.strip_prefix(&g.backing).unwrap())
    }
}

impl Folders for &'static Fake {
    fn covers(&self, path: &Path) -> bool {
        self.backing(path).is_ok()
    }
    fn stat(&self, path: &Path) -> io::Result<Option<Entry>> {
        self.log("stat", path);
        Ok(std::fs::metadata(self.backing(path)?).ok().map(|m| {
            if m.is_dir() {
                Entry::Dir
            } else {
                Entry::File(m.len())
            }
        }))
    }
    fn make_dirs(&self, dir: &Path) -> io::Result<()> {
        self.log("make_dirs", dir);
        std::fs::create_dir_all(self.backing(dir)?)
    }
    fn create_new(&self, path: &Path) -> io::Result<File> {
        self.log("create_new", path);
        let b = self.backing(path)?;
        let at = Fake::unique(
            b.parent().unwrap(),
            &b.file_name().unwrap().to_string_lossy(),
        );
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&at)?;
        if at != b {
            drop(file);
            std::fs::remove_file(&at)?;
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(file)
    }
    fn open(&self, path: &Path, write: bool) -> io::Result<File> {
        self.log("open", path);
        std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(self.backing(path)?)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<PathBuf> {
        self.log("rename", from);
        let refused = self
            .grants
            .lock()
            .unwrap()
            .iter()
            .any(|g| g.refuse_decoded && from.starts_with(&g.path));
        if refused && from.to_string_lossy().ends_with(".decoding") {
            return Err(io::Error::other("refused"));
        }
        let (f, t) = (self.backing(from)?, self.backing(to)?);
        let at = Fake::unique(
            t.parent().unwrap(),
            &t.file_name().unwrap().to_string_lossy(),
        );
        std::fs::rename(f, &at)?;
        Ok(self.granted(&at))
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        self.log("remove", path);
        std::fs::remove_file(self.backing(path)?)
    }
}

fn fake() -> &'static Fake {
    static FAKE: OnceLock<&'static Fake> = OnceLock::new();
    FAKE.get_or_init(|| {
        let f: &'static Fake = Box::leak(Box::default());
        assert!(mdm_engine::docs::set(Box::new(f)));
        // As on Android, where these folders are: the resume states in the app's own storage
        // (`state::keep_states_in`), not beside the files; in the build's own temp folder, which
        // goes with the build.
        let states = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("mdm-docs-states-{}", std::process::id()));
        mdm_engine::state::keep_states_in(states).unwrap();
        f
    })
}

/// A new granted folder in `tmp`: (its path, its backing folder).
fn grant(tmp: &Path) -> (PathBuf, PathBuf) {
    grant_with(tmp, false)
}

/// [`grant`], its half-uncompressed files' renames refused with `refuse_decoded`.
fn grant_with(tmp: &Path, refuse_decoded: bool) -> (PathBuf, PathBuf) {
    let (path, backing) = (tmp.join("granted").join("Films"), tmp.join("backing"));
    std::fs::create_dir_all(&backing).unwrap();
    fake().grants.lock().unwrap().push(Grant {
        path: path.clone(),
        backing: backing.clone(),
        refuse_decoded,
    });
    (path, backing)
}

/// The names of the files in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn calls(what: &str, under: &Path) -> usize {
    fake()
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(w, p)| *w == what && p.starts_with(under))
        .count()
}

async fn server() -> LabServer {
    LabServer::start(Config::default()).await.unwrap()
}

fn opts() -> Options {
    Options {
        retry_delay: Duration::from_millis(50),
        ..Options::default()
    }
}

async fn to_the_end(dl: Download) -> Result<mdm_engine::Outcome, Error> {
    tokio::time::timeout(Duration::from_secs(60), dl.wait())
        .await
        .expect("never ended")
}

fn same_content(path: &Path, seed: u64, len: usize) {
    let data = std::fs::read(path).unwrap();
    let mut want = vec![0; len];
    content::fill(seed, 0, &mut want);
    assert!(data == want, "content mismatch");
}

fn start(s: &LabServer, path: &str, dest: Destination) -> Download {
    Download::start(
        Request {
            url: s.url(path).parse().unwrap(),
            headers: Default::default(),
            dest,
        },
        opts(),
    )
}

/// Every step through the provider: the part file made, written on several connections, renamed
/// to its name; nothing at the folder's path on the disk.
#[tokio::test]
async fn a_download_into_a_granted_folder_goes_through_its_provider() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant(tmp.path());
    let out = to_the_end(start(
        &s,
        "/gen/3M/film.mkv?seed=3243",
        Destination::Dir(granted.clone()),
    ))
    .await
    .expect("the download finishes");
    assert_eq!(out.path, granted.join("film.mkv"));
    same_content(&backing.join("film.mkv"), 3243, 3 << 20);
    assert!(
        !tmp.path().join("granted").exists(),
        "nothing was made by path"
    );
    let names: Vec<_> = std::fs::read_dir(&backing)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["film.mkv"], "no part file left behind");
    assert_eq!(calls("create_new", &granted), 1);
    assert_eq!(calls("rename", &granted), 1);
}

/// The folder isn't there yet (a category's subfolder): made through the provider.
#[tokio::test]
async fn a_missing_subfolder_is_made_through_the_provider() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant(tmp.path());
    let sub = granted.join("Video");
    let out = to_the_end(start(
        &s,
        "/gen/64K/clip.mp4?seed=7",
        Destination::Dir(sub.clone()),
    ))
    .await
    .expect("the download finishes");
    assert_eq!(out.path, sub.join("clip.mp4"));
    same_content(&backing.join("Video").join("clip.mp4"), 7, 64 << 10);
    assert!(calls("make_dirs", &sub) >= 1);
    assert!(!tmp.path().join("granted").exists());
}

/// A file of the same name is there: the download takes the next numbered name, and the file
/// that was there keeps its bytes.
#[tokio::test]
async fn a_file_of_the_same_name_is_never_overwritten() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant(tmp.path());
    std::fs::write(backing.join("film.mkv"), b"the user's own film").unwrap();
    let out = to_the_end(start(
        &s,
        "/gen/1M/film.mkv?seed=11",
        Destination::Dir(granted.clone()),
    ))
    .await
    .expect("the download finishes");
    assert_eq!(out.path, granted.join("film (1).mkv"));
    assert_eq!(
        std::fs::read(backing.join("film.mkv")).unwrap(),
        b"the user's own film"
    );
    same_content(&backing.join("film (1).mkv"), 11, 1 << 20);
    assert!(!tmp.path().join("granted").exists());
}

/// Saved to a place named exactly (Save as), where a file is: it is kept, and the download
/// finishes numbered beside it, even when replacing was asked for (the provider can't replace).
#[tokio::test]
async fn a_named_place_that_is_taken_finishes_numbered_beside_it() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant(tmp.path());
    std::fs::write(backing.join("notes.txt"), b"keep me").unwrap();
    let dl = Download::start(
        Request {
            url: s.url("/gen/200K/notes.txt?seed=5").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::File(granted.join("notes.txt")),
        },
        Options {
            replace_existing: true,
            ..opts()
        },
    );
    let out = to_the_end(dl).await.expect("the download finishes");
    assert_eq!(out.path, granted.join("notes (1).txt"));
    assert_eq!(
        std::fs::read(backing.join("notes.txt")).unwrap(),
        b"keep me"
    );
    same_content(&backing.join("notes (1).txt"), 5, 200 << 10);
    assert!(!tmp.path().join("granted").exists());
}

/// Paused (stopped with its part file kept) and resumed: the resume opens the part file through
/// the provider and finishes it, the bytes it had kept included.
#[tokio::test]
async fn a_paused_download_resumes_through_the_provider() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant(tmp.path());
    // The server holds the byte at 4 MiB back, so the download can't end before it is stopped.
    let faults = s.faults();
    s.set_faults(Faults {
        stall_at: Some(4 << 20),
        ..faults.clone()
    });
    let dl = Download::start(
        Request {
            url: s.url("/gen/8M/show.mp4?seed=77").parse().unwrap(),
            headers: Default::default(),
            dest: Destination::Dir(granted.clone()),
        },
        Options {
            save_interval: Duration::from_millis(100),
            ..opts()
        },
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let file = loop {
        // sleep-ok: the pause between looks at the download's progress, under a deadline.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let snap = dl.snapshot();
        if let Some(f) = snap.file.filter(|_| snap.downloaded >= 1 << 20) {
            break f;
        }
        assert!(std::time::Instant::now() < deadline, "never started");
    };
    dl.cancel();
    assert!(matches!(dl.wait().await, Err(Error::Cancelled)));
    s.set_faults(faults);
    tokio::time::timeout(Duration::from_secs(30), s.settled())
        .await
        .expect("the stopped download's requests end");
    assert_eq!(names(&backing), ["show.mp4.mdm.part"], "the part file kept");
    let opens = calls("open", &granted);
    let state = mdm_engine::state::state_path(&file);
    let dl = Download::resume(state, Default::default(), opts()).expect("a resume state");
    let out = to_the_end(dl).await.expect("the resume finishes");
    assert_eq!(out.path, granted.join("show.mp4"));
    same_content(&backing.join("show.mp4"), 77, 8 << 20);
    assert_eq!(names(&backing), ["show.mp4"]);
    assert!(
        calls("open", &granted) > opens,
        "the part file opened through the provider"
    );
    assert!(!tmp.path().join("granted").exists());
}

/// A file the server sends gzip-coded (#2643): uncompressed through the provider, the file
/// itself saved under its name, nothing else left.
#[tokio::test]
async fn a_gzip_coded_download_is_uncompressed_through_the_provider() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant(tmp.path());
    let out = to_the_end(start(
        &s,
        "/gen/2M/Setup.exe?seed=41&coding=gzip",
        Destination::Dir(granted.clone()),
    ))
    .await
    .expect("the download finishes");
    assert_eq!(out.path, granted.join("Setup.exe"));
    assert_eq!(out.size, 2 << 20);
    same_content(&backing.join("Setup.exe"), 41, 2 << 20);
    assert_eq!(names(&backing), ["Setup.exe"]);
    assert!(!tmp.path().join("granted").exists());
}

/// The uncompressed file can't be put in the part file's place (the drive pulled meanwhile):
/// the download fails, and the uncompressed file is kept, never deleted with the data.
#[tokio::test]
async fn an_uncompressed_file_that_cant_take_its_place_is_kept() {
    let s = server().await;
    let tmp = tempfile::tempdir().unwrap();
    let (granted, backing) = grant_with(tmp.path(), true);
    let out = to_the_end(start(
        &s,
        "/gen/2M/Setup.exe?seed=43&coding=gzip",
        Destination::Dir(granted.clone()),
    ))
    .await;
    assert!(
        out.is_err(),
        "the download fails: {:?}",
        out.map(|o| o.path)
    );
    let kept: Vec<_> = names(&backing)
        .into_iter()
        .filter(|n| n.ends_with(".decoding"))
        .collect();
    assert_eq!(
        kept.len(),
        1,
        "the uncompressed file kept: {:?}",
        names(&backing)
    );
    same_content(&backing.join(&kept[0]), 43, 2 << 20);
}
