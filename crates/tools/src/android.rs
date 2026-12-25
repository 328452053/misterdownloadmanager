//! The helpers on Android. Android 10 and later run no program from a file the app wrote itself, only
//! those its APK installs (`nativeLibraryDir`), so the programs ship in the APK as `lib*.so`
//! files:
//!
//! - `libpython.so`, Python 3.12, with its standard library and libraries in `libpython.zip.so`
//!   (from youtubedl-android, GPL-3.0);
//! - `libqjs.so`, QuickJS, the JavaScript runtime YouTube's pages need (#852; youtubedl-android's);
//! - `libffmpeg.so` and `libffprobe.so`, MDM's own ffmpeg (tools/ffmpeg/build.sh, #2349), with
//!   its libraries (`libavcodec.so`...) beside them, installed by the system as they are.
//!
//! Python's zip is unpacked once per APK into `<data>/helpers` (libraries are loaded from there;
//! only running a program from there is refused). yt-dlp itself is a Python zipapp, data rather than a
//! program: MDM installs and updates it as on Linux, checked against yt-dlp's signature, and runs
//! it with the bundled Python ([`command`]). `<data>/helpers/bin` holds `ffmpeg`, `ffprobe` and
//! `qjs`: links to the APK's programs under the names yt-dlp looks for.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::arriving::Arriving;

/// Where the helpers are, once unpacked.
#[derive(Debug)]
pub struct Helpers {
    /// `nativeLibraryDir`: the APK's programs.
    pub lib: PathBuf,
    /// `<data>/helpers`.
    pub root: PathBuf,
    /// Temporary files.
    pub cache: PathBuf,
    /// What failed while unpacking, if anything (logged; the helpers then aren't usable).
    pub error: Option<String>,
}

static HELPERS: Arriving<Helpers> = Arriving::new();

impl Helpers {
    pub fn python(&self) -> PathBuf {
        self.lib.join("libpython.so")
    }
    fn python_home(&self) -> PathBuf {
        self.root.join("python/usr")
    }
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }
    /// `ffmpeg` under its own name (a link to the APK's `libffmpeg.so`).
    pub fn ffmpeg(&self) -> PathBuf {
        self.bin().join("ffmpeg")
    }
    pub fn qjs(&self) -> PathBuf {
        self.bin().join("qjs")
    }
    /// 7-Zip (`7zz`) as the APK carries it, run from the native-library folder.
    pub fn seven_zip(&self) -> PathBuf {
        self.lib.join("lib7zz.so")
    }
    /// Python's libraries, then the APK's own (ffmpeg's among them).
    fn library_path(&self) -> String {
        let mut dirs = vec![self.python_home().join("lib"), self.lib.clone()];
        if let Some(old) = std::env::var_os("LD_LIBRARY_PATH") {
            dirs.extend(std::env::split_paths(&old));
        }
        std::env::join_paths(dirs)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Unpack the helpers (a thread of its own: tens of megabytes the first time after an install
/// or an update: Python's). `lib` is `nativeLibraryDir`, `data` the app's data folder, `cache` its cache.
/// [`helpers`] waits for it.
pub fn start(lib: &Path, data: &Path, cache: &Path) {
    let (lib, root, cache) = (lib.to_owned(), data.join("helpers"), cache.to_owned());
    // Known unusable when the unpacking stops or never starts, so [`helpers`] never waits for ever.
    let failed = {
        let (lib, root, cache) = (lib.clone(), root.clone(), cache.clone());
        move |why: String| {
            tracing::warn!("helpers: {why}");
            Helpers {
                lib: lib.clone(),
                root: root.clone(),
                cache: cache.clone(),
                error: Some(why),
            }
        }
    };
    HELPERS.start(
        "helpers-unpack",
        move || {
            let error = unpack(&lib, &root).err();
            if let Some(e) = &error {
                tracing::warn!("helpers: {e}");
            } else {
                tracing::info!("helpers ready in {}", root.display());
            }
            Helpers {
                lib,
                root,
                cache,
                error,
            }
        },
        failed,
    );
}

/// The helpers, once unpacked (waits for [`start`]'s thread: never on the window's, which asks
/// [`ready`]); None when never started.
pub fn helpers() -> Option<&'static Helpers> {
    if STARTED.get().is_none() && HELPERS.now().is_none() {
        return None;
    }
    Some(HELPERS.wait())
}

/// Whether the helpers' unpacking is over; never waits.
pub fn ready() -> bool {
    HELPERS.now().is_some()
}

/// The yt-dlp the APK carries (`libytdlp.zip.so`, the Google Play edition's: a Python zipapp
/// fixed at build time, updated only with the app), when it carries one. Installed read-only by
/// the system with the APK's libraries, and run with the bundled Python ([`command`]).
pub fn bundled_ytdlp() -> Option<PathBuf> {
    Some(helpers()?.lib.join("libytdlp.zip.so")).filter(|p| p.is_file())
}

/// The version of the yt-dlp the APK carries ([`bundled_ytdlp`]), read from the zipapp's own
/// `yt_dlp/version.py` (`__version__ = '2026.11.23'`) without running it; read once.
pub fn bundled_ytdlp_version() -> Option<String> {
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    VERSION
        .get_or_init(|| {
            let file = std::fs::File::open(bundled_ytdlp()?).ok()?;
            let mut zip = zip::ZipArchive::new(file).ok()?;
            let mut entry = zip.by_name("yt_dlp/version.py").ok()?;
            let mut text = String::new();
            std::io::Read::read_to_string(&mut entry, &mut text).ok()?;
            version_of(&text)
        })
        .clone()
}

/// `__version__ = '...'` in yt-dlp's version.py.
fn version_of(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("__version__"))
        .and_then(|rest| rest.split(['\'', '"']).nth(1))
        .map(str::to_owned)
        .filter(|v| !v.is_empty())
}

/// The APK's 7-Zip, for 7z and RAR archives (crates/extract's search of the PATH can't find it:
/// the PATH with the helpers' `bin` is only the helpers'). None before the helpers are started,
/// or in an APK built without it.
pub fn seven_zip() -> Option<PathBuf> {
    Some(helpers()?.seven_zip()).filter(|p| p.is_file())
}

static STARTED: OnceLock<()> = OnceLock::new();

/// [`start`], remembered so [`helpers`] knows to wait.
pub fn init(lib: &Path, data: &Path, cache: &Path) {
    if STARTED.set(()).is_ok() {
        start(lib, data, cache);
    }
}

/// Python's zip in the APK.
const PYTHON_ZIP: &str = "libpython.zip.so";

/// The stamp of what is unpacked: the zip's size and date, so an updated APK unpacks again. (An
/// APK from before MDM's own ffmpeg also unpacked `libffmpeg.zip.so`: its stamp named both, so
/// such an install unpacks again, without that one, and its old folder goes.)
fn stamp(lib: &Path) -> String {
    let m = std::fs::metadata(lib.join(PYTHON_ZIP)).ok();
    let len = m.as_ref().map_or(0, std::fs::Metadata::len);
    let at = m
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    format!("{PYTHON_ZIP}:{len}:{at}")
}

fn unpack(lib: &Path, root: &Path) -> Result<(), String> {
    let want = stamp(lib);
    let stamp_file = root.join("unpacked");
    let fresh = std::fs::read_to_string(&stamp_file).is_ok_and(|s| s == want)
        && root.join("python/usr/lib").is_dir();
    if !fresh {
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let path = lib.join(PYTHON_ZIP);
        if path.is_file() {
            let into = root.join("python");
            let failed = |e: &dyn std::fmt::Display| format!("{PYTHON_ZIP}: {e}");
            let file = std::fs::File::open(&path).map_err(|e| failed(&e))?;
            let mut archive = zip::ZipArchive::new(file).map_err(|e| failed(&e))?;
            archive.extract(&into).map_err(|e| failed(&e))?;
            // Read-only once unpacked: Python loads its extension modules (.so) from here, and
            // Android wants every native library an app loads from its own files read-only
            // (its dynamic code loading rule). Nothing writes them again but a new unpack,
            // which removes the folder first (a read-only file in a writable folder goes).
            read_only(&into).map_err(|e| failed(&e))?;
        }
        std::fs::write(&stamp_file, &want).map_err(|e| e.to_string())?;
    }
    // The programs under the names yt-dlp asks for; made again each start (an update moves
    // nativeLibraryDir).
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    for (name, target) in [
        ("ffmpeg", "libffmpeg.so"),
        ("ffprobe", "libffprobe.so"),
        ("qjs", "libqjs.so"),
        ("python", "libpython.so"),
        // 7-Zip for 7z and RAR (the app finds it with `seven_zip`; here for the helpers).
        ("7zz", "lib7zz.so"),
    ] {
        let link = bin.join(name);
        let _ = std::fs::remove_file(&link);
        if lib.join(target).is_file() {
            std::os::unix::fs::symlink(lib.join(target), &link).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Every file under `dir` made read-only (r--r--r--); the folders stay as they are.
fn read_only(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            read_only(&entry.path())?;
        } else if kind.is_file() {
            std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o444))?;
        }
    }
    Ok(())
}

/// Whether `exe` is a program the system runs itself (the APK's, or a link to one), rather than
/// a Python program (a zipapp, a script) the bundled Python runs.
fn native(h: &Helpers, exe: &Path) -> bool {
    let real = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_owned());
    // The APK's programs; not its yt-dlp, a Python zipapp the APK carries as a library's file.
    (real.starts_with(&h.lib) && elf(&real))
        || real.starts_with("/system")
        || (!real.starts_with(&h.root) && elf(&real))
}

/// Whether the file at `path` is a program (an ELF file): its first 4 bytes.
fn elf(path: &Path) -> bool {
    use std::io::Read as _;
    let mut magic = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok_and(|()| &magic == b"\x7fELF")
}

/// The command that runs `exe` here: itself when it is one of the APK's programs, else the
/// bundled Python with `exe` (yt-dlp's zipapp, gallery-dl). Either way with the environment the
/// helpers need: their libraries, Python's home and certificates, `bin` first on the PATH.
pub fn command(exe: &Path) -> Command {
    let Some(h) = helpers() else {
        return Command::new(exe);
    };
    let mut cmd = if native(h, exe) {
        Command::new(exe)
    } else if exe.extension().is_some_and(|e| e == "whl") {
        // A wheel (gallery-dl's): imported from the archive itself, run as its module.
        let module = exe
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('-').next())
            .unwrap_or("gallery_dl")
            .to_owned();
        let mut c = Command::new(h.python());
        c.env("PYTHONPATH", exe).args(["-m", &module]);
        c
    } else {
        let mut c = Command::new(h.python());
        c.arg(exe);
        c
    };
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/system/bin".into());
    let mut dirs = vec![h.bin()];
    dirs.extend(std::env::split_paths(&path));
    cmd.env("LD_LIBRARY_PATH", h.library_path())
        .env("PYTHONHOME", h.python_home())
        // Python's certificates, which ffmpeg's OpenSSL trusts as well (a live stream's HLS
        // over HTTPS: tools/ffmpeg/build.sh).
        .env("SSL_CERT_FILE", h.python_home().join("etc/tls/cert.pem"))
        .env("HOME", &h.root)
        .env("TMPDIR", &h.cache)
        .env("PATH", std::env::join_paths(dirs).unwrap_or(path));
    cmd
}

/// The bundled ffmpeg, as an installed helper (yt-dlp's `--ffmpeg-location`).
pub fn ffmpeg() -> Option<crate::Installed> {
    let h = helpers()?;
    (h.error.is_none() && h.ffmpeg().exists()).then(|| crate::Installed {
        version: "bundled".into(),
        exe: h.ffmpeg(),
    })
}

/// `--js-runtimes quickjs:<qjs>`: YouTube's pages need a JavaScript runtime (#852).
pub fn js_runtime_args() -> Option<Vec<String>> {
    let h = helpers()?;
    h.qjs().exists().then(|| {
        vec![
            "--js-runtimes".to_owned(),
            format!("quickjs:{}", h.qjs().display()),
        ]
    })
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn the_bundled_yt_dlps_version_is_read_from_its_version_py() {
        let py = "# Autogenerated\n\n__version__ = '2026.11.23'\n\nRELEASE_GIT_HEAD = 'abc'\n";
        assert_eq!(super::version_of(py).as_deref(), Some("2026.11.23"));
        assert_eq!(super::version_of("nothing here"), None);
    }
}
