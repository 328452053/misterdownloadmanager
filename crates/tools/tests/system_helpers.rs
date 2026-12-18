//! System helpers (#452): discovery, precedence and updates, with a PATH private to a child.
//!
//! #2731: a helper found on the system is used only where MDM has no copy of its own for this
//! system and processor. An ancient yt-dlp on the PATH (a Python 2.7 install's, which refuses the
//! `--no-exec` every look-up passes) broke every look-up while MDM never fetched its own.

#[cfg(windows)]
fn main() {
    use std::path::Path;
    use std::process::Command;

    if ancient_ytdlp() {
        return;
    }
    const ROOT: &str = "MDM_TEST_SYSTEM_HELPERS";
    if let Some(root) = std::env::var_os(ROOT) {
        check_windows(Path::new(&root));
        println!("system_helpers: ok (windows)");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["empty", "bin"] {
        std::fs::create_dir(root.join(name)).unwrap();
    }
    // This program is the ancient yt-dlp (`ancient_ytdlp`), copied under that name.
    std::fs::copy(
        std::env::current_exe().unwrap(),
        root.join("bin").join("yt-dlp.exe"),
    )
    .unwrap();
    for name in ["ffmpeg.exe", "gallery-dl.exe"] {
        std::fs::write(root.join("bin").join(name), b"fake executable").unwrap();
    }
    let path = std::env::join_paths(["empty", "bin"].map(|n| root.join(n))).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .env(ROOT, root)
        .env("PATH", path)
        .status()
        .unwrap();
    assert!(status.success(), "system-helper checks failed on Windows");
}

#[cfg(windows)]
fn check_windows(root: &std::path::Path) {
    use mdm_tools::Installed;

    let dir = root.join("data");
    let system = Installed {
        version: "system".into(),
        exe: root.join("bin/yt-dlp.exe"),
    };
    // A fresh MDM: nothing of its own yet, the system's helpers on the PATH.
    system_only_without_own(&dir, &root.join("bin"));

    let _rt = tokio::runtime::Runtime::new().unwrap();
    let _net = mdm_engine::Options {
        route: mdm_engine::Route::Down {
            label: "Offline test".into(),
        },
        ..Default::default()
    };
    assert!(!mdm_tools::refreshable(&dir), "system copy not refreshed");
    assert!(!dir.join("yt-dlp").exists(), "system helper left unmanaged");

    // A managed copy still wins over the system copy.
    let own = Installed {
        version: "2026.01.01".into(),
        exe: root.join("managed-yt-dlp.exe"),
    };
    std::fs::write(&own.exe, b"managed").unwrap();
    std::fs::create_dir_all(dir.join("yt-dlp")).unwrap();
    std::fs::write(
        dir.join("yt-dlp/current.json"),
        serde_json::to_vec(&own).unwrap(),
    )
    .unwrap();
    assert_eq!(mdm_tools::installed(&dir), Some(own.clone()));
    assert!(mdm_tools::refreshable(&dir), "a managed copy is refreshed");

    // Once MDM's own copy is gone: as on a fresh MDM.
    std::fs::remove_file(&own.exe).unwrap();
    assert_eq!(
        mdm_tools::installed(&dir),
        mdm_tools::ytdlp_asset().is_none().then_some(system)
    );
}

#[cfg(unix)]
fn main() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;
    use std::process::Command;

    const ROOT: &str = "MDM_TEST_SYSTEM_HELPERS";
    if let Some(root) = std::env::var_os(ROOT) {
        check(Path::new(&root));
        println!("system_helpers: ok");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["broken", "not-executable", "bin", "package"] {
        std::fs::create_dir(root.join(name)).unwrap();
    }
    for (name, answer) in [
        ("yt-dlp", ANCIENT),
        ("ffmpeg", "ffmpeg version 8.0"),
        ("gallery-dl", "1.26.9"),
    ] {
        let program = root.join("package").join(name);
        // The ancient yt-dlp refuses the options every look-up passes, as `ancient_ytdlp` does.
        let refuse = if name == "yt-dlp" {
            format!(
                "for a; do [ \"$a\" = --no-exec ] && {{ printf '%s\\n' '{USAGE}' '' '{REFUSAL}' >&2; exit 2; }}; done\n"
            )
        } else {
            String::new()
        };
        std::fs::write(
            &program,
            format!("#!/bin/sh\n{refuse}printf '%s\\n' '{answer}'\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&program, root.join("bin").join(name)).unwrap();
        symlink(root.join("missing"), root.join("broken").join(name)).unwrap();
        std::fs::write(root.join("not-executable").join(name), b"not a program").unwrap();
    }
    let path =
        std::env::join_paths(["broken", "not-executable", "bin"].map(|n| root.join(n))).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .env(ROOT, root)
        .env("PATH", path)
        .status()
        .unwrap();
    assert!(status.success(), "system-helper checks failed");
}

#[cfg(unix)]
fn check(root: &std::path::Path) {
    use mdm_tools::{Installed, chosen::Helper};

    let dir = root.join("data");
    let system = Installed {
        version: "system".into(),
        exe: root.join("bin/yt-dlp"),
    };
    // A fresh MDM: nothing of its own yet, the system's helpers on the PATH (a package
    // manager's symlinks, after a broken one and files that don't run).
    system_only_without_own(&dir, &root.join("bin"));

    // The background refresh leaves the system's copy alone, and asks nothing to say so. Only an
    // explicit install goes to the network: a down adapter refuses network setup, so a regression
    // cannot contact a real release server.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let net = mdm_engine::Options {
        route: mdm_engine::Route::Down {
            label: "Offline test".into(),
        },
        ..Default::default()
    };
    assert!(!mdm_tools::refreshable(&dir), "system copy not refreshed");
    assert!(!dir.join("yt-dlp").exists(), "system helper left unmanaged");
    assert!(
        matches!(
            rt.block_on(mdm_tools::install_latest(&dir, &net, None)),
            Err(mdm_tools::Error::Adapter(mdm_engine::NetError::Down { .. }))
        ),
        "the explicit way to MDM's own copy goes to the network"
    );
    assert!(!dir.join("yt-dlp").exists(), "nothing installed on the way");

    // A managed copy still wins, and the explicit choice wins over both.
    let own = Installed {
        version: "2026.01.01".into(),
        exe: root.join("managed-yt-dlp"),
    };
    std::fs::write(&own.exe, b"managed").unwrap();
    #[cfg(target_os = "macos")]
    std::fs::create_dir(root.join("_internal")).unwrap();
    std::fs::create_dir_all(dir.join("yt-dlp")).unwrap();
    std::fs::write(
        dir.join("yt-dlp/current.json"),
        serde_json::to_vec(&own).unwrap(),
    )
    .unwrap();
    assert_eq!(mdm_tools::installed(&dir), Some(own.clone()));
    assert!(mdm_tools::refreshable(&dir), "a managed copy is refreshed");
    assert!(
        matches!(
            rt.block_on(mdm_tools::install_latest(&dir, &net, None)),
            Err(mdm_tools::Error::Adapter(mdm_engine::NetError::Down { .. }))
        ),
        "a managed copy still takes its ordinary update path"
    );

    let picked =
        mdm_tools::chosen::choose(&dir, Helper::YtDlp, &root.join("package/yt-dlp")).unwrap();
    assert_eq!(mdm_tools::installed(&dir), Some(picked.clone()));
    assert_eq!(
        rt.block_on(mdm_tools::install_latest(&dir, &net, None))
            .unwrap(),
        picked
    );
    mdm_tools::chosen::forget(&dir, Helper::YtDlp).unwrap();
    assert_eq!(mdm_tools::installed(&dir), Some(own.clone()));
    std::fs::remove_file(&own.exe).unwrap();
    assert_eq!(
        mdm_tools::installed(&dir),
        mdm_tools::ytdlp_asset().is_none().then_some(system)
    );

    gallery_dl(root, &dir, &rt, &net);
}

/// gallery-dl as yt-dlp (#571): the system's found, run with the options every release MDM
/// drives accepts (a distribution's may be old: Ubuntu 24.04's 1.26.9 refuses `--no-input`),
/// passed over for MDM's own copy and for the person's.
#[cfg(unix)]
fn gallery_dl(
    root: &std::path::Path,
    dir: &std::path::Path,
    rt: &tokio::runtime::Runtime,
    net: &mdm_engine::Options,
) {
    use mdm_tools::{Installed, chosen::Helper, gallery};

    let system = Installed {
        version: "system".into(),
        exe: root.join("bin/gallery-dl"),
    };
    let without_own = gallery::asset().is_none();
    assert_eq!(gallery::installed(dir), without_own.then(|| system.clone()));
    let args: Vec<String> = mdm_tools::proc::gallery_dl(&system, &[], "https://x.test/g")
        .unwrap()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["--ignore-config", "--", "https://x.test/g"]);
    // Helpers' Use MDM's own copy: an explicit install, to the network (refused here).
    if gallery::asset().is_some() {
        assert!(
            matches!(
                rt.block_on(gallery::install_latest(dir, net, None)),
                Err(mdm_tools::Error::Adapter(mdm_engine::NetError::Down { .. }))
            ),
            "the explicit way to MDM's own copy goes to the network"
        );
    }
    assert!(
        !dir.join("gallery-dl").exists(),
        "nothing installed on the way"
    );

    // MDM's own copy wins, and the person's over both.
    let own = Installed {
        version: "1.31.0".into(),
        exe: root.join("managed-gallery-dl"),
    };
    std::fs::write(&own.exe, b"managed").unwrap();
    std::fs::create_dir_all(dir.join("gallery-dl")).unwrap();
    std::fs::write(
        dir.join("gallery-dl/current.json"),
        serde_json::to_vec(&own).unwrap(),
    )
    .unwrap();
    assert_eq!(gallery::installed(dir), Some(own.clone()));
    let picked =
        mdm_tools::chosen::choose(dir, Helper::GalleryDl, &root.join("package/gallery-dl"))
            .unwrap();
    assert_eq!(picked.version, "1.26.9");
    assert_eq!(gallery::installed(dir), Some(picked));
    mdm_tools::chosen::forget(dir, Helper::GalleryDl).unwrap();
    std::fs::remove_file(&own.exe).unwrap();
    assert_eq!(gallery::installed(dir), without_own.then_some(system));
}

/// What the ancient yt-dlp answers: `--version` as a 2021 release, and a look-up (which passes
/// `--no-exec`, added in 2022) as optparse refuses an option it doesn't know.
const ANCIENT: &str = "2021.12.27";
const USAGE: &str = "Usage: yt-dlp [OPTIONS] URL [URL...]";
const REFUSAL: &str = "yt-dlp: error: no such option: --no-exec";

/// Run as `yt-dlp.exe` (a copy of this test, Windows): be the ancient yt-dlp. False otherwise.
#[cfg(windows)]
fn ancient_ytdlp() -> bool {
    let me = std::env::current_exe().unwrap();
    if me.file_stem().and_then(|s| s.to_str()) != Some("yt-dlp") {
        return false;
    }
    if std::env::args().any(|a| a == "--no-exec") {
        eprintln!("{USAGE}\n\n{REFUSAL}");
        std::process::exit(2);
    }
    println!("{ANCIENT}");
    true
}

/// #2731: on a fresh MDM, with the system's yt-dlp, ffmpeg and gallery-dl in `bin` on the PATH,
/// none of them is used where MDM has a copy of its own for this system and processor (MDM then
/// offers and keeps its own, as on a computer with none); where it has none, the system's is.
fn system_only_without_own(dir: &std::path::Path, bin: &std::path::Path) {
    use mdm_tools::Installed;

    let system = |name: &str| Installed {
        version: "system".into(),
        exe: bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
    };
    let used = mdm_tools::installed(dir);
    if mdm_tools::ytdlp_asset().is_some() {
        // What a look-up gets from the yt-dlp used, said before the check fails.
        let says = used.as_ref().map(|i| {
            let cmd =
                mdm_tools::proc::ytdlp(&i.exe, &[], &["-J".into()], "https://video.test/watch?v=1")
                    .unwrap();
            match mdm_tools::proc::output(cmd, "yt-dlp", std::time::Duration::from_secs(30)) {
                Ok(_) => "a look-up".to_owned(),
                Err(e) => e.to_string(),
            }
        });
        assert_eq!(
            used, None,
            "MDM has a yt-dlp of its own for this system, yet uses the system's, whose look-ups \
             say: {says:?}"
        );
    } else {
        assert_eq!(used, Some(system("yt-dlp")), "no yt-dlp of MDM's own here");
    }
    let used = mdm_tools::ffmpeg::installed(dir);
    if mdm_tools::ffmpeg::available() {
        assert_eq!(used, None, "MDM has an ffmpeg of its own for this system");
    } else {
        assert_eq!(used, Some(system("ffmpeg")), "no ffmpeg of MDM's own here");
    }
    let used = mdm_tools::gallery::installed(dir);
    if mdm_tools::gallery::asset().is_some() {
        assert_eq!(
            used, None,
            "MDM has a gallery-dl of its own for this system"
        );
    } else {
        assert_eq!(
            used,
            Some(system("gallery-dl")),
            "no gallery-dl of MDM's own here"
        );
    }
}
