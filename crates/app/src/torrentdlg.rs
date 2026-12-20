//! Add torrent (M15, D-014; ours — IDM has no torrents). A magnet link or a .torrent file, its
//! file list once known (a magnet asks the swarm for it), which files to download, and where.
//! It follows the app's mode (dark or light) like Add URL: glyphs are rendered for the main
//! window's mode, so a light dialog in dark mode would get heavy text.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Stroke, Ui, pos2};
use mdm_torrent::{Lookup, LookupStatus, Meta, Source};

use crate::dialogs::{Outcome, window};
use crate::model::{Category, category_folder};
use crate::torrents::Host;
// `text` takes an English pen (made where it is on screen).
use crate::winui::{self, ButtonKind, r, text};

/// How long a magnet may take to get its file list from peers.
pub const METADATA_WAIT: Duration = Duration::from_secs(180);

type Slot = Arc<Mutex<Option<Result<Found, String>>>>;

/// What a look-up found: the torrent, or that the list has it already (#2738).
enum Found {
    Meta(Meta),
    Listed(Duplicate),
}

crate::theme::themed! {
    // The spinner's ring: the lists' line colour.
    LIST_LINE => table_line;
}

/// What Download Now / Later adds.
pub struct TorrentAdd {
    /// Paths present when the existing-file question was answered.
    pub existing: Vec<crate::torrent_ownership::Consent>,
    pub meta: Meta,
    /// The selected parent folder; `create_subfolder` chooses the outer layout.
    pub dir: PathBuf,
    pub create_subfolder: bool,
    /// Chosen files (indexes into `meta.files`); None: all.
    pub files: Option<Vec<usize>>,
    pub category: Category,
    pub start_now: bool,
    pub from_magnet: bool,
    /// Download in order (#39): the files' start first, to watch while it downloads.
    pub in_order: bool,
    /// The chosen files' priorities (#2738), as `TorrentSpec::priorities` keeps them.
    pub priorities: Vec<u8>,
    /// The queue it waits in, chosen already (a paired device's, #141); None: Download Later
    /// asks as it does for any download.
    pub queue: Option<usize>,
    /// No progress window when it starts (sent from a paired device).
    pub quiet: bool,
}

pub struct TorrentDialog {
    source: String,
    folder: String,
    folder_edited: bool,
    create_subfolder: bool,
    downloads: PathBuf,
    category_dirs: Vec<(String, String)>,
    /// Options → Save to → one folder for every download (#1973): General's folder.
    one_folder: bool,
    /// The torrents the session must keep (the list's running and shared ones).
    known: HashSet<String>,
    /// Every torrent in the list, finished ones included: one added again is refused, and
    /// trackers it brings that the list's copy lacks are offered ([`Duplicate`]).
    listed: HashSet<String>,
    /// The torrent is in the list already (#2738).
    duplicate: Option<Duplicate>,
    /// Add trackers answered yes: the list's torrent (its hash) and the trackers it gets.
    give_trackers: Option<(String, Vec<String>)>,
    host: Host,
    lookup: Option<Slot>,
    /// The look-up running (Stop ends it).
    lookup_task: Option<tokio::task::JoinHandle<()>>,
    /// When the lookup started (the loading state counts the seconds).
    started: Option<Instant>,
    /// How the lookup goes: peers found, from where, how many answered (#92).
    progress: Option<Arc<Lookup>>,
    meta: Option<Meta>,
    chosen: Vec<bool>,
    /// The files' priorities (#2738), as the tree gives them (`FileTree::priorities`).
    levels: Vec<u8>,
    /// The file tree with its search (built when the list arrives; filetreeview.rs), which
    /// folders are open, its scroll and selection. `chosen` follows its ticks.
    files: Option<crate::filetreeview::FileTreeView>,
    error: Option<String>,
    from_magnet: bool,
    focused: bool,
    start_now: Option<bool>,
    /// Download in order (#39).
    in_order: bool,
    /// Asking to create a missing folder.
    asking: crate::dialogs::FolderGate<()>,
    /// Asking whether to use files of the torrent's names already in the folder (#40).
    asking_files: crate::dialogs::FilesGate<()>,
    scanned: Arc<Mutex<DestinationScan>>,
    /// A .torrent on the web (#39, Add URL or the browser): the request it is fetched with
    /// (the browser's cookies). One typed in the box goes as MDM's own downloads do.
    remote: Option<crate::torrents::Remote>,
    /// Rename row (`Rename`: main name + extension).
    rename: crate::torrent_rename::TorrentRenamePlugin,
    /// The clipboard's magnet link, read off the window's thread (#661).
    clip: crate::clipboard::Prefill,
    /// On a phone: the page built from phonekit's parts (torrentphone.rs), its dialog.
    phone: phonepage::PhoneUi,
    /// Excluded names (#2696, #2738): the file names that start unticked (settings'
    /// `torrent_excluded`), their window while open, and a changed list for the settings, once.
    excluded: Vec<String>,
    excluded_box: Option<TrackerBox>,
    give_excluded: Option<Vec<String>>,
    /// Download Now pressed from outside the window (`/show add-torrent:ok`, off-screen copies).
    press_now: bool,
}

// The phone's Add torrent page, built from phonekit's parts.
#[path = "torrentphone.rs"]
mod phonepage;

/// A torrent added again (#2738): its hash, and the trackers the new .torrent or magnet link
/// brings that the list's copy lacks (those MDM may contact).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Duplicate {
    hash: String,
    trackers: Vec<String>,
}

impl Duplicate {
    /// `hash` (in the list already) offered `offered`, against the .torrent kept for it. Its
    /// trackers can't be compared without that file: none offered then.
    fn of(hash: &str, offered: &[String]) -> Duplicate {
        let have = crate::torrents::torrent_file(hash)
            .and_then(|f| std::fs::read(f).ok())
            .map(|b| mdm_torrent::trackers::listed(&b));
        Duplicate {
            hash: hash.to_owned(),
            trackers: have.map_or_else(Vec::new, |have| {
                mdm_torrent::trackers::missing(&have, offered, false)
            }),
        }
    }

    /// What Add torrent says about it.
    fn message(&self) -> String {
        match self.trackers.len() {
            0 => crate::i18n::t("This torrent is already in the download list").to_owned(),
            n => crate::i18n::tn(
                n as u64,
                // i18n: Add torrent, a question: the torrent added is already in the download list, and the new .torrent or magnet link has {n} trackers the list's copy doesn't; answered with the Add trackers button
                "This torrent is already in the download list. Add its {n} new tracker to it?",
                "This torrent is already in the download list. Add its {n} new trackers to it?",
            ),
        }
    }
}

#[derive(Default)]
struct DestinationScan {
    consent: Vec<crate::torrent_ownership::Consent>,
    claimed: Vec<PathBuf>,
    /// The folder refused a test write (#2738): the system's reason.
    unwritable: Option<String>,
}

/// Why MDM can't write where a torrent goes (#2738), found before any peer sends data: a test
/// file written and removed in the torrent's own folder when it is there already, else in the
/// Save to folder `there` (made by then: `ensure_folder`). None: it can be written. Disk work:
/// off the window's thread.
fn write_refused(root: &Path, there: &Path) -> Option<String> {
    let dir = if root.is_dir() { root } else { there };
    let (_, e) = mdm_ipc::writable::try_write(dir).err()?;
    Some(e.to_string())
}

/// The category of a torrent: its largest file's.
/// Every torrent goes to the Torrents category and its folder (D-021), whatever it holds.
pub fn category_of(_meta: &Meta) -> Category {
    Category::Torrents
}

/// A turning ring: the loading sign while something is fetched (also the video dialog's).
pub(crate) fn spinner(ui: &Ui, center: Pos2, radius: f32) {
    spinner_on(ui.painter(), center, radius, false);
}

/// [`spinner`] with painter `p` (a list's, clipped to its rows). `on_selection`: drawn on a
/// selected row's accent fill, where an accent arc would not show turning: the ring takes the
/// selection's text colour, as a one-colour status icon does (`winui::status_icon`).
pub(crate) fn spinner_on(p: &egui::Painter, center: Pos2, radius: f32, on_selection: bool) {
    let t = p.ctx().input(|i| i.time) as f32;
    let start = t * 5.0;
    let n = 24;
    let points: Vec<Pos2> = (0..=n)
        .map(|k| {
            let a = start + k as f32 / n as f32 * std::f32::consts::PI * 1.5;
            pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    let (track, arc) = spinner_colors(on_selection);
    p.circle_stroke(center, radius, Stroke::new(2.0, track));
    p.line(points, Stroke::new(2.0, arc));
    p.ctx().request_repaint();
}

/// The ring's track and turning arc: the accent over the list's line colour; on a selection's
/// fill (the accent itself) the selection's text colour over a faint track of it.
fn spinner_colors(on_selection: bool) -> (egui::Color32, egui::Color32) {
    if on_selection {
        let ink = winui::SELECTION_TEXT();
        (ink.gamma_multiply(0.35), ink)
    } else {
        (LIST_LINE(), winui::accent())
    }
}

/// How long a magnet's lookup goes on before it says what may be wrong (#92).
const HINT_AFTER: u64 = 30;

/// What a magnet's lookup shows while it waits (#92): what is happening now, where the peers
/// came from, and after `HINT_AFTER` seconds, what may be wrong.
fn lookup_lines(s: &LookupStatus, secs: u64) -> (String, String, Option<&'static str>) {
    use crate::i18n::{fmt, t, tn};
    let now = if s.connected > 0 {
        tn(
            s.connected as u64,
            // i18n: while a magnet link's file list is fetched; {n} = peers that answered
            "Connected to {n} peer, getting the file list...",
            "Connected to {n} peers, getting the file list...",
        )
    } else if s.peers > 0 {
        tn(
            s.peers as u64,
            // i18n: while a magnet link's file list is fetched; {n} = peers found so far (none answered yet)
            "Found {n} peer, connecting...",
            "Found {n} peers, connecting...",
        )
    } else {
        // i18n: while a magnet link's file list is fetched, before any peer is found
        t("Looking for peers...").to_owned()
    };
    // i18n: a number of peers (computers sharing a torrent), after where they came from
    let peers = |n: usize| tn(n as u64, "{n} peer", "{n} peers");
    let mut parts = vec![if s.trackers > 0 {
        fmt(
            &tn(
                s.trackers as u64,
                // i18n: where a magnet's peers came from: {n} = trackers asked; {peers} = "3 peers"
                "{n} tracker: {peers}",
                "{n} trackers: {peers}",
            ),
            &[("peers", &peers(s.from_trackers))],
        )
    } else {
        // i18n: the magnet link names no tracker (a server that lists a torrent's peers)
        t("No trackers").to_owned()
    }];
    parts.push(if s.dht {
        fmt(
            &tn(
                s.dht_nodes as u64,
                // i18n: where a magnet's peers came from: the DHT; {n} = the computers it knows now; {peers} = "3 peers"
                "DHT, {n} node: {peers}",
                "DHT, {n} nodes: {peers}",
            ),
            &[("peers", &peers(s.from_dht))],
        )
    } else {
        // i18n: the DHT (finding peers without trackers) is turned off in Torrent settings
        t("DHT off").to_owned()
    });
    if s.from_lsd > 0 {
        parts.push(fmt(
            // i18n: where a magnet's peers came from: computers on your own network; {peers} = "3 peers"
            t("Local network: {peers}"),
            &[("peers", &peers(s.from_lsd))],
        ));
    }
    let sources = parts.join("   ·   ");
    let hint = if secs < HINT_AFTER || s.connected > 0 {
        None
    } else if s.peers > 0 {
        // i18n: a magnet link's lookup, after 30 seconds: peers are known but none answered
        Some(t(
            "Peers were found, but none answered yet. A firewall or a VPN may be blocking the connections.",
        ))
    } else if !s.dht && s.trackers == 0 {
        // i18n: a magnet link's lookup, after 30 seconds: it can't find any peer at all
        Some(t(
            "This magnet link names no trackers and the DHT is off, so no peer can be found.",
        ))
    } else if s.dht && s.dht_nodes == 0 {
        // i18n: a magnet link's lookup, after 30 seconds: the DHT got no answer from anyone
        Some(t(
            "The DHT reached no one. A firewall, a VPN or the network may be blocking UDP, which the DHT and most trackers use.",
        ))
    } else {
        // i18n: a magnet link's lookup, after 30 seconds without a peer
        Some(t(
            "No peers yet. Few people may share this torrent, or a firewall, a VPN or the network may be blocking BitTorrent.",
        ))
    };
    (now, sources, hint)
}

impl TorrentDialog {
    /// The magnet link, .torrent path or address in its box.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// `source`: a magnet link, a .torrent path or a .torrent's web address (`remote`: how to
    /// ask for it) to look up at once, or None (the clipboard's magnet, if any, is offered and
    /// looked up on the frame it comes: the clipboard is read off the window's thread).
    /// "Create a folder for this torrent" as it was last left (settings' `torrent_create_folder`,
    /// #2700): a torrent of several files starts with it.
    pub fn with_create_folder(mut self, on: bool) -> Self {
        self.create_subfolder = on;
        self
    }

    /// The checkbox set from outside the window (`/show add-torrent:folder-off`, off-screen test
    /// copies), as a click sets it.
    pub fn set_create_folder(&mut self, on: bool) {
        if self.create_subfolder != on {
            self.create_subfolder = on;
            self.layout_changed();
        }
    }

    /// Options → Save to → one folder for every download (#1973): the torrent's folder is
    /// General's, whatever its category.
    pub fn with_one_folder(mut self, on: bool) -> Self {
        self.one_folder = on;
        if !self.folder_edited {
            let cat = self.meta.as_ref().map_or(Category::Torrents, category_of);
            self.folder = self.folder_of(cat).display().to_string();
        }
        self
    }

    /// The folder a torrent of `cat` goes to (its category's, or General's with one folder).
    fn folder_of(&self, cat: Category) -> PathBuf {
        crate::model::save_folder(cat, self.one_folder, &self.downloads, &self.category_dirs)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: Option<String>,
        remote: Option<crate::torrents::Remote>,
        host: Host,
        known: HashSet<String>,
        listed: HashSet<String>,
        downloads: PathBuf,
        category_dirs: Vec<(String, String)>,
        rt: &tokio::runtime::Handle,
        ctx: &egui::Context,
    ) -> Self {
        let clip = if source.is_none() {
            crate::clipboard::Prefill::ask()
        } else {
            Default::default()
        };
        let source = source.unwrap_or_default();
        let folder = category_folder(Category::Torrents, &downloads, &category_dirs);
        // The session's torrents are in the list too.
        let listed: HashSet<String> = listed.into_iter().chain(known.iter().cloned()).collect();
        let mut d = TorrentDialog {
            source,
            folder: folder.display().to_string(),
            folder_edited: false,
            create_subfolder: true,
            downloads,
            category_dirs,
            one_folder: false,
            known,
            listed,
            duplicate: None,
            give_trackers: None,
            host,
            lookup: None,
            lookup_task: None,
            started: None,
            progress: None,
            meta: None,
            chosen: Vec::new(),
            levels: Vec::new(),
            files: None,
            error: None,
            from_magnet: false,
            focused: false,
            start_now: None,
            in_order: false,
            asking: Default::default(),
            asking_files: Default::default(),
            scanned: Default::default(),
            remote,
            rename: Default::default(),
            clip,
            phone: Default::default(),
            excluded: Vec::new(),
            excluded_box: None,
            give_excluded: None,
            press_now: false,
        };
        if !d.source.is_empty() {
            d.look_up(rt, ctx);
        }
        d
    }

    /// The clipboard's magnet link in the box, when it holds one and the box is still empty
    /// (nothing typed meanwhile); whether it was put there (and is to be looked up).
    fn fill_from_clipboard(&mut self, clip: &str) -> bool {
        let fill = self.source.is_empty() && Source::magnet(clip).is_some();
        if fill {
            clip.trim().clone_into(&mut self.source);
        }
        fill
    }

    /// Add trackers answered yes (#2738): the list's torrent (its info hash) and the trackers to
    /// add to it, once.
    pub fn take_trackers(&mut self) -> Option<(String, Vec<String>)> {
        self.give_trackers.take()
    }

    /// The excluded file names (settings' `torrent_excluded`, #2696): a torrent's files they
    /// name start unticked.
    pub fn with_excluded(mut self, names: Vec<String>) -> Self {
        self.excluded = names;
        self
    }

    /// Excluded names... answered OK: the list for the settings, once.
    pub fn take_excluded(&mut self) -> Option<Vec<String>> {
        self.give_excluded.take()
    }

    /// Excluded names... (`/show add-torrent:excluded`, the docs' screenshots, too).
    pub fn open_excluded(&mut self) {
        if self.excluded_box.is_none() {
            self.excluded_box = Some(TrackerBox::excluded(self.excluded.join("\n")));
        }
    }

    /// Download Now, pressed on the next frame if it can be (`/show add-torrent:ok`).
    pub fn press_download(&mut self) {
        self.press_now = true;
    }

    /// A new excluded list: kept for the settings, and this torrent's files it names unticked
    /// (the others as they were).
    fn apply_excluded(&mut self, names: Vec<String>) {
        let ex = crate::filematch::Excluded::new(&names);
        if let Some(meta) = &self.meta {
            for (c, f) in self.chosen.iter_mut().zip(&meta.files) {
                *c = *c && !ex.excludes(&f.path);
            }
        }
        self.excluded = names.clone();
        self.give_excluded = Some(names);
        self.phone.tree = None;
        self.rebuild_files();
    }

    /// The Excluded names window, while open (desktop and phone).
    fn excluded_window(&mut self, ctx: &egui::Context) {
        let Some(box_) = &mut self.excluded_box else {
            return;
        };
        match box_.show(
            ctx,
            "excluded-names",
            // i18n: Excluded names window title (Add torrent → Excluded names...)
            crate::i18n::t("Excluded file names"),
            // i18n: Excluded names: above the multi-line box; keep *.lnk and *.exe as they are
            crate::i18n::t("Files named like these start unticked (*.lnk, *.exe), one a line:"),
            // i18n: Excluded names: under the box; they apply to every torrent added from now on, RSS rules included
            crate::i18n::t("For every torrent added from now on; RSS rules leave these files out."),
            "torrent-excluded-names",
            true,
        ) {
            Outcome::Open => {}
            Outcome::Closed => self.excluded_box = None,
            Outcome::Done(list) => {
                self.excluded_box = None;
                self.apply_excluded(list);
            }
        }
    }

    fn look_up(&mut self, rt: &tokio::runtime::Handle, ctx: &egui::Context) {
        let text = self.source.trim().to_owned();
        let magnet = Source::magnet(&text);
        self.from_magnet = magnet.is_some();
        self.duplicate = None;
        // A magnet link of a torrent in the list: nothing to ask peers for, only its trackers to
        // compare with the list's copy (#2738).
        let listed_magnet = mdm_torrent::trackers::magnet_hash(&text)
            .filter(|h| self.listed.contains(h))
            .map(|h| (h, mdm_torrent::trackers::in_magnet(&text)));
        let listed = self.listed.clone();
        // A .torrent file is read with the rest of the look-up, off the window's thread (a
        // path on a slow share froze every window).
        let path = text.trim_matches('"').to_owned();
        // A web address: fetched (#39), with the request it came with when it is that one.
        let web = url::Url::parse(&text)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(|url| match self.remote.clone().filter(|r| r.url == url) {
                Some(r) => r,
                None => crate::torrents::Remote {
                    url,
                    parts: crate::app::RequestParts {
                        headers: Default::default(),
                        opts: crate::settings::own_net(),
                    },
                },
            });
        let not_found = crate::i18n::t("Enter a magnet link or choose a .torrent file").to_owned();
        let slot: Slot = Arc::new(Mutex::new(None));
        let progress = Arc::new(Lookup::default());
        let (out, host, known, ctx, watch) = (
            slot.clone(),
            self.host.clone(),
            self.known.clone(),
            ctx.clone(),
            progress.clone(),
        );
        let task = rt.spawn(async move {
            // The list's copy is read off the window's thread.
            let compare = |hash: String, offered: Vec<String>| async move {
                tokio::task::spawn_blocking(move || Duplicate::of(&hash, &offered))
                    .await
                    .map(Found::Listed)
                    .map_err(|e| e.to_string())
            };
            if let Some((hash, offered)) = listed_magnet {
                *out.lock().unwrap() = Some(compare(hash, offered).await);
                ctx.request_repaint();
                return;
            }
            let src = match (magnet, web) {
                (Some(m), _) => m,
                (None, Some(web)) => match crate::torrents::fetch_torrent(web).await {
                    Ok(bytes) => Source::File(bytes),
                    Err(e) => {
                        *out.lock().unwrap() = Some(Err(e));
                        ctx.request_repaint();
                        return;
                    }
                },
                // At most mdm_torrent::MAX_TORRENT_FILE (#40): a bigger file isn't a torrent.
                (None, None) => match tokio::task::spawn_blocking(move || {
                    mdm_torrent::read_file(std::path::Path::new(&path))
                })
                .await
                {
                    Ok(Ok(bytes)) => Source::File(bytes),
                    Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
                        let e = crate::errors::torrent(&mdm_torrent::TorrentError::NotATorrent);
                        *out.lock().unwrap() = Some(Err(e));
                        ctx.request_repaint();
                        return;
                    }
                    _ => {
                        *out.lock().unwrap() = Some(Err(not_found));
                        ctx.request_repaint();
                        return;
                    }
                },
            };
            let res = match host.session(known).await {
                Ok(t) => t
                    .metadata(&src, METADATA_WAIT, Some(&watch))
                    .await
                    .map_err(|e| crate::errors::torrent(&e)),
                Err(e) => Err(e),
            };
            let res = match res {
                Ok(m) if listed.contains(&m.info_hash) => {
                    compare(m.info_hash, mdm_torrent::trackers::listed(&m.torrent)).await
                }
                other => other.map(Found::Meta),
            };
            *out.lock().unwrap() = Some(res);
            ctx.request_repaint();
        });
        self.lookup = Some(slot);
        self.lookup_task = Some(task);
        self.started = Some(Instant::now());
        self.progress = Some(progress);
        self.meta = None;
        self.rename.clear();
        self.files = None;
        self.error = None;
    }

    /// A look-up's answer, once it came: the torrent's files, that the list has it (#2738), or
    /// why it failed.
    fn take_looked(&mut self) {
        let looked = self.lookup.as_ref().and_then(|s| s.lock().unwrap().take());
        if let Some(res) = looked {
            self.lookup = None;
            self.started = None;
            match res {
                Ok(Found::Listed(d)) => {
                    self.error = Some(d.message());
                    self.duplicate = Some(d);
                }
                Ok(Found::Meta(meta)) => {
                    self.chosen =
                        crate::filematch::Excluded::new(&self.excluded).chosen(&meta.files);
                    self.levels = Vec::new();
                    // The phone's tree is made again from this torrent when next shown.
                    self.phone.tree = None;
                    self.rename.on_meta_loaded(&meta);
                    if !self.folder_edited {
                        self.folder = self.folder_of(category_of(&meta)).display().to_string();
                    }
                    self.meta = Some(meta);
                    self.files = None;
                    self.rebuild_files();
                }
                Err(e) => self.error = Some(e),
            }
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        rt: &tokio::runtime::Handle,
        allow_subfolder_choice: bool,
        claims: impl FnOnce() -> Vec<PathBuf>,
    ) -> Outcome<TorrentAdd> {
        // Debrid downloads have a separate HTTP file layout. Keep their existing
        // behavior explicit rather than offering an option they cannot honor.
        if !allow_subfolder_choice && !self.create_subfolder {
            self.create_subfolder = true;
            self.layout_changed();
        }
        if let Some(clip) = self.clip.take()
            && self.fill_from_clipboard(&clip)
        {
            self.look_up(rt, ctx);
        }
        self.take_looked();
        let out = if crate::app::phone::active(ctx) {
            self.phone_page(ctx, rt, allow_subfolder_choice)
        } else {
            window(
                ctx,
                "add-torrent",
                "Add torrent",
                // A phone's page width (phone.rs), the desktop's 600 pt window.
                [
                    if crate::app::phone::active(ctx) {
                        crate::app::phone::sheet_width(ctx)
                    } else {
                        600.0
                    },
                    // A phone: Download in order on its own row, the buttons big under it.
                    if crate::app::phone::active(ctx) {
                        512.0 + 26.0 + 2.0 * crate::app::phone::BUTTON_H + 8.0 - 21.0 + 8.0
                    } else {
                        512.0
                    },
                ],
                false,
                winui::BG(),
                |ui, o| self.body(ui, o, rt, allow_subfolder_choice),
            )
        };
        self.excluded_window(ctx);
        let folder = crate::dialogs::resolve_path(&self.folder);
        let out = crate::dialogs::ensure_folder(ctx, &mut self.asking, out, &folder);
        // Then: files of the torrent's names already there would be written into (#40).
        // Looked for off the window's thread (#743), with what the torrent holds as it is now.
        let meta = &self.meta;
        let create_subfolder = self.create_subfolder;
        let output = meta.as_ref().map_or_else(
            || folder.clone(),
            |m| m.folder_in_with_subfolder(&folder, create_subfolder),
        );
        let out =
            crate::dialogs::ensure_files_free(ctx, &mut self.asking_files, out, &output, || {
                let (meta, there, claims, scanned) =
                    (meta.clone(), folder.clone(), claims(), self.scanned.clone());
                move || {
                    let Some(m) = meta else { return Vec::new() };
                    let root = m.folder_in_with_subfolder(&there, create_subfolder);
                    // A folder MDM can't write to is said here, not when the first peer sends
                    // data (#2738); nothing else is asked about it.
                    if let Some(why) = write_refused(&root, &there) {
                        *scanned.lock().unwrap() = DestinationScan {
                            unwritable: Some(why),
                            ..Default::default()
                        };
                        return Vec::new();
                    }
                    let existing = m.existing_in_with_subfolder(&there, create_subfolder);
                    let owner = crate::torrent_ownership::Ownership::new(&m);
                    let dest = crate::torrents::dest_for(&m, &there, None, create_subfolder);
                    let claimed = crate::torrent_ownership::conflicts(
                        &owner.paths(&root, &dest),
                        &claims,
                        true,
                    );
                    let found = if claimed.is_empty() {
                        existing.clone()
                    } else {
                        Vec::new()
                    };
                    let consent = crate::torrent_ownership::consent_for(&existing);
                    *scanned.lock().unwrap() = DestinationScan {
                        consent,
                        claimed,
                        unwritable: None,
                    };
                    found
                }
            });
        match out {
            Outcome::Open => Outcome::Open,
            Outcome::Closed => Outcome::Closed,
            Outcome::Done(()) => {
                let scan = self.scanned.lock().unwrap();
                if let Some(why) = &scan.unwritable {
                    self.error = Some(crate::i18n::fmt(
                        crate::i18n::t(
                            // i18n: Add torrent: the chosen folder can't be written (read-only, no permission); {error} is the system's reason
                            "MDM can't write to this folder ({error}). Choose another folder.",
                        ),
                        &[("error", why)],
                    ));
                    drop(scan);
                    self.scanned = Default::default();
                    ctx.request_repaint();
                    return Outcome::Open;
                }
                if let Some(path) = scan.claimed.first() {
                    self.error = Some(crate::i18n::fmt(
                        crate::i18n::t(
                            // i18n: said when a torrent would write a file another download in the list already uses; {file} is its path
                            "Another download already claims {file}. Choose a different destination.",
                        ),
                        &[("file", &crate::i18n::isolate(&path.display().to_string()))],
                    ));
                    ctx.request_repaint();
                    return Outcome::Open;
                }
                let existing = scan.consent.clone();
                drop(scan);
                let Some(meta) = self.meta.take() else {
                    return Outcome::Closed;
                };
                let all = self
                    .chosen
                    .iter()
                    .zip(&meta.files)
                    .all(|(c, f)| *c || f.padding);
                let files = (!all).then(|| {
                    self.chosen
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| **c)
                        .map(|(i, _)| i)
                        .collect()
                });
                Outcome::Done(TorrentAdd {
                    existing,
                    category: category_of(&meta),
                    meta,
                    dir: crate::dialogs::resolve_path(&self.folder),
                    create_subfolder: self.create_subfolder,
                    files,
                    start_now: self.start_now.unwrap_or(true),
                    from_magnet: self.from_magnet,
                    in_order: self.in_order,
                    priorities: std::mem::take(&mut self.levels),
                    queue: None,
                    quiet: false,
                })
            }
        }
    }

    fn layout_changed(&mut self) {
        // A pending Start/consent belonged to the previous layout. Require Start
        // again and inspect the new paths, including unselected overlapping files.
        self.asking = Default::default();
        self.asking_files = Default::default();
        self.scanned = Default::default();
        self.rebuild_files();
    }

    /// The file tree made again from the torrent as it is now (a new layout or name: the
    /// folder at the top changes), with what is chosen and the search kept.
    fn rebuild_files(&mut self) {
        let Some(meta) = &self.meta else {
            self.files = None;
            return;
        };
        let tree = file_tree(meta, self.create_subfolder, &self.chosen, &self.levels);
        match &mut self.files {
            Some(view) => view.replace(tree),
            None => {
                let mut view = crate::filetreeview::FileTreeView::new(tree, "torrent-tree");
                view.priorities = true;
                self.files = Some(view);
            }
        }
    }

    fn can_rename(&self) -> bool {
        self.create_subfolder || !self.rename.is_dir
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        o: Pos2,
        rt: &tokio::runtime::Handle,
        allow_subfolder_choice: bool,
    ) -> Outcome<()> {
        let p = ui.painter().clone();
        // The right edge: the desktop's 600 pt window less its margin; a phone's page (phone.rs).
        let right = if crate::app::phone::active(ui.ctx()) {
            crate::app::phone::sheet_width(ui.ctx()) - 11.0
        } else {
            589.0
        };
        let busy = self.lookup.is_some();
        let kind = |on: bool, default: bool| match (on, default) {
            (false, _) => ButtonKind::Disabled,
            (true, true) => ButtonKind::Default,
            (true, false) => ButtonKind::Normal,
        };

        // The source: a magnet link, or a .torrent file chosen with "...".
        // i18n: noun: label before the torrent file or magnet link
        let source_label = crate::i18n::t("Torrent");
        let folder_label = crate::i18n::t("Save to");
        let rename_label = crate::torrent_rename::TorrentRenamePlugin::label();
        // The fields start after the longer label (German "Speichern unter").
        let fx = winui::label_column(&p, 11.0, &[source_label, folder_label, rename_label], 70.0);
        text(&p, o.x + 11.0, o.y + 22.0, source_label, winui::TEXT());
        let edit = winui::edit(
            ui,
            r(o, fx, 9.0, right - 109.0 - fx, 21.0),
            &mut self.source,
            !busy,
            false,
        );
        // The keys in the source box, not on a phone (its keyboard would cover the page).
        if !self.focused {
            if !crate::app::phone::active(ui.ctx()) {
                edit.request_focus();
            }
            self.focused = true;
        }
        let browse = winui::button(
            ui,
            r(o, right - 103.0, 9.0, 22.0, 21.0),
            "...",
            kind(!busy, false),
            false,
            None,
        )
        .clicked();
        if browse && !busy {
            // i18n: the kind of file the Open dialog lists
            let kind = crate::i18n::t("Torrent files").to_owned();
            let title = crate::i18n::t("Open torrent file").to_owned();
            winui::start_pick(ui.ctx(), "torrent-file", move || {
                crate::winui::file_dialog(&title)
                    .add_filter(kind, &["torrent"])
                    .pick_file()
            });
        }
        if let Some(f) = winui::picked(ui.ctx(), "torrent-file") {
            self.source = f.display().to_string();
            self.look_up(rt, ui.ctx());
        }
        let can_look = !busy && !self.source.trim().is_empty();
        // While it looks up, the button stops it (a magnet with no peers took up to 3 minutes).
        let look = winui::button(
            ui,
            r(o, right - 75.0, 9.0, 75.0, 21.0),
            // i18n: button: stop looking the torrent up
            if busy {
                crate::i18n::mark("Stop")
            } else {
                crate::i18n::mark("Look up")
            },
            kind(can_look || busy, self.meta.is_none()),
            false,
            None,
        )
        .clicked()
            || (edit.has_focus()
                && can_look
                && winui::enter_pressed(ui)
                && winui::take_key(ui, egui::Key::Enter));
        if look && busy {
            if let Some(t) = self.lookup_task.take() {
                t.abort();
            }
            self.lookup = None;
            self.started = None;
        } else if look && can_look {
            self.look_up(rt, ui.ctx());
        }

        // Status: looking up (with a spinner and the seconds) / name and size / what went wrong.
        let rename_err = if self.can_rename() {
            self.rename.candidate_error()
        } else {
            None
        };
        let shown_err = self.error.as_deref().or(rename_err.as_deref());
        let line = o.y + 50.0;
        if busy {
            spinner(ui, pos2(o.x + 18.0, line - 4.0), 6.0);
            let secs = self.started.map_or(0, |s| s.elapsed().as_secs());
            let msg = if self.from_magnet {
                crate::i18n::fmt(
                    // i18n: still going on; {n} = the seconds it has taken so far ("s" = seconds)
                    crate::i18n::t("Getting the file list from peers...  {n} s"),
                    &[("n", &crate::i18n::integer(secs))],
                )
            } else {
                crate::i18n::t("Reading the torrent...").to_owned()
            };
            text(&p, o.x + 31.0, line, &msg, winui::TEXT());
        } else if let Some(e) = shown_err {
            // A question (#2738): new trackers for the torrent in the list, not a failure.
            let asks = self.offers_trackers() && self.error.as_deref() == Some(e);
            let (mark, color) = if asks {
                (None, winui::TEXT())
            } else {
                (Some(crate::icons::Mark::Fail), winui::ERROR())
            };
            let x = winui::note_mark(ui, &p, o.x + 11.0, line, mark);
            let (rect, cut) = winui::text_fit(&p, x, line, e, color, o.x + right);
            if cut {
                winui::full_on_hover(ui, rect, "torrent-error", e);
            }
        } else if let Some(m) = &self.meta {
            let shown = m.files.iter().filter(|f| !f.padding).count();
            let summary = crate::i18n::fmt(
                // i18n: the torrent's name, then {files} = "3 files" and {size} = its total size
                crate::i18n::t("{name}  ({files}, {size})"),
                &[
                    ("name", &m.name),
                    (
                        "files",
                        &crate::i18n::tn(shown as u64, "{n} file", "{n} files"),
                    ),
                    ("size", &crate::dialogs::dialog_size(m.total())),
                ],
            );
            let kind = if shown > 1 {
                crate::fileicons::Kind::Folder
            } else {
                crate::fileicons::Kind::File(&m.name)
            };
            crate::fileicons::paint_at(ui, &p, kind, egui::pos2(o.x + 11.0, line - 12.0), 16.0);
            let x = o.x + 11.0 + crate::fileicons::INDENT;
            let (rect, cut) = winui::text_fit(&p, x, line, &summary, winui::TEXT(), o.x + right);
            if cut {
                winui::full_on_hover(ui, rect, "torrent-name", &summary);
            }
        }

        // The search over the files (filematch.rs), then the files as a tree.
        let has = self.meta.is_some();
        let searchable = self
            .files
            .as_ref()
            .is_some_and(|v| v.tree.total().0 > 1 && !busy);
        match &mut self.files {
            Some(view) => view.search(ui, o, 11.0, 58.0, right - 11.0, searchable),
            None => {
                let mut nothing = crate::filetreeview::FileTreeView::new(
                    crate::phonefiletree::FileTree::new(std::iter::empty(), false),
                    "torrent-tree-none",
                );
                nothing.search(ui, o, 11.0, 58.0, right - 11.0, false);
            }
        }
        self.file_list(ui, r(o, 11.0, 85.0, right - 11.0, 235.0));

        // Select all / none (or, while searching, Select these / Leave these out), each as
        // wide as its label in this language (#192), and what is chosen.
        let end = if let Some(view) = &mut self.files {
            view.buttons(ui, o, 11.0, 328.0, has && !busy)
        } else {
            let mut nothing = crate::filetreeview::FileTreeView::new(
                crate::phonefiletree::FileTree::new(std::iter::empty(), false),
                "torrent-tree-none",
            );
            nothing.buttons(ui, o, 11.0, 328.0, false)
        };
        // Excluded names... (#2696): the file names that start unticked, for every torrent.
        let [ex] = winui::buttons_from_left(
            &p,
            end + 6.0,
            6.0,
            // i18n: Add torrent, a button beside Select all / Select none: the file names that start unticked (*.lnk, *.exe)
            &[("Excluded names...", 90.0)],
            200.0,
        )[..] else {
            unreachable!("one button")
        };
        if winui::button(
            ui,
            r(o, ex.0, 328.0, ex.1, 21.0),
            "Excluded names...",
            if busy {
                ButtonKind::Disabled
            } else {
                ButtonKind::Normal
            },
            false,
            None,
        )
        .clicked()
        {
            self.open_excluded();
        }
        self.take_ticks();
        let (count, bytes) = self.selection();
        if has {
            winui::text_right(
                &p,
                o.x + right,
                o.y + 343.0,
                &crate::i18n::fmt(
                    // i18n: the files chosen: {files} = "3 files", {size} = their total size
                    crate::i18n::t("Selected: {files}, {size}"),
                    &[
                        (
                            "files",
                            &crate::i18n::tn(count as u64, "{n} file", "{n} files"),
                        ),
                        ("size", &crate::dialogs::dialog_size(bytes)),
                    ],
                ),
                winui::TEXT(),
            );
        }

        // Where.
        text(&p, o.x + 11.0, o.y + 374.0, folder_label, winui::TEXT());
        if winui::edit(
            ui,
            r(o, fx, 361.0, right - 28.0 - fx, 21.0),
            &mut self.folder,
            true,
            false,
        )
        .changed()
        {
            self.folder_edited = true;
        }
        if winui::button(
            ui,
            r(o, right - 22.0, 361.0, 22.0, 21.0),
            "...",
            ButtonKind::Normal,
            false,
            None,
        )
        .clicked()
        {
            let from = self.folder.clone();
            winui::start_pick(ui.ctx(), "torrent-folder", move || {
                rfd::FileDialog::new().set_directory(from).pick_folder()
            });
        }
        if let Some(d) = winui::picked(ui.ctx(), "torrent-folder") {
            self.folder = d.display().to_string();
            self.folder_edited = true;
        }
        let mut create_subfolder = self.create_subfolder && self.rename.is_dir;
        let create = winui::checkbox_until(
            ui,
            pos2(o.x + fx, o.y + 389.0),
            &mut create_subfolder,
            // i18n: Add torrent: keep a multi-file torrent inside its own outer folder; untick to use Save to directly
            "Create a folder for this torrent",
            has && self.rename.is_dir && !busy && allow_subfolder_choice,
            Some(o.x + right),
        );
        let create = winui::why_disabled(
            create,
            !allow_subfolder_choice,
            // i18n: tooltip of the greyed "Create a folder for this torrent" checkbox: debrid downloads cannot use it
            crate::i18n::mark("This option is available for direct BitTorrent downloads"),
        );
        if create.clicked() {
            self.create_subfolder = create_subfolder;
            self.layout_changed();
        }
        // A multi-file torrent without an outer folder has no folder name to edit.
        let can_rename = self.can_rename();
        // Rename row (`Rename`: main name + extension) below `Save to` (#517).
        if self.rename.draw(
            ui,
            &p,
            o,
            fx,
            right,
            417.0,
            has && can_rename,
            busy,
            &mut self.meta,
        ) {
            self.rebuild_files();
        }
        if let Some(m) = &self.meta {
            let goes = crate::torrents::dest_for(
                m,
                &crate::dialogs::resolve_path(&self.folder),
                None,
                self.create_subfolder,
            );
            let s = crate::i18n::fmt(
                // i18n: {folder} = the folder the torrent's files are saved in
                crate::i18n::t("Files go to: {folder}"),
                &[("folder", &crate::i18n::ltr(&goes.display().to_string()))],
            );
            let (rect, cut) =
                winui::text_fit(&p, o.x + fx, o.y + 454.0, &s, winui::MUTED(), o.x + right);
            if cut {
                winui::full_on_hover(ui, rect, "torrent-goes", &s);
            }
        }

        // The bottom row, each button as wide as its label in this language (#192).
        let [now_at, later_at, cancel_at] = winui::buttons_to_right(
            &p,
            right,
            6.0,
            &[("Download Now", 105.0), ("Later", 91.0), ("Cancel", 91.0)],
            160.0,
        )[..] else {
            unreachable!("three buttons")
        };
        // #39: its files' start first, to watch a video while it downloads (also later, from
        // its right-click menu). Its caption stops before the buttons.
        let phone = crate::app::phone::active(ui.ctx());
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 484.0),
            &mut self.in_order,
            // i18n: Add torrent, a checkbox: download the files from their start, to watch a video while it downloads
            "Download in order",
            has,
            Some(o.x + if phone { right } else { now_at.0 }),
        );
        // A phone: big buttons across the page under it, Download Now first.
        let (now_r, later_r, cancel_r) = if phone {
            let (b, _) = crate::app::phone::button_rects(o, 510.0, right + 11.0, 3, true);
            (b[0], b[1], b[2])
        } else {
            (
                r(o, now_at.0, 480.0, now_at.1, 21.0),
                r(o, later_at.0, 480.0, later_at.1, 21.0),
                r(o, cancel_at.0, 480.0, cancel_at.1, 21.0),
            )
        };
        let ready = has
            && count > 0
            && !self.folder.trim().is_empty()
            && !busy
            && (!self.can_rename() || self.rename.candidate_error().is_none());
        // The torrent is in the list and brings new trackers (#2738): Add trackers takes Download
        // Now's place (one button there, so one widget gets its clicks); Later stays greyed.
        let offers = self.offers_trackers();
        let now = !offers
            && (winui::button(ui, now_r, "Download Now", kind(ready, true), false, None).clicked()
                || (ready && winui::enter_pressed(ui))
                || (ready && std::mem::take(&mut self.press_now)));
        let later = winui::button(
            ui,
            later_r,
            // i18n: button: add it now, start downloading later
            "Later",
            kind(ready, false),
            false,
            None,
        )
        .clicked();
        if offers {
            let add = winui::button(
                ui,
                now_r,
                // i18n: Add torrent, a button: add the new trackers to the torrent already in the download list
                "Add trackers",
                ButtonKind::Default,
                false,
                None,
            )
            .clicked()
                || winui::enter_pressed(ui);
            let cancel =
                winui::button(ui, cancel_r, "Cancel", ButtonKind::Normal, false, None).clicked();
            if add {
                self.give_duplicate_trackers();
                return Outcome::Closed;
            }
            if cancel || winui::escape_pressed(ui) {
                return Outcome::Closed;
            }
            return Outcome::Open;
        }
        let cancel =
            winui::button(ui, cancel_r, "Cancel", ButtonKind::Normal, false, None).clicked();
        if cancel || winui::escape_pressed(ui) {
            return Outcome::Closed;
        }
        if ready && (now || later) {
            self.start_now = Some(now);
            return Outcome::Done(());
        }
        Outcome::Open
    }

    /// The torrent is in the list already and the new source brings trackers it lacks.
    fn offers_trackers(&self) -> bool {
        self.duplicate
            .as_ref()
            .is_some_and(|d| !d.trackers.is_empty())
    }

    /// Add trackers chosen: they go to the list's torrent (`take_trackers`).
    fn give_duplicate_trackers(&mut self) {
        if let Some(d) = self.duplicate.take().filter(|d| !d.trackers.is_empty()) {
            self.give_trackers = Some((d.hash, d.trackers));
        }
    }

    fn selection(&self) -> (usize, u64) {
        let Some(m) = &self.meta else { return (0, 0) };
        m.files
            .iter()
            .zip(&self.chosen)
            .filter(|(f, c)| **c && !f.padding)
            .fold((0, 0), |(n, b), (f, _)| (n + 1, b + f.size))
    }

    /// The file tree (filetreeview.rs): folders open and close, every level has a checkbox (a
    /// folder's is mixed when only some files inside are chosen; ticking it chooses or clears
    /// them all, or while searching those it shows); sizes on the right; scrolled by the wheel
    /// a row at a time. While looking up: a spinner.
    fn file_list(&mut self, ui: &mut Ui, list: Rect) {
        let p = ui.painter().clone();
        // Laid out in English (`list` comes on screen).
        let (body, cols) = crate::filetreeview::FileTreeView::frame(
            ui,
            list,
            None,
            true,
            self.files.as_ref().map(|v| &v.tree),
        );
        let body = winui::rect(body);

        if self.lookup.is_some() {
            let c = body.center();
            let centred = |s: &str, y: f32, color: Color32| {
                let w = winui::text_width(&p, s);
                text(&p, c.x - w / 2.0, y, s, color);
            };
            let progress = self.progress.as_ref().filter(|_| self.from_magnet);
            let Some(progress) = progress else {
                spinner(ui, pos2(c.x, c.y - 14.0), 12.0);
                centred(
                    crate::i18n::t("Reading the file list..."),
                    c.y + 22.0,
                    winui::MUTED(),
                );
                return;
            };
            // A magnet (#92): what is happening, where the peers come from, and after a while
            // without one, what may be wrong.
            spinner(ui, pos2(c.x, c.y - 34.0), 12.0);
            let secs = self.started.map_or(0, |s| s.elapsed().as_secs());
            let (now, sources, hint) = lookup_lines(&progress.status(), secs);
            centred(&now, c.y + 2.0, winui::TEXT());
            centred(&sources, c.y + 22.0, winui::MUTED());
            if let Some(hint) = hint {
                winui::paragraph(
                    &p,
                    body.left() + 24.0,
                    c.y + 52.0,
                    hint,
                    winui::MUTED(),
                    body.right() - 24.0,
                    16.0,
                );
            }
            return;
        }
        if self.meta.is_none() {
            // The torrent is in the list and brings new trackers (#2738): no files to choose.
            let (title, text) = if self.offers_trackers() {
                (
                    // i18n: Add torrent: the title in the empty list of files when the torrent is already in the download list
                    crate::i18n::mark("Already in the download list"),
                    // i18n: Add torrent: under "Already in the download list"; "Add trackers" is the button: use its translation
                    crate::i18n::mark(
                        "Add trackers gives the torrent in the list the new trackers.",
                    ),
                )
            } else {
                (
                    // i18n: Add torrent: the title in the empty list of files, before a torrent is read
                    crate::i18n::mark("No torrent yet"),
                    // i18n: "Look up" is the button that reads the torrent: use its translation
                    crate::i18n::mark(
                        "Paste a magnet link or choose a .torrent file, then Look up.",
                    ),
                )
            };
            winui::empty_state(
                ui,
                &p,
                winui::rect(body),
                crate::icons::EmptyIcon::Torrent,
                title,
                text,
                None,
                "torrent-empty",
            );
            return;
        }
        if let Some(view) = &mut self.files {
            view.list(ui, winui::rect(body), None, &cols);
        }
    }

    /// What the tree's ticks and priorities changed, into `chosen` and `levels` (what Download
    /// adds; the phone's tree).
    fn take_ticks(&mut self) {
        let Some(view) = &mut self.files else { return };
        if view.tree.take_changed() {
            for (i, c) in self.chosen.iter_mut().enumerate() {
                *c = view.tree.is_chosen(i);
            }
            self.phone.tree = None;
        }
        if view.tree.take_priorities_changed() {
            self.levels = view.tree.priorities();
            self.phone.tree = None;
        }
    }
}

/// Torrent settings (ours, D-018): sharing after a torrent finishes, whether Windows opens
/// magnet links and .torrent files with MDM (both off by default), and the torrent engine's
/// network (#40: what it does on the network is the person's to choose).
pub struct TorrentSettings {
    share: bool,
    assoc: bool,
    save_torrent_file: bool,
    /// Whether Windows Firewall lets other peers connect (#1663), read when the window opens.
    firewall: crate::firewall::Watch,
    firewall_read: bool,
    /// "Leave magnet links to another program" (#2669).
    no_magnets: bool,
    net: Net,
    /// The port box's text (digits; empty: any).
    port: String,
    /// Proxy / Socks has a SOCKS5 proxy torrents can use.
    socks: bool,
    /// "Limit uploading to": on, and the KBytes/sec box's text.
    upload_on: bool,
    upload_kb: String,
    /// #2577: "Use at most half of my upload speed", the last measure (for the line under it),
    /// and "Pause sharing on metered connections".
    upload_auto: bool,
    measured: Option<crate::sharecap::Measured>,
    metered: bool,
    /// Seeding limits: on, and their boxes' text (the ratio as typed, "2.00"; minutes).
    stop_ratio_on: bool,
    stop_ratio: String,
    stop_min_on: bool,
    stop_min: String,
    /// Discussion #2746: stop once this many other seeds have the whole torrent; on, and the box.
    stop_seeds_on: bool,
    stop_seeds: String,
    /// The open Own trackers sub-window (#1959), when the user clicks Own trackers...
    own_trackers: Option<TrackerBox>,
    /// Banned peers… (#2738): the addresses torrents never connect to, one a line.
    banned_box: Option<TrackerBox>,
    /// A phone's page (phone.rs): the dialog or form over it, and the settings it changed
    /// (applied at once).
    phone_dialog: Option<(PhoneEdit, crate::phonekit::Dialog)>,
    phone_form: Option<(Option<usize>, crate::phonekit::Form)>,
    applied: Option<TorrentChoice>,
    /// The desktop's tab shown ([`TABS`]).
    tab: usize,
}

/// What a phone's Torrent settings page edits in a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhoneEdit {
    Blocklist,
    PublicList,
    /// The watched folder for .torrent files (#2738).
    WatchDir,
}

/// Torrent settings' guard rails for sharing (#2577) as OK gives them
/// (`Settings::torrent_upload_auto`, `Settings::torrent_metered_pause`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guards {
    pub upload_auto: bool,
    pub metered: bool,
}

/// Torrent settings' seeding limits as OK gives them (`Settings::torrent_stop_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seeding {
    pub ratio_on: bool,
    /// Hundredths: 200 is 2.00.
    pub ratio: u32,
    pub minutes_on: bool,
    pub minutes: u32,
    /// Discussion #2746: other seeds that have the whole torrent, at least 1.
    pub seeds_on: bool,
    pub seeds: u32,
}

/// Torrent settings → Encryption (#2654), in the list's order.
pub const ENCRYPTION: [&str; 3] = [
    // i18n: Torrent settings → Encryption: encrypt connections to peers, but connect to peers without encryption too
    crate::i18n::mark("Prefer encrypted connections"),
    // i18n: Torrent settings → Encryption: connect only to peers that encrypt (fewer peers)
    crate::i18n::mark("Require encrypted connections"),
    // i18n: Torrent settings → Encryption: never encrypt connections to peers
    crate::i18n::mark("Off (plain connections only)"),
];
const ENCRYPTION_OF: [mdm_torrent::Encryption; 3] = [
    mdm_torrent::Encryption::Prefer,
    mdm_torrent::Encryption::Require,
    mdm_torrent::Encryption::Disabled,
];

/// The [`ENCRYPTION`] item of `e`.
pub(crate) fn encryption_index(e: mdm_torrent::Encryption) -> usize {
    ENCRYPTION_OF.iter().position(|x| *x == e).unwrap_or(0)
}

/// The policy of [`ENCRYPTION`]'s item `i` (past its end: the last).
pub(crate) fn encryption_of(i: usize) -> mdm_torrent::Encryption {
    ENCRYPTION_OF[i.min(ENCRYPTION_OF.len() - 1)]
}

/// A typed share ratio ("2", "1.5", "0,75") in hundredths, at least 0.01; None when it isn't a
/// number.
pub(crate) fn ratio_hundredths(s: &str) -> Option<u32> {
    let v: f64 = s.trim().replace(',', ".").parse().ok()?;
    (v.is_finite() && v > 0.0).then(|| ((v * 100.0).round() as u32).clamp(1, 1_000_000))
}

/// Torrent settings → its network part: the settings' `torrent_*` fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    pub incoming: bool,
    pub upnp: bool,
    pub port: u16,
    pub utp: bool,
    pub dht: bool,
    pub lsd: bool,
    /// Protocol encryption (#2654).
    pub encryption: mdm_torrent::Encryption,
    pub proxy: bool,
    pub blocklist: String,
    pub stop_idle: bool,
    /// The public tracker list (#1776): on, and its address (the default list's when none is
    /// given).
    pub public_trackers: bool,
    pub public_list: String,
    /// User's own trackers (#1959), added to every new public torrent.
    pub extra_trackers: Vec<String>,
    /// The watched folder for .torrent files (#2738; empty: none), and whether its files are
    /// added without asking.
    pub watch_dir: String,
    pub watch_quiet: bool,
    /// Peers banned by hand (#2738), by address.
    pub banned: Vec<String>,
}

impl Net {
    pub fn of(s: &crate::settings::Settings) -> Net {
        Net {
            incoming: s.torrent_incoming,
            upnp: s.torrent_upnp,
            port: s.torrent_port,
            utp: s.torrent_utp,
            dht: s.torrent_dht,
            lsd: s.torrent_lsd,
            encryption: s.torrent_encryption,
            proxy: s.torrent_proxy,
            blocklist: s.torrent_blocklist.clone(),
            stop_idle: s.torrent_stop_idle,
            public_trackers: s.torrent_public_trackers,
            public_list: s.public_trackers_list().to_owned(),
            extra_trackers: s.torrent_extra_trackers.clone(),
            watch_dir: s.torrent_watch_dir.clone(),
            watch_quiet: s.torrent_watch_quiet,
            banned: s.torrent_banned.clone(),
        }
    }

    pub fn apply(self, s: &mut crate::settings::Settings) {
        s.torrent_incoming = self.incoming;
        s.torrent_upnp = self.upnp;
        s.torrent_port = self.port;
        s.torrent_utp = self.utp;
        s.torrent_dht = self.dht;
        s.torrent_lsd = self.lsd;
        s.torrent_encryption = self.encryption;
        s.torrent_proxy = self.proxy;
        s.torrent_blocklist = self.blocklist.trim().to_owned();
        s.torrent_stop_idle = self.stop_idle;
        s.torrent_public_trackers = self.public_trackers;
        // The default list is saved as none given: a later release's default then applies.
        let list = self.public_list.trim();
        s.torrent_public_trackers_url = if list == mdm_torrent::public_trackers::DEFAULT_LIST {
            String::new()
        } else {
            list.to_owned()
        };
        s.torrent_extra_trackers = self.extra_trackers;
        s.torrent_watch_dir = self.watch_dir.trim().to_owned();
        s.torrent_watch_quiet = self.watch_quiet;
        s.torrent_banned = self.banned;
    }
}

/// Torrent settings' line about Windows Firewall (#1663): its height, Windows only (Linux and
/// macOS ask no such per-program question about incoming connections).
const FIREWALL_ROW: f32 = if cfg!(windows) { 24.0 } else { 0.0 };

/// Torrent settings' tabs (#2738), in their order: the name `/show torrent-settings:<name>`
/// opens, and the tab's title. Every setting is on one of them
/// (`tests::every_setting_is_on_exactly_one_tab`).
pub const TABS: [(&str, &str); 5] = [
    (
        "general",
        // i18n: Torrent settings: tab title: what opens magnet links and .torrent files, and a watched folder
        crate::i18n::mark("General"),
    ),
    // Translated in its own context ([`tab_title`]): the row without one is a torrent's status,
    // "sharing now", which several languages word as a verb.
    ("sharing", "Sharing"),
    (
        "connection",
        // i18n: Torrent settings: tab title: how other peers reach MDM (incoming connections, port, proxy)
        crate::i18n::mark("Connection"),
    ),
    (
        "peers",
        // i18n: Torrent settings: tab title: finding peers, encryption, blocked and banned peers
        crate::i18n::mark("Peers"),
    ),
    (
        "trackers",
        // i18n: Torrent settings: tab title: the public tracker list and the user's own trackers
        crate::i18n::mark("Trackers"),
    ),
];
const TAB_GENERAL: usize = 0;
const TAB_SHARING: usize = 1;
const TAB_CONNECTION: usize = 2;
const TAB_PEERS: usize = 3;
const TAB_TRACKERS: usize = 4;

/// Tab `i`'s title as translated ([`TABS`]). Sharing has a row of its own, context "tab": the
/// title of the settings about sharing, never the status of a torrent being shared.
fn tab_title(i: usize) -> &'static str {
    if i == TAB_SHARING {
        // i18n: Torrent settings: tab title: settings about sharing/seeding (sharing finished torrents, where it stops, and the upload speed); a noun or heading, not the status "sharing now"
        crate::i18n::tc("tab", "Sharing")
    } else {
        crate::i18n::t(TABS[i].1)
    }
}

/// The desktop's Torrent settings window: its width, the tab control's pane (x 10, y 8) and the
/// OK and Cancel row under it. A page's controls are placed from `PAGE` (English, from the
/// window's origin), within x 14..456 and y 16..(`PANE_H` − 36) of it.
const WIDTH: f32 = 490.0;
const PANE_H: f32 = 252.0;
const PAGE: egui::Vec2 = egui::vec2(8.0, 24.0);
/// Where a page's captions stop (English, from `PAGE`): 13 px inside the pane's right edge.
const PAGE_RIGHT: f32 = 458.0;
const BUTTONS_Y: f32 = PANE_H + 16.0;

/// Torrent settings' line about Windows Firewall (#1663), under "Connect over uTP too", its
/// button's top at `y` on the page at `o`: whether MDM's rules are there, and Allow... (one
/// administrator prompt) or Remove. `incoming`: the window's Accept incoming connections, on and
/// not through the proxy (Allow needs it).
#[cfg(windows)]
fn firewall_row(
    ui: &mut egui::Ui,
    p: &egui::Painter,
    o: egui::Pos2,
    y: f32,
    watch: &crate::firewall::Watch,
    incoming: bool,
) {
    use crate::firewall::State;
    let state = watch.now();
    let line = match state {
        // i18n: Torrent settings, under "Connect over uTP too": Windows Firewall's rules for MDM are being read
        State::Checking => crate::i18n::t("Windows Firewall: checking..."),
        // i18n: Torrent settings: Windows Firewall has MDM's rule, other peers can connect
        State::Allowed => crate::i18n::t("Windows Firewall lets other peers connect."),
        // i18n: Torrent settings: Windows Firewall has no rule for MDM, it may block peers that connect
        State::Missing => crate::i18n::t("Windows Firewall may block peers that connect."),
        // i18n: Torrent settings: waiting for Windows' administrator prompt and the change
        State::Changing => crate::i18n::t("Waiting for Windows..."),
        // i18n: Torrent settings: Windows Firewall's rules couldn't be read (another firewall, a policy)
        State::Unknown => crate::i18n::t("Windows Firewall's rules couldn't be read."),
    };
    let (label, add) = match state {
        // i18n: Torrent settings: button that takes MDM's Windows Firewall rule away (asks Windows for an administrator's permission)
        State::Allowed => (crate::i18n::mark("Remove rule"), false),
        // i18n: Torrent settings: button that adds MDM's Windows Firewall rule (asks Windows for an administrator's permission)
        _ => (crate::i18n::mark("Allow..."), true),
    };
    let can = match state {
        State::Allowed => true,
        State::Missing => incoming,
        _ => false,
    };
    let at = winui::button_fit_width(p, label, 80.0, 140.0);
    winui::fit(
        ui,
        p,
        o.x + 32.0,
        o.y + y + 14.0,
        line,
        if incoming {
            winui::TEXT()
        } else {
            winui::MUTED()
        },
        o.x + 450.0 - at,
        ("torrent-settings", 21),
    );
    let kind = if can {
        ButtonKind::Normal
    } else {
        ButtonKind::Disabled
    };
    if winui::button(ui, r(o, 456.0 - at, y, at, 21.0), label, kind, false, None).clicked() && can {
        watch.change(add, ui.ctx());
    }
}

/// What OK gives: keep sharing, associations, saving .torrent links as normal downloads, the
/// network, the upload limit (on, KBytes/sec).
pub struct TorrentChoice {
    pub share: bool,
    pub assoc: bool,
    pub save_torrent_file: bool,
    /// "Leave magnet links to another program" (#2669).
    pub no_magnets: bool,
    pub net: Net,
    pub upload: (bool, u64),
    pub seeding: Seeding,
    pub guards: Guards,
}

impl TorrentSettings {
    pub fn new(s: &crate::settings::Settings) -> Self {
        let net = Net::of(s);
        TorrentSettings {
            share: s.torrent_keep_sharing,
            assoc: s.torrent_associations == Some(true),
            save_torrent_file: s.torrent_save_file,
            firewall: Default::default(),
            firewall_read: false,
            no_magnets: s.torrent_no_magnets,
            port: if net.port == 0 {
                String::new()
            } else {
                net.port.to_string()
            },
            own_trackers: None,
            banned_box: None,
            phone_dialog: None,
            phone_form: None,
            applied: None,
            tab: TAB_GENERAL,
            net,
            socks: s.socks5_proxy().is_some(),
            upload_on: s.torrent_upload_on,
            upload_kb: s.torrent_upload_kb.max(1).to_string(),
            upload_auto: s.torrent_upload_auto,
            measured: s
                .torrent_upload_measured
                .iter()
                .max_by_key(|m| m.at)
                .cloned(),
            metered: s.torrent_metered_pause,
            stop_ratio_on: s.torrent_stop_ratio_on,
            stop_ratio: format!("{:.2}", f64::from(s.torrent_stop_ratio.max(1)) / 100.0),
            stop_min_on: s.torrent_stop_minutes_on,
            stop_min: s.torrent_stop_minutes.max(1).to_string(),
            stop_seeds_on: s.torrent_stop_seeds_on,
            stop_seeds: s.torrent_stop_seeds.max(1).to_string(),
        }
    }

    /// The Banned peers window, while it is open (the desktop's and the phone's): whether OK
    /// took a list.
    fn banned_window(&mut self, ctx: &egui::Context) -> bool {
        let Some(box_) = &mut self.banned_box else {
            return false;
        };
        match box_.show(
            ctx,
            "banned-peers",
            // i18n: Banned peers window title
            crate::i18n::t("Banned peers"),
            // i18n: Banned peers: above the multi-line box
            crate::i18n::t("Addresses torrents never connect to, one a line:"),
            // i18n: Banned peers: under the box; a peer banned from a torrent's Peers tab lands in this list
            crate::i18n::t(
                "Ban this peer in a torrent's Peers tab adds one. A line taken away is lifted when no torrent is running.",
            ),
            "torrent-banned-peers",
            true,
        ) {
            Outcome::Open => false,
            Outcome::Closed => {
                self.banned_box = None;
                false
            }
            Outcome::Done(list) => {
                self.net.banned = list;
                self.banned_box = None;
                true
            }
        }
    }

    /// Banned peers… (`/show torrent-settings:banned`, the docs' screenshots, too), over the
    /// Peers tab, which has its button.
    pub fn open_banned(&mut self) {
        self.tab = TAB_PEERS;
        if self.banned_box.is_none() {
            self.banned_box = Some(TrackerBox::banned(self.net.banned.join("\n")));
        }
    }

    /// Own trackers… (`/show torrent-settings:own-trackers`), over the Trackers tab, which has
    /// its button.
    pub fn open_own_trackers(&mut self) {
        self.tab = TAB_TRACKERS;
        if self.own_trackers.is_none() {
            self.own_trackers = Some(TrackerBox::new(self.net.extra_trackers.join("\n")));
        }
    }

    /// Shows the tab `name` names ([`TABS`]; `/show torrent-settings:<name>`): whether one does.
    pub fn open_tab(&mut self, name: &str) -> bool {
        match TABS.iter().position(|(key, _)| *key == name) {
            Some(i) => {
                self.tab = i;
                true
            }
            None => false,
        }
    }

    /// What OK gives: the settings as the window has them.
    fn choice(&self) -> TorrentChoice {
        let mut net = self.net.clone();
        net.port = self.port.parse().unwrap_or(0);
        TorrentChoice {
            share: self.share,
            assoc: self.assoc,
            save_torrent_file: self.save_torrent_file,
            no_magnets: self.no_magnets,
            net,
            upload: (self.upload_on, self.upload_kb.parse().unwrap_or(0).max(1)),
            seeding: Seeding {
                ratio_on: self.stop_ratio_on,
                // Not a number: the default, 1.00.
                ratio: ratio_hundredths(&self.stop_ratio).unwrap_or(100),
                minutes_on: self.stop_min_on,
                minutes: self.stop_min.parse().unwrap_or(0).max(1),
                seeds_on: self.stop_seeds_on,
                seeds: self.stop_seeds.parse().unwrap_or(0).max(1),
            },
            guards: Guards {
                upload_auto: self.upload_auto,
                metered: self.metered,
            },
        }
    }

    /// The line under "Use at most half of my upload speed": what was measured last and what
    /// torrents may use of it, or when it is measured (#2577).
    fn measured_text(&self) -> String {
        match &self.measured {
            Some(m) if m.bounded => crate::i18n::fmt(
                // i18n: Torrent settings, under "Use at most half of my upload speed": the measure was held back by the upload limit above, which applies; {speed} = e.g. 100 KB/sec
                crate::i18n::t(
                    "Measured {speed}, held back by your limit above: your limit applies.",
                ),
                &[("speed", &crate::model::rate(m.bps as f64))],
            ),
            Some(m) => crate::i18n::fmt(
                // i18n: Torrent settings, under "Use at most half of my upload speed": {speed} = the upload speed measured last (e.g. 2.4 MB/sec), {cap} = half of it (e.g. 1.2 MB/sec)
                crate::i18n::t("Measured: {speed}. Torrents upload at most {cap}."),
                &[
                    ("speed", &crate::model::rate(m.bps as f64)),
                    (
                        "cap",
                        &crate::model::rate(crate::sharecap::cap_of(m.bps) as f64),
                    ),
                ],
            ),
            None => crate::i18n::t(
                // i18n: Torrent settings, under "Use at most half of my upload speed": nothing measured yet; MDM measures for 30 seconds the first time sharing starts on a network
                "Measured for 30 seconds the first time a torrent shares on each network.",
            )
            .to_owned(),
        }
    }

    /// The settings a phone's page changed since the last frame (applied at once; it stays open).
    pub fn take_applied(&mut self) -> Option<TorrentChoice> {
        self.applied.take()
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<TorrentChoice> {
        // A phone: a page of rows, each change applied at once (phone.rs). Sharing, the
        // connection and the speed are Settings → Torrents' own rows; this page has the rest.
        if crate::app::phone::active(ctx) {
            return self.phone_show(ctx);
        }
        let mut ask = PageAsk::default();
        let modal = self.own_trackers.is_some() || self.banned_box.is_some();
        // #1663: Windows Firewall read once the window opens (off this thread).
        if cfg!(windows) && !std::mem::replace(&mut self.firewall_read, true) {
            self.firewall.check(ctx);
        }
        let measured = self.measured_text();
        let out = window(
            ctx,
            "torrent-settings",
            "Torrent settings",
            [WIDTH, BUTTONS_Y + 32.0],
            false,
            winui::BG(),
            |ui, o| {
                // #2738: tabs, as Options and the other windows with pages have them (the
                // shared light tab control), instead of one long page.
                if let Some(i) = self.tab_strip(ui, o).filter(|_| !modal) {
                    self.tab = i;
                }
                ask = self.page(ui, o + PAGE, modal, &measured);
                let ok = winui::button(
                    ui,
                    r(o, WIDTH - 172.0, BUTTONS_Y, 77.0, 21.0),
                    "OK",
                    ButtonKind::Default,
                    modal,
                    None,
                )
                .clicked();
                let cancel = winui::button(
                    ui,
                    r(o, WIDTH - 89.0, BUTTONS_Y, 77.0, 21.0),
                    "Cancel",
                    ButtonKind::Normal,
                    modal,
                    None,
                )
                .clicked();
                if modal {
                    Outcome::Open
                } else if cancel || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if ok || winui::enter_pressed(ui) {
                    Outcome::Done(self.choice())
                } else {
                    Outcome::Open
                }
            },
        );
        if ask.own_trackers && !modal {
            self.open_own_trackers();
        }
        if ask.banned && !modal {
            self.open_banned();
        }
        self.banned_window(ctx);
        if let Some(box_) = &mut self.own_trackers {
            match box_.show(
                ctx,
                "own-trackers",
                // i18n: Own trackers window title
                crate::i18n::t("Own trackers"),
                // i18n: Own trackers: above the multi-line box
                crate::i18n::t("Your own trackers for new public torrents, one address a line:"),
                // i18n: Own trackers: under the box
                crate::i18n::t(
                    "Never added to private torrents. Existing torrents stay as they are.",
                ),
                "torrent-extra-trackers",
                true,
            ) {
                Outcome::Open => {}
                Outcome::Closed => self.own_trackers = None,
                Outcome::Done(list) => {
                    self.net.extra_trackers = list;
                    self.own_trackers = None;
                }
            }
        }
        out
    }

    /// The tab strip over the page (the light tab control, sized to the titles as translated),
    /// and Ctrl+Tab / Ctrl+Page Down through the tabs: the tab chosen.
    fn tab_strip(&self, ui: &mut egui::Ui, o: egui::Pos2) -> Option<usize> {
        let p = ui.painter().clone();
        // Translated here (tabs_light's own translation knows no context: Sharing has one).
        let labels: [&str; TABS.len()] = std::array::from_fn(tab_title);
        let light: Vec<winui::LightTab> = winui::tab_row(&p, &labels, 12.0, WIDTH - 12.0, 2.0, 8.0)
            .into_iter()
            .zip(labels)
            .map(|((x0, x1, _), label)| winui::LightTab {
                label,
                sel: (x0 - 2.0, x1 + 2.0),
                unsel: (x0, x1),
            })
            .collect();
        winui::tabs_light(
            ui,
            o,
            r(o, 10.0, 8.0, WIDTH - 18.0, PANE_H),
            &light,
            self.tab,
        )
        .or_else(|| winui::tab_keys(ui, TABS.len(), self.tab))
    }

    /// The tab shown, its controls placed from `o` ([`PAGE`]): what its buttons ask for.
    fn page(&mut self, ui: &mut egui::Ui, o: egui::Pos2, modal: bool, measured: &str) -> PageAsk {
        match self.tab {
            TAB_SHARING => {
                self.sharing_page(ui, o, measured);
                PageAsk::default()
            }
            TAB_CONNECTION => {
                self.connection_page(ui, o);
                PageAsk::default()
            }
            TAB_PEERS => self.peers_page(ui, o, modal),
            TAB_TRACKERS => self.trackers_page(ui, o, modal),
            _ => {
                self.general_page(ui, o);
                PageAsk::default()
            }
        }
    }

    /// General: what opens magnet links and .torrent files, and the watched folder.
    fn general_page(&mut self, ui: &mut egui::Ui, o: egui::Pos2) {
        let p = ui.painter().clone();
        let until = Some(o.x + PAGE_RIGHT);
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 16.0),
            &mut self.assoc,
            "Open magnet links and .torrent files with Mister Download Manager",
            true,
            until,
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + 44.0,
            // What the switch does is the system's: Windows asks per account, macOS and
            // Linux register MDM as the handler.
            if cfg!(windows) {
                crate::i18n::t(
                    "For your Windows account only. Another app chosen in \"Open with\" stays first.",
                )
            } else {
                // i18n: Torrent settings, under the switch that makes MDM open magnet links and .torrent files (macOS, Linux)
                crate::i18n::t("For your account only. Another app set as the default stays first.")
            },
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 2),
        );
        // #1958: no line under it; what it leaves alone is on hover.
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 58.0),
            &mut self.save_torrent_file,
            // i18n: Torrent settings: download http/https .torrent links as normal files instead of opening Add torrent (#1958)
            "Save .torrent links as a normal download",
            true,
            until,
        )
        .on_hover_text(crate::i18n::t(
            // i18n: Torrent settings: the hover text of "Save .torrent links as a normal download"
            "Only the .torrent file is downloaded, like any file. Magnet links and .torrent files on this computer are not affected.",
        ));
        // #2669: magnet links stay with another torrent program (the browser's and the
        // system's); .torrent files as the switch above says.
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 80.0),
            &mut self.no_magnets,
            // i18n: Torrent settings: MDM doesn't take magnet links (from the browser or the system); another torrent program gets them
            "Leave magnet links to another program",
            true,
            until,
        )
        .on_hover_text(crate::i18n::t(
            // i18n: Torrent settings: the hover text of "Leave magnet links to another program"
            "Magnet links from the browser and from other apps go to your other torrent program. .torrent files are not affected.",
        ));
        winui::etched_h(&p, o.x + 14.0, o.y + 106.0, 442.0);
        // A watched folder for .torrent files (#2738): empty, none.
        let n = &mut self.net;
        winui::fit(
            ui,
            &p,
            o.x + 14.0,
            o.y + 130.0,
            // i18n: Torrent settings: a folder MDM watches; each .torrent file saved in it is added (empty: none)
            crate::i18n::t("Add the .torrent files saved in this folder:"),
            winui::TEXT(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 12),
        );
        winui::folder_box(
            ui,
            r(o, 14.0, 136.0, 442.0, 22.0),
            &mut n.watch_dir,
            "torrent-watch-dir",
            // i18n: Torrent settings: the watched folder's box when it is empty
            Some(crate::i18n::t("None")),
        );
        winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 164.0),
            &mut n.watch_quiet,
            // i18n: Torrent settings, under the watched folder: add its .torrent files straight away (every file, to the Torrents folder, started) instead of opening Add torrent for each
            "Add them without asking (every file, to the Torrents folder)",
            !n.watch_dir.trim().is_empty(),
            until,
        );
    }

    /// Sharing: keep sharing finished torrents, where it stops, and the upload speed.
    fn sharing_page(&mut self, ui: &mut egui::Ui, o: egui::Pos2, measured: &str) {
        let p = ui.painter().clone();
        let until = Some(o.x + PAGE_RIGHT);
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 16.0),
            &mut self.share,
            "Keep sharing torrents after they finish",
            true,
            until,
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + 44.0,
            crate::i18n::t("Off: a finished torrent stops, like any download."),
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 1),
        );
        // Seeding limits (#39): only while sharing is on; off by default.
        let share = self.share;
        winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 60.0),
            &mut self.stop_ratio_on,
            // i18n: Torrent settings, under "Keep sharing": stop sharing a finished torrent once its share ratio (sent ÷ received) reaches the number in the box after it
            "Stop sharing at a share ratio of",
            share,
            Some(o.x + 326.0),
        );
        winui::edit_right(
            ui,
            r(o, 330.0, 57.0, 60.0, 22.0),
            &mut self.stop_ratio,
            share && self.stop_ratio_on,
        );
        self.stop_ratio
            .retain(|c| c.is_ascii_digit() || c == '.' || c == ',');
        self.stop_ratio.truncate(6);
        winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 84.0),
            &mut self.stop_min_on,
            // i18n: Torrent settings, under "Keep sharing": or stop sharing a finished torrent after sharing it for the number of minutes in the box after it
            "Stop sharing after sharing for",
            share,
            Some(o.x + 326.0),
        );
        winui::edit_right(
            ui,
            r(o, 330.0, 81.0, 60.0, 22.0),
            &mut self.stop_min,
            share && self.stop_min_on,
        );
        self.stop_min.retain(|c| c.is_ascii_digit());
        self.stop_min.truncate(6);
        winui::fit(
            ui,
            &p,
            o.x + 396.0,
            o.y + 96.0,
            // i18n: Torrent settings: the unit after the minutes box
            crate::i18n::t("minutes"),
            if share && self.stop_min_on {
                winui::TEXT()
            } else {
                winui::MUTED()
            },
            o.x + PAGE_RIGHT + 4.0,
            ("torrent-settings", 8),
        );
        // Discussion #2746: enough other seeds have the whole torrent, so this copy isn't
        // needed; counted from the trackers' and the peers' reports.
        winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 108.0),
            &mut self.stop_seeds_on,
            // i18n: Torrent settings, under "Keep sharing": or stop sharing a finished torrent once the number of other seeds (peers that have the whole torrent) reaches the number in the box after it
            "Stop sharing once other seeds reach",
            share,
            Some(o.x + 326.0),
        )
        .on_hover_text(crate::i18n::t(
            // i18n: Torrent settings: the hover text of "Stop sharing once other seeds reach"
            "Seeds are peers that have the whole torrent. MDM counts them from what the trackers report and from the peers it meets.",
        ));
        winui::edit_right(
            ui,
            r(o, 330.0, 105.0, 60.0, 22.0),
            &mut self.stop_seeds,
            share && self.stop_seeds_on,
        );
        self.stop_seeds.retain(|c| c.is_ascii_digit());
        self.stop_seeds.truncate(5);
        // #2577: no sharing over mobile data or a hotspot; on by default.
        winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 132.0),
            &mut self.metered,
            // i18n: Torrent settings, under "Keep sharing": sharing pauses while the internet connection is metered (mobile data, a phone's hotspot, a Wi-Fi marked as metered)
            "Pause sharing on metered connections (mobile data, hotspots)",
            share,
            until,
        );
        winui::etched_h(&p, o.x + 14.0, o.y + 158.0, 442.0);
        // The upload speed: what torrents send while they download and while they share.
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 170.0),
            &mut self.upload_on,
            // i18n: Torrent settings: an upload speed limit for all torrents together, followed by a box with the speed and "KBytes/sec"
            "Limit uploading for all torrents to",
            true,
            Some(o.x + 326.0),
        );
        winui::edit_right(
            ui,
            r(o, 330.0, 167.0, 60.0, 22.0),
            &mut self.upload_kb,
            self.upload_on,
        );
        self.upload_kb.retain(|c| c.is_ascii_digit());
        self.upload_kb.truncate(7);
        winui::fit(
            ui,
            &p,
            o.x + 396.0,
            o.y + 182.0,
            crate::i18n::t("KBytes/sec"),
            if self.upload_on {
                winui::TEXT()
            } else {
                winui::MUTED()
            },
            o.x + PAGE_RIGHT + 4.0,
            ("torrent-settings", 7),
        );
        // #2577: at most half the measured upload speed; on by default.
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 192.0),
            &mut self.upload_auto,
            // i18n: Torrent settings: all torrents together upload at most half of the connection's upload speed, which MDM measures
            "Use at most half of my upload speed (measured automatically)",
            true,
            until,
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + 220.0,
            measured,
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 11),
        );
    }

    /// Connection: how other peers reach MDM, the proxy, and when the engine stops.
    fn connection_page(&mut self, ui: &mut egui::Ui, o: egui::Pos2) {
        let p = ui.painter().clone();
        let until = Some(o.x + PAGE_RIGHT);
        let fw = FIREWALL_ROW;
        let n = &mut self.net;
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 16.0),
            &mut n.incoming,
            // i18n: Torrent settings: other peers may connect to this computer
            "Accept incoming connections",
            true,
            Some(o.x + 330.0),
        );
        winui::text_right(
            &p,
            o.x + 380.0,
            o.y + 28.0,
            // i18n: Torrent settings: the port to listen on (empty: any)
            crate::i18n::t("Port:"),
            winui::TEXT(),
        );
        winui::edit(
            ui,
            r(o, 386.0, 14.0, 70.0, 22.0),
            &mut self.port,
            n.incoming,
            false,
        );
        self.port.retain(|c| c.is_ascii_digit());
        self.port.truncate(5);
        winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 38.0),
            &mut n.upnp,
            // i18n: Torrent settings: ask the router (UPnP) to forward the port
            "Map the port on the router (UPnP)",
            n.incoming,
            until,
        );
        // uTP rides on the listening port: librqbit's uTP socket is the listener's, so with
        // incoming connections off there is none, and a SOCKS5 proxy carries TCP only (with it
        // the session doesn't listen either). Greyed, it shows what the engine does then (off),
        // and the choice is kept for when it can apply again.
        let can_utp = n.incoming && !n.proxy;
        let mut off = false;
        let utp = winui::checkbox_until(
            ui,
            pos2(o.x + 32.0, o.y + 60.0),
            if can_utp { &mut n.utp } else { &mut off },
            // i18n: Torrent settings: uTP, BitTorrent over UDP, which many peers use (more peers, often faster)
            "Connect over uTP too (UDP)",
            can_utp,
            until,
        );
        if n.proxy {
            winui::why_disabled(
                utp,
                true,
                // i18n: why "Connect over uTP too" is greyed in Torrent settings: the proxy is on
                "Off with the proxy: uTP goes over UDP, which a SOCKS5 proxy doesn't carry",
            );
        } else if !n.incoming {
            winui::why_disabled(
                utp,
                true,
                // i18n: why "Connect over uTP too" is greyed in Torrent settings: incoming connections are off
                "uTP uses the port for incoming connections: turn on Accept incoming connections",
            );
        } else {
            utp.on_hover_text(crate::i18n::t(
                // i18n: Torrent settings: the hover text of "Connect over uTP too (UDP)"
                "Many peers take only uTP. Without it, MDM can't reach them.",
            ));
        }
        // #1663: whether Windows Firewall lets other peers connect to MDM, and Allow... or
        // Remove (one administrator prompt). Windows only (`FIREWALL_ROW`).
        #[cfg(windows)]
        firewall_row(ui, &p, o, 82.0, &self.firewall, n.incoming && !n.proxy);
        winui::etched_h(&p, o.x + 14.0, o.y + fw + 84.0, 442.0);
        // Asked for once and since gone from Proxy / Socks: it stays on (and torrents don't
        // start) until turned off here.
        let can_proxy = self.socks || n.proxy;
        let proxy = winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + fw + 94.0),
            &mut n.proxy,
            // i18n: Torrent settings: use the SOCKS5 proxy set in Options → Proxy / Socks
            "Use the proxy (Options → Proxy / Socks, SOCKS5)",
            can_proxy,
            until,
        );
        winui::why_disabled(
            proxy,
            !can_proxy,
            // i18n: why "Use the proxy" is greyed in Torrent settings
            "Set a SOCKS5 proxy in Options → Proxy / Socks (Manual, Type SOCKS5) first",
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + fw + 122.0,
            // i18n: Torrent settings, under "Use the proxy"
            crate::i18n::t("With it, incoming connections, the DHT and local peers are off."),
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 4),
        );
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + fw + 136.0),
            &mut n.stop_idle,
            // i18n: Torrent settings: stop listening when nothing needs the torrent engine
            "Stop the torrent engine when no torrent is running",
            true,
            until,
        );
    }

    /// Peers: finding them, encryption, the blocklist and Banned peers...
    fn peers_page(&mut self, ui: &mut egui::Ui, o: egui::Pos2, modal: bool) -> PageAsk {
        let p = ui.painter().clone();
        let until = Some(o.x + PAGE_RIGHT);
        let n = &mut self.net;
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 16.0),
            &mut n.dht,
            // i18n: Torrent settings: the DHT, the network peers use to find each other
            "Find peers through the DHT",
            true,
            until,
        );
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 38.0),
            &mut n.lsd,
            // i18n: Torrent settings: local peer discovery
            "Find peers on the local network",
            true,
            until,
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + 66.0,
            // i18n: Torrent settings, under "Find peers on the local network"
            crate::i18n::t("It tells the computers on your network which torrents you have."),
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 3),
        );
        // #2654: protocol encryption (MSE/PE, RC4), both ways, over TCP and uTP.
        winui::fit(
            ui,
            &p,
            o.x + 14.0,
            o.y + 96.0,
            // i18n: Torrent settings: the caption before the encryption choice (connections to peers encrypted or not)
            crate::i18n::t("Encryption:"),
            winui::TEXT(),
            o.x + 196.0,
            ("torrent-settings", 13),
        );
        if let Some(i) = winui::combo_light_named(
            ui,
            r(o, 200.0, 82.0, 256.0, 21.0),
            &ENCRYPTION,
            encryption_index(n.encryption),
            true,
            "torrent-encryption",
            "Encryption:",
        ) {
            n.encryption = encryption_of(i);
        }
        winui::etched_h(&p, o.x + 14.0, o.y + 114.0, 442.0);
        winui::fit(
            ui,
            &p,
            o.x + 14.0,
            o.y + 138.0,
            // i18n: Torrent settings: the address of an IP blocklist (empty: none)
            crate::i18n::t("Block the addresses in this list (P2P or eMule format):"),
            winui::TEXT(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 5),
        );
        winui::edit(
            ui,
            r(o, 14.0, 144.0, 442.0, 22.0),
            &mut n.blocklist,
            true,
            false,
        );
        winui::fit(
            ui,
            &p,
            o.x + 14.0,
            o.y + 184.0,
            // i18n: Torrent settings, under the blocklist's address
            crate::i18n::t("Fetched again every 7 days. Changes apply when no torrent is running."),
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 6),
        );
        let w = winui::button_fit_width(&p, "Banned peers...", 105.0, 442.0);
        let banned = winui::button(
            ui,
            r(o, 14.0, 196.0, w, 21.0),
            // i18n: Torrent settings: button opening the Banned peers window (the addresses torrents never connect to)
            "Banned peers...",
            ButtonKind::Normal,
            modal,
            None,
        )
        .clicked();
        PageAsk {
            banned,
            ..PageAsk::default()
        }
    }

    /// Trackers: the public tracker list and Own trackers...
    fn trackers_page(&mut self, ui: &mut egui::Ui, o: egui::Pos2, modal: bool) -> PageAsk {
        let p = ui.painter().clone();
        let n = &mut self.net;
        // The public tracker list (#1776): off by default; its address below it.
        winui::checkbox_until(
            ui,
            pos2(o.x + 14.0, o.y + 16.0),
            &mut n.public_trackers,
            // i18n: Torrent settings: add the trackers of a public tracker list (its address in the box below) to torrents that aren't private, so they find more peers
            "Add the trackers of this public list to public torrents:",
            true,
            Some(o.x + PAGE_RIGHT),
        );
        winui::edit(
            ui,
            r(o, 32.0, 40.0, 424.0, 22.0),
            &mut n.public_list,
            n.public_trackers,
            false,
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + 80.0,
            // i18n: Torrent settings, under the public tracker list's address
            crate::i18n::t("Fetched once a day. Never added to private torrents."),
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 9),
        );
        winui::fit(
            ui,
            &p,
            o.x + 32.0,
            o.y + 96.0,
            // i18n: Torrent settings, under the public tracker list's address: turning the switch off doesn't take away the trackers it added to torrents
            crate::i18n::t("Turned off, the trackers already added stay."),
            winui::MUTED(),
            o.x + PAGE_RIGHT,
            ("torrent-settings", 10),
        );
        let w = winui::button_fit_width(&p, "Own trackers...", 105.0, 442.0);
        let own = winui::button(
            ui,
            r(o, 14.0, 112.0, w, 21.0),
            // i18n: Torrent settings: button opening the Own trackers window
            "Own trackers...",
            ButtonKind::Normal,
            modal,
            None,
        )
        .clicked();
        PageAsk {
            own_trackers: own,
            ..PageAsk::default()
        }
    }
}

/// What a page of the desktop's Torrent settings asks for: a window its button opens.
#[derive(Clone, Copy, Debug, Default)]
struct PageAsk {
    own_trackers: bool,
    banned: bool,
}

impl TorrentSettings {
    /// The phone's Torrent settings, under Settings → Torrents (which has sharing, the
    /// connection and the speed as rows of its own), in sections named as the desktop's tabs:
    /// General (the watched folder), Peers (the block list's address, Banned peers) and Trackers
    /// (the public tracker list, a switch and its address, and the user's own trackers, a row
    /// each with Add). Each change applies at once; Back closes it. Windows' file associations aren't a phone's
    /// (Android opens .torrent files and magnets with MDM itself).
    fn phone_show(&mut self, ctx: &egui::Context) -> Outcome<TorrentChoice> {
        use crate::app::phone::Ico;
        use crate::phonekit::{
            self as kit, Dialog, DialogOut, Form, FormField, FormOut, Keyboard, Row, Trailing,
            no_colon,
        };
        crate::crash::window("torrent-settings");
        let rid = |s: String| egui::Id::unique(("phone-torrent-settings", s));
        let floating =
            self.phone_dialog.is_some() || self.phone_form.is_some() || self.banned_box.is_some();
        enum Tap {
            None,
            Edit(PhoneEdit),
            Public,
            Tracker(Option<usize>),
            WatchQuiet,
            Banned,
        }
        let (tap, back) = kit::page_plain(
            ctx,
            egui::Id::unique("phone-torrent-settings-page"),
            crate::i18n::t("Torrent settings"),
            floating,
            |ui| {
                let mut tap = Tap::None;
                let n = &self.net;
                // #2738: grouped as the desktop's tabs are, under their titles (a phone's
                // sections); Sharing and Connection are Settings → Torrents' own rows.
                kit::section_header(ui, crate::i18n::t(TABS[TAB_GENERAL].1));
                let watched = if n.watch_dir.trim().is_empty() {
                    crate::i18n::t("None").to_owned()
                } else {
                    crate::i18n::ltr(n.watch_dir.trim())
                };
                let r = Row::new(no_colon(crate::i18n::t(
                    "Add the .torrent files saved in this folder:",
                )))
                .summary(&watched)
                .icon(Ico::Folder);
                if kit::row(ui, rid("watch-dir".into()), &r).clicked() {
                    tap = Tap::Edit(PhoneEdit::WatchDir);
                }
                let r = Row::new(crate::i18n::t(
                    "Add them without asking (every file, to the Torrents folder)",
                ))
                .trailing(Trailing::Switch(n.watch_quiet))
                .enabled(!n.watch_dir.trim().is_empty());
                if kit::row(ui, rid("watch-quiet".into()), &r).clicked() {
                    tap = Tap::WatchQuiet;
                }
                kit::section_header(ui, crate::i18n::t(TABS[TAB_PEERS].1));
                let note = crate::i18n::t(
                    "Fetched again every 7 days. Changes apply when no torrent is running.",
                );
                let list = if n.blocklist.trim().is_empty() {
                    // i18n: Torrent settings on a phone: no block list's address given
                    crate::i18n::t("None").to_owned()
                } else {
                    crate::i18n::ltr(n.blocklist.trim())
                };
                let summary = format!("{list}\n{note}");
                let r = Row::new(no_colon(crate::i18n::t(
                    "Block the addresses in this list (P2P or eMule format):",
                )))
                .summary(&summary)
                .icon(Ico::Shield);
                if kit::row(ui, rid("blocklist".into()), &r).clicked() {
                    tap = Tap::Edit(PhoneEdit::Blocklist);
                }
                let banned = if n.banned.is_empty() {
                    crate::i18n::t("None").to_owned()
                } else {
                    n.banned
                        .iter()
                        .map(|a| crate::i18n::ltr(a))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let r = Row::new(crate::i18n::t("Banned peers...").trim_end_matches(['.', '…']))
                    .summary(&banned)
                    .icon(Ico::Shield)
                    .trailing(Trailing::Chevron);
                if kit::row(ui, rid("banned".into()), &r).clicked() {
                    tap = Tap::Banned;
                }
                kit::section_header(ui, crate::i18n::t(TABS[TAB_TRACKERS].1));
                let r = Row::new(no_colon(crate::i18n::t(
                    "Add the trackers of this public list to public torrents:",
                )))
                .summary(crate::i18n::t(
                    "Turned off, the trackers already added stay.",
                ))
                .trailing(Trailing::Switch(n.public_trackers));
                if kit::row(ui, rid("public".into()), &r).clicked() {
                    tap = Tap::Public;
                }
                let address = format!(
                    "{}\n{}",
                    crate::i18n::ltr(n.public_list.trim()),
                    crate::i18n::t("Fetched once a day. Never added to private torrents.")
                );
                // i18n: Torrent settings on a phone: the row of the public tracker list's address
                let r = Row::new(crate::i18n::t("Public tracker list"))
                    .summary(&address)
                    .icon(Ico::Link)
                    .enabled(n.public_trackers);
                if kit::row(ui, rid("public-list".into()), &r).clicked() {
                    tap = Tap::Edit(PhoneEdit::PublicList);
                }
                kit::info_row(
                    ui,
                    crate::i18n::t("Own trackers"),
                    crate::i18n::t(
                        "Never added to private torrents. Existing torrents stay as they are.",
                    ),
                    None,
                );
                for (k, t) in n.extra_trackers.iter().enumerate() {
                    let shown = crate::i18n::ltr(t);
                    let r = Row::new(&shown).icon(Ico::Link).trailing(Trailing::Chevron);
                    if kit::row(ui, rid(format!("tracker-{k}")), &r).clicked() {
                        tap = Tap::Tracker(Some(k));
                    }
                }
                let add = crate::i18n::t("Add trackers...")
                    .trim_end_matches(['.', '…'])
                    .to_owned();
                let r = Row::new(&add).icon(Ico::Plus);
                if kit::row(ui, rid("tracker-add".into()), &r).clicked() {
                    tap = Tap::Tracker(None);
                }
                tap
            },
        );
        match tap {
            Tap::None => {}
            Tap::Edit(e) => {
                let (title, text) = match e {
                    PhoneEdit::Blocklist => (
                        no_colon(crate::i18n::t(
                            "Block the addresses in this list (P2P or eMule format):",
                        )),
                        self.net.blocklist.clone(),
                    ),
                    PhoneEdit::PublicList => (
                        crate::i18n::t("Public tracker list"),
                        self.net.public_list.clone(),
                    ),
                    PhoneEdit::WatchDir => (
                        no_colon(crate::i18n::t(
                            "Add the .torrent files saved in this folder:",
                        )),
                        self.net.watch_dir.clone(),
                    ),
                };
                self.phone_dialog = Some((e, Dialog::text(title, title, &text, false, None)));
            }
            Tap::WatchQuiet => {
                kit::haptic();
                self.net.watch_quiet = !self.net.watch_quiet;
                self.applied = Some(self.choice());
            }
            Tap::Banned => self.open_banned(),
            Tap::Public => {
                kit::haptic();
                self.net.public_trackers = !self.net.public_trackers;
                self.applied = Some(self.choice());
            }
            Tap::Tracker(at) => {
                let text = at
                    .and_then(|k| self.net.extra_trackers.get(k).cloned())
                    .unwrap_or_default();
                let mut f = Form::new(
                    crate::i18n::t("Own trackers"),
                    // i18n: a tracker's address, in its form on a phone (Torrent settings → Own trackers)
                    vec![
                        FormField::new(crate::i18n::t("Tracker address"), &text, Keyboard::Url)
                            .hint("udp://"),
                    ],
                    crate::i18n::t("Save"),
                );
                if at.is_some() {
                    f = f.deletable();
                }
                self.phone_form = Some((at, f));
            }
        }
        if let Some((e, d)) = &mut self.phone_dialog {
            let e = *e;
            let mut out = kit::dialog(
                ctx,
                kit::on_top(ctx, egui::Id::unique("phone-torrent-settings-dialog")),
                d,
            );
            if out == DialogOut::Open && kit::back_pressed(ctx) {
                out = DialogOut::Cancelled;
            }
            match out {
                DialogOut::Text(s) => {
                    match e {
                        PhoneEdit::Blocklist => self.net.blocklist = s.trim().to_owned(),
                        PhoneEdit::PublicList => self.net.public_list = s.trim().to_owned(),
                        PhoneEdit::WatchDir => self.net.watch_dir = s.trim().to_owned(),
                    }
                    self.phone_dialog = None;
                    self.applied = Some(self.choice());
                }
                DialogOut::Cancelled => self.phone_dialog = None,
                _ => {}
            }
        }
        if let Some((at, f)) = &mut self.phone_form {
            let at = *at;
            match kit::form_sheet(
                ctx,
                kit::on_top(ctx, egui::Id::unique("phone-torrent-settings-form")),
                f,
            ) {
                FormOut::Open => {}
                FormOut::Cancelled => self.phone_form = None,
                FormOut::Delete => {
                    if let Some(k) = at.filter(|k| *k < self.net.extra_trackers.len()) {
                        self.net.extra_trackers.remove(k);
                    }
                    self.phone_form = None;
                    self.applied = Some(self.choice());
                }
                FormOut::Done(v) => {
                    let typed = v.first().cloned().unwrap_or_default();
                    match parse_tracker_lines(&typed) {
                        Ok(list) if !list.is_empty() => {
                            let mut trackers = self.net.extra_trackers.clone();
                            match at {
                                Some(k) if k < trackers.len() => {
                                    trackers.splice(k..=k, list);
                                }
                                _ => trackers.extend(list),
                            }
                            let mut seen = HashSet::new();
                            trackers.retain(|t| seen.insert(t.clone()));
                            self.net.extra_trackers = trackers;
                            self.phone_form = None;
                            self.applied = Some(self.choice());
                        }
                        Ok(_) => f.set_error(
                            0,
                            crate::i18n::t("Enter a tracker's address, one a line").to_owned(),
                        ),
                        Err(why) => f.set_error(0, why),
                    }
                }
            }
        }
        if self.banned_window(ctx) {
            self.applied = Some(self.choice());
        }
        if back { Outcome::Closed } else { Outcome::Open }
    }
}

impl AddTrackers {
    /// The phone's Add trackers: a form with the tracker's address and Add; Back closes it.
    fn phone_show(&mut self, ctx: &egui::Context) -> Outcome<Vec<String>> {
        use crate::phonekit::{self as kit, Form, FormField, FormOut, Keyboard};
        crate::crash::window(&format!("add-trackers-{}", self.id));
        let id = egui::Id::unique(("phone-add-trackers", self.id));
        let key = id.with("form");
        let mut form = ctx
            .data_mut(|d| d.get_temp::<Form>(key))
            .unwrap_or_else(|| {
                Form::new(
                    kit::no_colon(&crate::i18n::fmt(
                        crate::i18n::t("Trackers to add to {name}, one address a line:"),
                        &[("name", &crate::i18n::isolate(&self.name))],
                    )),
                    vec![
                        FormField::new(crate::i18n::t("Tracker address"), "", Keyboard::Url)
                            .hint("udp://"),
                    ],
                    crate::i18n::t("Add trackers...").trim_end_matches(['.', '…']),
                )
            });
        let out = match kit::form_sheet(ctx, id, &mut form) {
            FormOut::Open | FormOut::Delete => Outcome::Open,
            FormOut::Cancelled => Outcome::Closed,
            FormOut::Done(v) => match parse_tracker_lines(&v.concat()) {
                Ok(list) if !list.is_empty() => Outcome::Done(list),
                Ok(_) => {
                    form.set_error(
                        0,
                        crate::i18n::t("Enter a tracker's address, one a line").to_owned(),
                    );
                    Outcome::Open
                }
                Err(why) => {
                    form.set_error(0, why);
                    Outcome::Open
                }
            },
        };
        if matches!(out, Outcome::Open) {
            ctx.data_mut(|d| d.insert_temp(key, form));
        } else {
            ctx.data_mut(|d| d.remove::<Form>(key));
        }
        out
    }
}

/// Tracker addresses typed one a line (`http`, `https` or `udp`), deduplicated, checked with
/// `mdm_torrent::trackers::allowed` (#39, #40, #1959). Blank lines are skipped; empty returns `Ok(vec![])`.
fn parse_tracker_lines(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let tracker = url::Url::parse(line)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https" | "udp") && u.host().is_some());
        if tracker.is_none() {
            return Err(crate::i18n::fmt(
                // i18n: Add trackers: a line that isn't a tracker's address (http, https or udp)
                crate::i18n::t("Not a tracker address: {line}"),
                &[("line", &crate::i18n::ltr(line))],
            ));
        }
        // The rule every torrent's trackers follow (#40), told here rather than dropped
        // out of sight.
        if !mdm_torrent::trackers::allowed(line, false) {
            return Err(crate::i18n::fmt(
                // i18n: Add trackers: MDM never contacts a tracker on this computer or the local network
                crate::i18n::t(
                    "A tracker on this computer or the local network is never contacted: {line}",
                ),
                &[("line", &crate::i18n::ltr(line))],
            ));
        }
        if !out.iter().any(|o| o == line) {
            out.push(line.to_owned());
        }
    }
    Ok(out)
}

/// Peers' addresses typed one a line (`203.0.113.5:6881`, `[2001:db8::5]:6881`; Add peers,
/// #2738), each once. Blank lines are skipped; empty returns `Ok(vec![])`.
fn parse_peer_lines(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some(addr) = line
            .parse::<std::net::SocketAddr>()
            .ok()
            .filter(|a| a.port() != 0)
        else {
            return Err(crate::i18n::fmt(
                // i18n: Add peers: a line that isn't a peer's address with its port (203.0.113.5:6881)
                crate::i18n::t("Not a peer's address and port: {line}"),
                &[("line", &crate::i18n::ltr(line))],
            ));
        };
        let addr = addr.to_string();
        if !out.contains(&addr) {
            out.push(addr);
        }
    }
    Ok(out)
}

/// Addresses banned by hand, typed one a line (Torrent settings → Banned peers, #2738); a
/// peer's port, given, is left off (a ban is the whole address). Empty: none banned.
fn parse_banned_lines(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let ip = line
            .parse::<std::net::IpAddr>()
            .ok()
            .or_else(|| line.parse::<std::net::SocketAddr>().ok().map(|a| a.ip()));
        let Some(ip) = ip else {
            return Err(crate::i18n::fmt(
                // i18n: Banned peers: a line that isn't an IP address
                crate::i18n::t("Not an IP address: {line}"),
                &[("line", &crate::i18n::ltr(line))],
            ));
        };
        let ip = ip.to_string();
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

/// Excluded names (#2696): each line a search as the box over a torrent's files reads it,
/// trimmed and once; one that only leaves out, or isn't valid, is refused with why.
fn parse_excluded_lines(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(why) = crate::filematch::excluded_line_error(line) {
            return Err(why);
        }
        if !out.iter().any(|o| o == line) {
            out.push(line.to_owned());
        }
    }
    Ok(out)
}

/// Multi-line list editor shared by **Add trackers…** (#39), **Own trackers…** (#1959), **Add
/// peers…** and **Banned peers…** (#2738): each its own reading of the lines.
struct TrackerBox {
    text: String,
    error: Option<String>,
    /// The box has had the focus (it takes it once, when the window opens).
    focused: bool,
    /// The lines read, or why one can't be taken.
    parse: fn(&str) -> Result<Vec<String>, String>,
    /// Why OK with an empty box isn't taken (where one must be given).
    empty: &'static str,
}

impl TrackerBox {
    fn new(text: String) -> Self {
        TrackerBox {
            text,
            error: None,
            focused: false,
            parse: parse_tracker_lines,
            // i18n: Add trackers: OK with an empty box
            empty: crate::i18n::mark("Enter a tracker's address, one a line"),
        }
    }

    /// A box of peers' addresses (Add peers).
    fn peers(text: String) -> Self {
        TrackerBox {
            parse: parse_peer_lines,
            // i18n: Add peers: OK with an empty box
            empty: crate::i18n::mark("Enter a peer's address and port, one a line"),
            ..TrackerBox::new(text)
        }
    }

    /// A box of banned addresses (Banned peers).
    fn banned(text: String) -> Self {
        TrackerBox {
            parse: parse_banned_lines,
            ..TrackerBox::new(text)
        }
    }

    /// A box of file names (Excluded names, #2696).
    fn excluded(text: String) -> Self {
        TrackerBox {
            parse: parse_excluded_lines,
            ..TrackerBox::new(text)
        }
    }

    /// The addresses typed, each once, or why one can't be added.
    fn addresses(&self, allow_empty: bool) -> Result<Vec<String>, String> {
        let out = (self.parse)(&self.text)?;
        if !allow_empty && out.is_empty() {
            return Err(crate::i18n::t(self.empty).to_owned());
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        ctx: &egui::Context,
        window_id: &str,
        title: &str,
        prompt: &str,
        hint: &str,
        field_id: &str,
        allow_empty: bool,
    ) -> Outcome<Vec<String>> {
        window(
            ctx,
            window_id,
            title,
            [
                crate::app::phone::layout_width(ctx, 460.0),
                250.0 + crate::app::phone::phone_buttons_extra(ctx, 1),
            ],
            false,
            winui::BG(),
            |ui, o| {
                let p = ui.painter().clone();
                winui::fit(
                    ui,
                    &p,
                    o.x + 14.0,
                    o.y + 24.0,
                    prompt,
                    winui::TEXT(),
                    o.x + crate::app::phone::layout_width(ui.ctx(), 460.0) - 14.0,
                    (window_id, 1),
                );
                let before = self.text.clone();
                let field = winui::multiline_light(
                    ui,
                    r(
                        o,
                        14.0,
                        32.0,
                        crate::app::phone::layout_width(ui.ctx(), 460.0) - 28.0,
                        140.0,
                    ),
                    &mut self.text,
                    field_id,
                    true,
                );
                // Not on a phone: the keyboard it opens would cover the page.
                if !std::mem::replace(&mut self.focused, true)
                    && !crate::app::phone::active(ui.ctx())
                {
                    field.request_focus();
                }
                if self.text != before {
                    self.error = None;
                }
                let (line, color) = match &self.error {
                    Some(e) => (e.clone(), winui::ERROR()),
                    None => (hint.to_owned(), winui::MUTED()),
                };
                // Two lines' room: a translated reason is long.
                let w = crate::app::phone::layout_width(ui.ctx(), 460.0);
                let mark = crate::icons::Mark::of_ink(color);
                let x = winui::note_mark(ui, &p, o.x + 14.0, o.y + 190.0, mark);
                winui::paragraph(&p, x, o.y + 190.0, &line, color, o.x + w - 14.0, 14.0);
                // A phone: OK and Cancel big across the page.
                let (ok_at, cancel_at) = if crate::app::phone::active(ui.ctx()) {
                    let (b, _) = crate::app::phone::button_rects(o, 226.0, w, 2, false);
                    (b[0], b[1])
                } else {
                    (
                        r(o, 288.0, 218.0, 77.0, 21.0),
                        r(o, 371.0, 218.0, 77.0, 21.0),
                    )
                };
                let ok = winui::button(ui, ok_at, "OK", ButtonKind::Default, false, None).clicked();
                let cancel =
                    winui::button(ui, cancel_at, "Cancel", ButtonKind::Normal, false, None)
                        .clicked();
                // Enter is a new line in the box: only OK adds them.
                if cancel || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if ok {
                    match self.addresses(allow_empty) {
                        Ok(list) => Outcome::Done(list),
                        Err(e) => {
                            self.error = Some(e);
                            Outcome::Open
                        }
                    }
                } else {
                    Outcome::Open
                }
            },
        )
    }
}

/// Right-click → Torrent → Add trackers… (#39): tracker addresses, one a line, for download `id`.
/// OK gives them once each is one MDM may contact (`mdm_torrent::trackers::allowed`).
pub struct AddTrackers {
    pub id: u64,
    name: String,
    box_: TrackerBox,
}

impl AddTrackers {
    pub fn new(id: u64, name: &str) -> Self {
        AddTrackers {
            id,
            name: name.to_owned(),
            box_: TrackerBox::new(String::new()),
        }
    }

    /// The addresses typed, each once, or why one can't be added.
    #[cfg(test)]
    fn addresses(&self) -> Result<Vec<String>, String> {
        self.box_.addresses(false)
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<Vec<String>> {
        // A phone: a form with one address (phone.rs).
        if crate::app::phone::active(ctx) {
            return self.phone_show(ctx);
        }
        let prompt = crate::i18n::fmt(
            // i18n: Add trackers: above the box; {name} is the torrent's name
            crate::i18n::t("Trackers to add to {name}, one address a line:"),
            &[("name", &crate::i18n::isolate(&self.name))],
        );
        self.box_.show(
            ctx,
            "add-trackers",
            // i18n: Add trackers window title
            crate::i18n::t("Add trackers"),
            &prompt,
            // i18n: Add trackers: under the box
            crate::i18n::t("Kept with the torrent, after the trackers it has."),
            "add-trackers",
            false,
        )
    }
}

/// A torrent's Trackers tab → Edit tracker… (#2738): the tracker's address, to change; more
/// lines put more trackers in its place. OK gives them once each is one MDM may contact.
pub struct EditTracker {
    pub id: u64,
    /// The tracker being changed.
    pub from: String,
    box_: TrackerBox,
    /// OK pressed by a command (`/show edit-tracker:ok`, an off-screen test copy's run).
    ok: bool,
}

impl EditTracker {
    pub fn new(id: u64, from: &str) -> Self {
        EditTracker {
            id,
            from: from.to_owned(),
            box_: TrackerBox::new(from.to_owned()),
            ok: false,
        }
    }

    /// With `text` in the box in place of the address (`/show edit-tracker:<from>|<to>`).
    pub fn typed(mut self, text: &str) -> Self {
        self.box_.text = text.to_owned();
        self
    }

    /// OK, as if pressed: the next frame takes the addresses typed, or says why not.
    pub fn press_ok(&mut self) {
        self.ok = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<Vec<String>> {
        if std::mem::take(&mut self.ok) {
            match self.box_.addresses(true) {
                Ok(list) => return Outcome::Done(list),
                Err(e) => self.box_.error = Some(e),
            }
        }
        self.box_.show(
            ctx,
            "edit-tracker",
            // i18n: Edit tracker window title
            crate::i18n::t("Edit tracker"),
            // i18n: Edit tracker: above the box with the tracker's address
            crate::i18n::t("The tracker's address (more lines put more trackers in its place):"),
            // i18n: Edit tracker: under the box
            crate::i18n::t("Kept with the torrent, in the tracker's place. Empty, it is removed."),
            "edit-tracker",
            true,
        )
    }
}

/// A torrent's Peers tab → Add peers… (#2738): peers' addresses with their port, one a line,
/// for download `id`; the torrent asks them at once (`torrents::Act::AddPeers`).
pub struct AddPeers {
    pub id: u64,
    name: String,
    box_: TrackerBox,
    /// OK pressed by a command (`/show add-peers:ok`, an off-screen test copy's run).
    ok: bool,
}

impl AddPeers {
    pub fn new(id: u64, name: &str) -> Self {
        AddPeers {
            id,
            name: name.to_owned(),
            box_: TrackerBox::peers(String::new()),
            ok: false,
        }
    }

    /// OK, as if pressed: the next frame takes the addresses typed, or says why not.
    pub fn press_ok(&mut self) {
        self.ok = true;
    }

    /// With `text` typed already (`/show add-peers:<addresses>`, the docs' screenshots).
    pub fn typed(mut self, text: &str) -> Self {
        self.box_.text = text.replace(',', "\n");
        self
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome<Vec<String>> {
        if std::mem::take(&mut self.ok) {
            match self.box_.addresses(false) {
                Ok(list) => return Outcome::Done(list),
                Err(e) => self.box_.error = Some(e),
            }
        }
        let prompt = crate::i18n::fmt(
            // i18n: Add peers: above the box; {name} is the torrent's name
            crate::i18n::t("Peers to connect to for {name}, one address and port a line:"),
            &[("name", &crate::i18n::isolate(&self.name))],
        );
        self.box_.show(
            ctx,
            "add-peers",
            // i18n: Add peers window title
            crate::i18n::t("Add peers"),
            &prompt,
            // i18n: Add peers: under the box
            crate::i18n::t("Asked at once; forgotten once the torrent engine stops."),
            "add-peers",
            false,
        )
    }
}

/// The torrent's files as the shared tree (phonefiletree.rs): folders first, then files, each
/// in counting order. A torrent of several files has its own folder at the top only when that
/// layout is selected. The first two levels open.
fn file_tree(
    meta: &Meta,
    create_subfolder: bool,
    chosen: &[bool],
    levels: &[u8],
) -> crate::phonefiletree::FileTree {
    let multi = meta.files.iter().filter(|f| !f.padding).count() > 1;
    let top = (multi && create_subfolder).then_some(meta.name.as_str());
    let mut tree = crate::phonefiletree::FileTree::new(
        meta.files.iter().enumerate().map(|(i, f)| {
            let inside = f
                .path
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            crate::phonefiletree::Entry {
                index: i,
                path: match top {
                    Some(t) => format!("{}/{inside}", t.replace(['/', '\\'], "_")),
                    None => inside,
                },
                size: f.size,
                chosen: chosen.get(i).copied().unwrap_or(!f.padding),
                level: levels.get(i).copied().unwrap_or(0),
                padding: f.padding,
            }
        }),
        false,
    );
    tree.open_to(2);
    tree
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phonefiletree::Tri;
    use egui::vec2;
    use mdm_torrent::FileEntry;

    /// The ring on a selected row (a video starting, #2731) turns in the selection's text colour:
    /// its accent arc on the accent fill could not be seen turning (light theme).
    #[test]
    fn a_ring_on_a_selection_shows_turning() {
        let (track, arc) = spinner_colors(true);
        assert_eq!(arc, winui::SELECTION_TEXT());
        assert_ne!(
            arc,
            winui::SELECTION(),
            "the arc must not be the selection's fill"
        );
        assert_ne!(track, arc);
        assert_eq!(spinner_colors(false), (LIST_LINE(), winui::accent()));
    }

    /// #92: a magnet's wait says what is happening and where the peers came from; after
    /// `HINT_AFTER` without an answer, what may be wrong.
    #[test]
    fn a_magnets_wait_explains_itself() {
        let none = LookupStatus {
            trackers: 21,
            dht: true,
            dht_nodes: 0,
            ..Default::default()
        };
        let (now, sources, hint) = lookup_lines(&none, 5);
        assert_eq!(now, "Looking for peers...");
        assert_eq!(sources, "21 trackers: 0 peers   ·   DHT, 0 nodes: 0 peers");
        assert_eq!(hint, None, "not before {HINT_AFTER} s");
        let (_, _, hint) = lookup_lines(&none, HINT_AFTER);
        assert!(hint.unwrap().starts_with("The DHT reached no one"));
        let (_, _, hint) = lookup_lines(
            &LookupStatus {
                dht_nodes: 300,
                ..none
            },
            HINT_AFTER,
        );
        assert!(hint.unwrap().starts_with("No peers yet"));
        let (_, sources, hint) = lookup_lines(&LookupStatus::default(), HINT_AFTER);
        assert_eq!(sources, "No trackers   ·   DHT off");
        assert!(hint.unwrap().contains("DHT is off"));

        let found = LookupStatus {
            trackers: 1,
            dht: true,
            dht_nodes: 120,
            from_trackers: 1,
            from_dht: 40,
            from_lsd: 2,
            peers: 41,
            ..Default::default()
        };
        let (now, sources, hint) = lookup_lines(&found, HINT_AFTER);
        assert_eq!(now, "Found 41 peers, connecting...");
        assert_eq!(
            sources,
            "1 tracker: 1 peer   ·   DHT, 120 nodes: 40 peers   ·   Local network: 2 peers"
        );
        assert!(hint.unwrap().starts_with("Peers were found"));
        let (now, _, hint) = lookup_lines(
            &LookupStatus {
                connected: 1,
                ..found
            },
            100,
        );
        assert_eq!(now, "Connected to 1 peer, getting the file list...");
        assert_eq!(hint, None, "it is getting there");
    }

    /// Add trackers (#39) and Torrent settings' own trackers (#1959): one address a line, each
    /// once; anything else, or a tracker on this computer or the local network, is refused.
    /// Add peers takes addresses with their port, each once; Banned peers takes addresses
    /// (a port given is left off), each once; anything else is named back.
    #[test]
    fn typed_peer_and_banned_addresses() {
        assert_eq!(
            parse_peer_lines(" 203.0.113.5:6881\n\n[2001:DB8::5]:51413\n203.0.113.5:6881 ")
                .unwrap(),
            ["203.0.113.5:6881", "[2001:db8::5]:51413"]
        );
        for bad in [
            "203.0.113.5",
            "peer.example:6881",
            "203.0.113.5:0",
            "1.2.3.4:99999",
        ] {
            assert!(parse_peer_lines(bad).is_err(), "{bad}");
        }
        assert!(parse_peer_lines("").unwrap().is_empty());
        let mut box_ = TrackerBox::peers(" \n".into());
        assert!(box_.addresses(false).is_err(), "OK with nothing typed");
        box_.text = "198.51.100.1:1".into();
        assert_eq!(box_.addresses(false).unwrap(), ["198.51.100.1:1"]);
        assert_eq!(
            parse_banned_lines("198.51.100.7\n198.51.100.7:6881\n[2001:db8::9]:1\n").unwrap(),
            ["198.51.100.7", "2001:db8::9"]
        );
        assert!(parse_banned_lines("not an address").is_err());
        assert!(
            TrackerBox::banned(String::new())
                .addresses(true)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn typed_tracker_addresses() {
        assert_eq!(parse_tracker_lines(" \n\n ").unwrap(), Vec::<String>::new());
        assert_eq!(
            parse_tracker_lines(
                " http://t.example/announce \n\nudp://t.example:1337\nhttp://t.example/announce"
            )
            .unwrap(),
            ["http://t.example/announce", "udp://t.example:1337"]
        );
        for bad in [
            "udp://",
            "wss://t.example/a",
            "not a url",
            "http://192.168.1.1/a",
            "http://10.0.0.1/a",
            "http://127.0.0.1/a",
            "http://[::1]/a",
            "http://localhost/a",
        ] {
            assert!(parse_tracker_lines(bad).is_err(), "{bad:?}");
        }
        let mut d = AddTrackers::new(1, "x");
        d.box_.text =
            " http://t.example/announce \n\nudp://t.example:1337\nhttp://t.example/announce".into();
        assert_eq!(
            d.addresses().unwrap(),
            ["http://t.example/announce", "udp://t.example:1337"]
        );
        for bad in [
            "udp://",
            "wss://t.example/a",
            "not a url",
            "http://192.168.1.1/a",
            "http://localhost/a",
            " ",
        ] {
            d.box_.text = bad.into();
            assert!(d.addresses().is_err(), "{bad:?}");
        }
        // Own trackers can be cleared back to empty, unlike Add trackers.
        let mut own = TrackerBox::new(" \n".into());
        assert!(own.addresses(true).unwrap().is_empty());
        assert!(own.addresses(false).is_err());
        own.text = "http://127.0.0.1/announce".into();
        assert!(own.addresses(true).is_err());
    }

    /// Torrent settings' share ratio box: a comma or a point, kept in hundredths.
    #[test]
    fn typed_share_ratios() {
        assert_eq!(ratio_hundredths("2"), Some(200));
        assert_eq!(ratio_hundredths("1.5"), Some(150));
        assert_eq!(ratio_hundredths("0,75"), Some(75));
        assert_eq!(ratio_hundredths("0.001"), Some(1), "at least 0.01");
        assert_eq!(ratio_hundredths(""), None);
        assert_eq!(ratio_hundredths("0"), None);
        assert_eq!(ratio_hundredths("1.2.3"), None);
    }

    fn meta(paths: &[(&str, u64)]) -> Meta {
        Meta {
            name: "Set".into(),
            info_hash: "0".repeat(40),
            files: paths
                .iter()
                .map(|(p, s)| FileEntry {
                    path: PathBuf::from(p),
                    size: *s,
                    padding: false,
                })
                .collect(),
            piece_length: 16384,
            torrent: Vec::new(),
            peers: Vec::new(),
        }
    }

    /// #40: the files that exist where the torrent would write them are asked about, ticked or
    /// not (padding never counts); a several-file torrent writes into its own folder.
    #[test]
    fn files_already_there_are_the_ones_that_exist() {
        let dir = tempfile::tempdir().unwrap();
        let m = meta(&[("a.bin", 1), ("sub/b.bin", 1), ("c.bin", 1)]);
        let base = m.folder_in(dir.path());
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("a.bin"), b"user's").unwrap();
        std::fs::write(base.join("sub/b.bin"), b"user's").unwrap();
        // c.bin isn't there.
        assert_eq!(
            m.existing_in(dir.path()),
            vec![base.join("a.bin"), base.join("sub/b.bin")]
        );
        let mut padded = m.clone();
        padded.files[0].padding = true;
        assert_eq!(padded.existing_in(dir.path()), vec![base.join("sub/b.bin")]);
        assert!(m.existing_in(&dir.path().join("elsewhere")).is_empty());
    }

    /// #2738: a magnet link of a torrent the list has is answered at once (no look-up), and
    /// Add trackers hands the list's torrent the new ones, once.
    #[test]
    fn a_torrent_in_the_list_offers_its_new_trackers() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let mut dialog = TorrentDialog::new(
            Some(format!(
                "magnet:?xt=urn:btih:{}&tr=https%3A%2F%2Fnew.example%2Fannounce",
                hash.to_ascii_uppercase()
            )),
            None,
            Host::new(crate::torrents::state_dir().map(mdm_torrent::Config::new)),
            HashSet::new(),
            HashSet::from([hash.to_owned()]),
            std::env::temp_dir(),
            Vec::new(),
            rt.handle(),
            &ctx,
        );
        // Answered without a torrent session (no peers asked), the list's copy read off the
        // window's thread.
        let slot = dialog.lookup.clone().expect("looked up");
        rt.block_on(async {
            for _ in 0..500 {
                if slot.lock().unwrap().is_some() {
                    break;
                }
                // sleep-ok: the pause between polls for the look-up's answer (5 s deadline).
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        dialog.take_looked();
        assert!(dialog.lookup.is_none());
        assert!(dialog.host.get().is_none(), "no torrent session started");
        let d = dialog.duplicate.clone().expect("recognised as in the list");
        assert_eq!(d.hash, hash);
        assert!(dialog.error.is_some());
        // With trackers to offer: the question, and Add trackers gives them once.
        dialog.duplicate = Some(Duplicate {
            hash: hash.to_owned(),
            trackers: vec!["https://new.example/announce".into()],
        });
        assert!(dialog.offers_trackers());
        assert!(dialog.duplicate.as_ref().unwrap().message().contains('1'));
        dialog.give_duplicate_trackers();
        assert_eq!(
            dialog.take_trackers(),
            Some((
                hash.to_owned(),
                vec!["https://new.example/announce".to_owned()]
            ))
        );
        assert_eq!(dialog.take_trackers(), None);
        assert!(!dialog.offers_trackers());
    }

    /// #2738: a folder that can't take a file is found before the torrent is added; one that
    /// can says nothing, and the test file is gone again.
    #[test]
    fn a_folder_that_refuses_writes_is_caught() {
        let tmp = tempfile::tempdir().unwrap();
        let there = tmp.path().join("Torrents");
        std::fs::create_dir_all(&there).unwrap();
        let root = there.join("Set");
        assert_eq!(write_refused(&root, &there), None);
        assert_eq!(
            std::fs::read_dir(&there).unwrap().count(),
            0,
            "no test file left"
        );
        assert!(
            !root.exists(),
            "the torrent's folder isn't made by the check"
        );
        // A file where the folder should be: it can't take a file.
        let not_a_folder = tmp.path().join("file.bin");
        std::fs::write(&not_a_folder, b"x").unwrap();
        assert!(write_refused(&not_a_folder.join("Set"), &not_a_folder).is_some());
    }

    #[test]
    fn excluded_names_untick_files_and_go_to_the_settings_once() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let mut dialog = TorrentDialog::new(
            Some(String::new()),
            None,
            Host::new(crate::torrents::state_dir().map(mdm_torrent::Config::new)),
            HashSet::new(),
            HashSet::new(),
            std::env::temp_dir(),
            Vec::new(),
            rt.handle(),
            &ctx,
        )
        .with_excluded(vec!["*.lnk".into()]);
        let m = meta(&[
            ("Movie.mkv", 1),
            ("Movie.mkv.lnk", 1),
            ("x/setup.exe", 1),
            ("x/a.srt", 1),
        ]);
        dialog.chosen = crate::filematch::Excluded::new(&dialog.excluded).chosen(&m.files);
        assert_eq!(dialog.chosen, [true, false, true, true]);
        dialog.chosen[3] = false;
        dialog.meta = Some(m);
        dialog.rebuild_files();
        // Excluded names..., a line added: its file unticked too, the others as they were.
        dialog.open_excluded();
        assert_eq!(dialog.excluded_box.as_ref().unwrap().text, "*.lnk");
        let typed = parse_excluded_lines("*.lnk\n *.exe \n*.lnk").unwrap();
        assert_eq!(typed, ["*.lnk", "*.exe"]);
        dialog.apply_excluded(typed.clone());
        assert_eq!(dialog.chosen, [true, false, false, false]);
        assert_eq!(dialog.take_excluded(), Some(typed));
        assert_eq!(dialog.take_excluded(), None);
        // A line that only leaves out, or a bad regular expression, is refused.
        assert!(parse_excluded_lines("!*.mkv").is_err());
        assert!(parse_excluded_lines("/(/").is_err());
        assert_eq!(parse_excluded_lines("\n \n").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn the_folder_choice_left_last_is_where_the_next_torrent_starts() {
        assert!(crate::settings::Settings::default().torrent_create_folder);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let open = |on: bool| {
            TorrentDialog::new(
                Some(String::new()),
                None,
                Host::new(crate::torrents::state_dir().map(mdm_torrent::Config::new)),
                HashSet::new(),
                HashSet::new(),
                std::env::temp_dir(),
                Vec::new(),
                rt.handle(),
                &ctx,
            )
            .with_create_folder(on)
        };
        let m = meta(&[("a.bin", 1), ("sub/b.bin", 2)]);
        for on in [false, true] {
            let mut dialog = open(on);
            dialog.rename.on_meta_loaded(&m);
            dialog.chosen = vec![true; m.files.len()];
            dialog.meta = Some(m.clone());
            dialog.rebuild_files();
            assert_eq!(dialog.create_subfolder, on);
            // Where its files go follows it: straight into Save to, or a folder of its own.
            let root =
                m.folder_in_with_subfolder(std::path::Path::new("D"), dialog.create_subfolder);
            assert_eq!(root == std::path::Path::new("D"), !on);
            // Set from outside, as a click: the other way.
            dialog.set_create_folder(!on);
            assert_eq!(dialog.create_subfolder, !on);
        }
    }

    #[test]
    fn direct_layout_checkbox_click_survives_the_next_frame() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let mut dialog = TorrentDialog::new(
            Some(String::new()),
            None,
            Host::new(crate::torrents::state_dir().map(mdm_torrent::Config::new)),
            HashSet::new(),
            HashSet::new(),
            std::env::temp_dir(),
            Vec::new(),
            rt.handle(),
            &ctx,
        );
        let m = meta(&[("a.bin", 1), ("sub/b.bin", 2)]);
        dialog.rename.on_meta_loaded(&m);
        dialog.chosen = vec![true; m.files.len()];
        dialog.meta = Some(m);
        dialog.rebuild_files();
        let mut frame = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640.0, 560.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = dialog.body(ui, Pos2::ZERO, rt.handle(), true);
                },
            );
            out.textures_delta.clear();
            dialog.create_subfolder
        };
        assert!(frame(Vec::new()));
        let pos = pos2(80.0, 395.0);
        for expected in [false, true] {
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ]);
            assert_eq!(
                frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }]),
                expected
            );
            assert_eq!(frame(Vec::new()), expected);
        }
        assert!(dialog.can_rename());
    }

    #[test]
    fn direct_layout_keeps_internal_paths_and_checks_every_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let m = meta(&[("a.bin", 1), ("sub/b.bin", 2)]);
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/b.bin"), b"existing").unwrap();
        assert_eq!(m.folder_in_with_subfolder(dir.path(), false), dir.path());
        assert_eq!(m.folder_in(dir.path()), dir.path().join("Set"));
        assert_eq!(
            m.existing_in_with_subfolder(dir.path(), false),
            vec![dir.path().join("sub/b.bin")]
        );
        assert!(m.existing_in(dir.path()).is_empty());
        // Selecting only a.bin must not hide the unselected file from the collision prompt.
        assert_eq!(
            crate::torrents::dest_for(&m, dir.path(), Some(&[0]), false),
            dir.path()
        );
        assert_eq!(
            crate::torrents::dest_for(&m, dir.path(), Some(&[0]), true),
            dir.path().join("Set")
        );
        let mut tree = file_tree(&m, false, &[true, true], &[]);
        assert_eq!(
            shown(&mut tree),
            [
                (0, "sub".to_owned()),
                (1, "b.bin".to_owned()),
                (0, "a.bin".to_owned())
            ]
        );
        let single = meta(&[("sub/one.bin", 1)]);
        for create in [false, true] {
            assert_eq!(
                crate::torrents::dest_for(&single, dir.path(), None, create),
                dir.path().join("sub/one.bin")
            );
        }
    }

    #[test]
    fn folders_first_with_sizes_and_mixed_state() {
        let m = meta(&[
            ("readme.txt", 1),
            ("disc 2/b.iso", 20),
            ("disc 1/a.iso", 10),
            ("disc 1/extras/c.txt", 3),
        ]);
        let mut t = file_tree(&m, true, &[true; 4], &[]);
        // The first two levels open; "extras", deeper, starts closed.
        assert_eq!(
            shown(&mut t),
            [
                (0, "Set".to_owned()),
                (1, "disc 1".to_owned()),
                (2, "extras".to_owned()),
                (2, "a.iso".to_owned()),
                (1, "disc 2".to_owned()),
                (2, "b.iso".to_owned()),
                (1, "readme.txt".to_owned()),
            ]
        );
        let set = t.rows()[0];
        let disc1 = t.rows()[1];
        assert_eq!(t.counts(set).1, 34);
        assert_eq!(t.counts(disc1).1, 13);
        assert_eq!(t.tri(set), Tri::All);
        let mut t = file_tree(&m, true, &[true, true, true, false], &[]); // c.txt left out
        assert_eq!(t.tri(disc1), Tri::Some);
        assert_eq!(t.tri(set), Tri::Some);
        // A closed folder hides what is inside.
        t.toggle_open(disc1);
        assert_eq!(t.rows().len(), 5);
    }

    #[test]
    fn one_file_is_one_row() {
        let mut t = file_tree(&meta(&[("debian.iso", 5)]), true, &[true], &[]);
        assert_eq!(shown(&mut t), [(0, "debian.iso".to_owned())]);
        let first = t.rows()[0];
        assert_eq!(t.file(first), Some(0));
    }

    /// The rows shown: depth and name.
    fn shown(t: &mut crate::phonefiletree::FileTree) -> Vec<(u16, String)> {
        let rows = t.rows().to_vec();
        rows.iter()
            .map(|&m| (t.depth(m), t.name(m).to_owned()))
            .collect()
    }

    /// Through the window's own widgets: a click into Search, `*.srt` typed, then a click on
    /// Leave these out (the Select none button's place while searching).
    #[test]
    fn typing_a_pattern_and_leaving_out_what_it_shows() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let mut dialog = TorrentDialog::new(
            Some(String::new()),
            None,
            Host::new(crate::torrents::state_dir().map(mdm_torrent::Config::new)),
            HashSet::new(),
            HashSet::new(),
            std::env::temp_dir(),
            Vec::new(),
            rt.handle(),
            &ctx,
        );
        let m = meta(&[
            ("Season 1/E01.mkv", 700),
            ("Season 1/Subs/E01.ar.srt", 2),
            ("Season 2/E01.srt", 4),
        ]);
        dialog.rename.on_meta_loaded(&m);
        dialog.chosen = vec![true; m.files.len()];
        dialog.meta = Some(m);
        dialog.rebuild_files();
        let frame = |dialog: &mut TorrentDialog, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640.0, 560.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = dialog.body(ui, Pos2::ZERO, rt.handle(), true);
                },
            );
            out.textures_delta.clear();
        };
        let click = |pos: Pos2| {
            [
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
            ]
        };
        frame(&mut dialog, Vec::new());
        for events in click(pos2(300.0, 68.0)) {
            frame(&mut dialog, events);
        }
        frame(&mut dialog, vec![egui::Event::Text("*.srt".into())]);
        frame(&mut dialog, Vec::new());
        let tree = &dialog.files.as_ref().unwrap().tree;
        assert_eq!(tree.query, "*.srt");
        assert_eq!(tree.matching(), 2);
        for events in click(pos2(150.0, 338.0)) {
            frame(&mut dialog, events);
        }
        frame(&mut dialog, Vec::new());
        assert_eq!(dialog.chosen, [true, false, false]);
        assert_eq!(dialog.selection(), (1, 700));
    }

    /// The owner's case: subtitles found by `*.srt` stay in their folders, the top folder's
    /// check takes only them, and Select these / Leave these out act on them; `chosen` (what
    /// Download adds) follows.
    #[test]
    fn a_search_keeps_the_structure_and_ticks_what_it_shows() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let mut dialog = TorrentDialog::new(
            Some(String::new()),
            None,
            Host::new(crate::torrents::state_dir().map(mdm_torrent::Config::new)),
            HashSet::new(),
            HashSet::new(),
            std::env::temp_dir(),
            Vec::new(),
            rt.handle(),
            &ctx,
        );
        let m = meta(&[
            ("Season 1/E01.mkv", 700),
            ("Season 1/E01.srt", 1),
            ("Season 1/Subs/E01.ar.srt", 2),
            ("Season 2/E01.mkv", 800),
            ("Season 2/Subs/E01.ar.srt", 4),
            ("Sample/sample.mkv", 30),
        ]);
        dialog.rename.on_meta_loaded(&m);
        dialog.chosen = vec![true; m.files.len()];
        dialog.meta = Some(m);
        dialog.rebuild_files();
        let view = dialog.files.as_mut().unwrap();
        view.tree.query = "*.srt".into();
        view.tree.apply_query();
        assert_eq!(
            shown(&mut view.tree),
            [
                (0, "Set".to_owned()),
                (1, "Season 1".to_owned()),
                (2, "Subs".to_owned()),
                (3, "E01.ar.srt".to_owned()),
                (2, "E01.srt".to_owned()),
                (1, "Season 2".to_owned()),
                (2, "Subs".to_owned()),
                (3, "E01.ar.srt".to_owned()),
            ]
        );
        let set = view.tree.rows()[0];
        assert_eq!(view.tree.counts(set), (3, 7, 3, 7));
        // The top folder's check: the subtitles out, the videos stay.
        view.tree.toggle(set);
        dialog.take_ticks();
        assert_eq!(dialog.chosen, [true, false, false, true, false, true]);
        assert_eq!(dialog.selection(), (3, 1_530));
        // A rename keeps the search; Select these brings them back.
        dialog.rebuild_files();
        let view = dialog.files.as_mut().unwrap();
        assert_eq!(view.tree.matching(), 3);
        view.tree.set_matching(true);
        dialog.take_ticks();
        assert_eq!(dialog.selection(), (6, 1_537));
        // `*.mkv !sample`, then Leave these out.
        let view = dialog.files.as_mut().unwrap();
        view.tree.query = "*.mkv !sample".into();
        view.tree.apply_query();
        assert_eq!(view.tree.matching(), 2);
        view.tree.set_matching(false);
        dialog.take_ticks();
        assert_eq!(dialog.chosen, [false, true, true, false, true, true]);
    }

    #[test]
    fn categories_without_their_own_folder_follow_general() {
        // Absolute on every system (a path like "/Volumes/…" is drive-relative on Windows).
        let root = std::env::temp_dir().join("mdm-554");
        let at = |p: &str| root.join(p).display().to_string();
        let dl = root.join("Users/test/Downloads");
        assert_eq!(
            category_folder(Category::Torrents, &dl, &[]),
            dl.join("Torrents")
        );
        let general_only = vec![("General".to_owned(), at("Volumes/Data/Downloads"))];
        let general = root.join("Volumes/Data/Downloads");
        assert_eq!(
            category_folder(Category::General, &dl, &general_only),
            general
        );
        assert_eq!(
            category_folder(Category::Torrents, &dl, &general_only),
            general.join("Torrents")
        );
        assert_eq!(
            category_folder(Category::Video, &dl, &general_only),
            general.join("Video")
        );
        let both = vec![
            ("General".to_owned(), at("Volumes/Data/Downloads")),
            ("Torrents".to_owned(), at("Volumes/NAS/Torrents")),
        ];
        assert_eq!(
            category_folder(Category::Torrents, &dl, &both),
            root.join("Volumes/NAS/Torrents")
        );
        assert_eq!(
            category_folder(Category::Video, &dl, &both),
            general.join("Video")
        );
    }

    /// The controls (role, accessible name, bounds) of Torrent settings' tab `tab` as a screen
    /// reader gets them, the page drawn where the window draws it.
    fn tab_controls(
        dlg: &mut TorrentSettings,
        tab: usize,
    ) -> Vec<(egui::accesskit::Role, String, Option<egui::accesskit::Rect>)> {
        use egui::accesskit::Role;
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        winui::install_fonts(&mut defs, None);
        ctx.set_fonts(defs);
        ctx.enable_accesskit();
        dlg.tab = tab;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(WIDTH, BUTTONS_Y + 32.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = dlg.page(ui, Pos2::ZERO + PAGE, false, "Measured");
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("AccessKit is on");
        update
            .nodes
            .iter()
            .filter(|(_, n)| {
                matches!(
                    n.role(),
                    Role::CheckBox | Role::TextInput | Role::ComboBox | Role::Button
                )
            })
            .map(|(_, n)| {
                (
                    n.role(),
                    n.label().unwrap_or_default().to_owned(),
                    n.bounds(),
                )
            })
            .collect()
    }

    /// #2738: Torrent settings in tabs lost nothing. Every setting OK gives (each field of
    /// `TorrentChoice`, named by its control as a screen reader reads it) is on exactly one tab,
    /// every control of every tab is inside the tab's page, and `/show torrent-settings:<name>`
    /// opens each tab (and the windows over their tabs).
    #[test]
    fn every_setting_is_on_exactly_one_tab() {
        use egui::accesskit::Role::{Button, CheckBox, ComboBox, TextInput};
        let mut dlg = TorrentSettings::new(&crate::settings::Settings::default());
        // Every field, named: a new one fails to compile here until it is given its control.
        let TorrentChoice {
            share: _,
            assoc: _,
            save_torrent_file: _,
            no_magnets: _,
            net:
                Net {
                    incoming: _,
                    upnp: _,
                    port: _,
                    utp: _,
                    dht: _,
                    lsd: _,
                    encryption: _,
                    proxy: _,
                    blocklist: _,
                    stop_idle: _,
                    public_trackers: _,
                    public_list: _,
                    extra_trackers: _,
                    watch_dir: _,
                    watch_quiet: _,
                    banned: _,
                },
            upload: _,
            seeding:
                Seeding {
                    ratio_on: _,
                    ratio: _,
                    minutes_on: _,
                    minutes: _,
                    seeds_on: _,
                    seeds: _,
                },
            guards:
                Guards {
                    upload_auto: _,
                    metered: _,
                },
        } = dlg.choice();
        // (setting, its control's role and name, the tab it is on). A text box is named by its
        // caption without the colon.
        let settings = [
            (
                "assoc",
                CheckBox,
                "Open magnet links and .torrent files with Mister Download Manager",
                TAB_GENERAL,
            ),
            (
                "save_torrent_file",
                CheckBox,
                "Save .torrent links as a normal download",
                TAB_GENERAL,
            ),
            (
                "no_magnets",
                CheckBox,
                "Leave magnet links to another program",
                TAB_GENERAL,
            ),
            (
                "net.watch_dir",
                TextInput,
                "Add the .torrent files saved in this folder",
                TAB_GENERAL,
            ),
            (
                "net.watch_quiet",
                CheckBox,
                "Add them without asking (every file, to the Torrents folder)",
                TAB_GENERAL,
            ),
            (
                "share",
                CheckBox,
                "Keep sharing torrents after they finish",
                TAB_SHARING,
            ),
            (
                "seeding.ratio_on",
                CheckBox,
                "Stop sharing at a share ratio of",
                TAB_SHARING,
            ),
            (
                "seeding.ratio",
                TextInput,
                "Stop sharing at a share ratio of",
                TAB_SHARING,
            ),
            (
                "seeding.minutes_on",
                CheckBox,
                "Stop sharing after sharing for",
                TAB_SHARING,
            ),
            (
                "seeding.minutes",
                TextInput,
                "Stop sharing after sharing for",
                TAB_SHARING,
            ),
            (
                "seeding.seeds_on",
                CheckBox,
                "Stop sharing once other seeds reach",
                TAB_SHARING,
            ),
            (
                "seeding.seeds",
                TextInput,
                "Stop sharing once other seeds reach",
                TAB_SHARING,
            ),
            (
                "guards.metered",
                CheckBox,
                "Pause sharing on metered connections (mobile data, hotspots)",
                TAB_SHARING,
            ),
            (
                "upload.0",
                CheckBox,
                "Limit uploading for all torrents to",
                TAB_SHARING,
            ),
            (
                "upload.1",
                TextInput,
                "Limit uploading for all torrents to",
                TAB_SHARING,
            ),
            (
                "guards.upload_auto",
                CheckBox,
                "Use at most half of my upload speed (measured automatically)",
                TAB_SHARING,
            ),
            (
                "net.incoming",
                CheckBox,
                "Accept incoming connections",
                TAB_CONNECTION,
            ),
            ("net.port", TextInput, "Port", TAB_CONNECTION),
            (
                "net.upnp",
                CheckBox,
                "Map the port on the router (UPnP)",
                TAB_CONNECTION,
            ),
            (
                "net.utp",
                CheckBox,
                "Connect over uTP too (UDP)",
                TAB_CONNECTION,
            ),
            (
                "net.proxy",
                CheckBox,
                "Use the proxy (Options → Proxy / Socks, SOCKS5)",
                TAB_CONNECTION,
            ),
            (
                "net.stop_idle",
                CheckBox,
                "Stop the torrent engine when no torrent is running",
                TAB_CONNECTION,
            ),
            ("net.dht", CheckBox, "Find peers through the DHT", TAB_PEERS),
            (
                "net.lsd",
                CheckBox,
                "Find peers on the local network",
                TAB_PEERS,
            ),
            ("net.encryption", ComboBox, "Encryption:", TAB_PEERS),
            (
                "net.blocklist",
                TextInput,
                "Block the addresses in this list (P2P or eMule format)",
                TAB_PEERS,
            ),
            ("net.banned", Button, "Banned peers...", TAB_PEERS),
            (
                "net.public_trackers",
                CheckBox,
                "Add the trackers of this public list to public torrents:",
                TAB_TRACKERS,
            ),
            (
                "net.public_list",
                TextInput,
                "Add the trackers of this public list to public torrents",
                TAB_TRACKERS,
            ),
            (
                "net.extra_trackers",
                Button,
                "Own trackers...",
                TAB_TRACKERS,
            ),
        ];
        let pages: Vec<_> = (0..TABS.len()).map(|t| tab_controls(&mut dlg, t)).collect();
        for (setting, role, name, tab) in settings {
            let on: Vec<usize> = pages
                .iter()
                .enumerate()
                .filter(|(_, controls)| controls.iter().any(|(r, n, _)| *r == role && n == name))
                .map(|(t, _)| t)
                .collect();
            assert_eq!(
                on,
                vec![tab],
                "{setting} ({role:?} {name:?}) is on tab {}; the tabs have {pages:#?}",
                TABS[tab].0
            );
        }
        // Nothing else on the pages: each control is one of the settings above, or a button
        // that helps with one (the watched folder's "...", Windows Firewall's rule).
        let helpers = [
            (Button, "...", TAB_GENERAL),
            (Button, "Allow...", TAB_CONNECTION),
            (Button, "Remove rule", TAB_CONNECTION),
        ];
        for (t, controls) in pages.iter().enumerate() {
            for (role, name, bounds) in controls {
                assert!(
                    settings
                        .iter()
                        .map(|(_, r, n, at)| (r, n, at))
                        .chain(helpers.iter().map(|(r, n, at)| (r, n, at)))
                        .any(|(r, n, at)| r == role && n == name && *at == t),
                    "{role:?} {name:?} on tab {} isn't in the list",
                    TABS[t].0
                );
                // Inside the page: x 10..(WIDTH − 11), y 28..(PANE_H + 6).
                let b = bounds.expect("a control has its place");
                assert!(
                    b.x0 >= 10.0
                        && b.x1 <= f64::from(WIDTH) - 11.0
                        && b.y0 >= 28.0
                        && b.y1 <= f64::from(PANE_H) + 6.0,
                    "{name:?} on tab {} is outside the page: {b:?}",
                    TABS[t].0
                );
            }
        }
        // `/show torrent-settings:<name>` and the windows over their tabs.
        for (i, (key, _)) in TABS.iter().enumerate() {
            assert!(dlg.open_tab(key));
            assert_eq!(dlg.tab, i);
        }
        assert!(!dlg.open_tab("nothing"));
        dlg.open_banned();
        assert_eq!(dlg.tab, TAB_PEERS);
        dlg.banned_box = None;
        dlg.open_own_trackers();
        assert_eq!(dlg.tab, TAB_TRACKERS);
    }
}
