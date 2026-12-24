//! File Properties (double-click / right-click → Properties;
//! notes/ui-spec/scheduler-and-misc.md §5). Light in both modes, as IDM's.

use std::path::{Path, PathBuf};

use egui::{Pos2, Ui, vec2};

use crate::chrome::{IconKey, ShellIcons};
use crate::dialogs::{Outcome, window};
use crate::model::{Item, Status};
use crate::winui::{self, ButtonKind, LIGHT_BG, LIGHT_TEXT, r, text};

/// What OK changes.
pub struct Changes {
    pub id: u64,
    pub description: String,
    pub referer: Option<String>,
    pub login: Option<(String, String)>,
    /// A new address for a download that isn't finished (Refresh download address).
    pub address: Option<url::Url>,
    /// Move the file (finished) or its destination (not started) into this folder.
    pub move_to: Option<PathBuf>,
    /// "Through …" changed (#44): downloaded directly (true) or through the account again.
    pub direct: Option<bool>,
    /// Connection... changed its own request settings (#1778): the next start asks with them.
    pub own: Option<crate::model::OwnRequest>,
}

pub struct Properties {
    pub id: u64,
    address: String,
    /// A video's file address (#795), read only: its page is the web page it was obtained
    /// from, not an address to change here.
    stream: bool,
    description: String,
    referer: String,
    login: String,
    password: String,
    move_to: Option<PathBuf>,
    error: Option<String>,
    /// The debrid accounts (#44): "Through …" shows while one takes the address.
    route: crate::debrid::Route,
    direct: bool,
    files_requested: bool,
    /// Its own request settings as Connection... left them (#1778), kept on OK.
    own: crate::model::OwnRequest,
    /// Connection...'s window while it is open, and the most connections Options allows.
    request: Option<(crate::requestedit::RequestEdit, u32)>,
    request_wanted: bool,
    /// A phone's page (phone.rs): what floats over it, and the changes it made (applied at once).
    phone: PhoneState,
}

/// The window's width: the desktop's, or on a phone (phone.rs) the page's.
fn width(ctx: &egui::Context) -> f32 {
    crate::app::phone::layout_width(ctx, 477.0)
}

/// On a phone, a row under the login for what the desktop has beside it (Through {service},
/// Connection...): what follows moves this much lower for each.
const PHONE_ROW: f32 = 26.0;

/// How much taller the window is on a phone: that row, and the big buttons under the result
/// line (OK, then Open and Files...) where the desktop has them beside it.
fn phone_height(ctx: &egui::Context) -> f32 {
    if crate::app::phone::active(ctx) {
        2.0 * PHONE_ROW + 2.0 * crate::app::phone::BUTTON_H + 8.0 + 10.0
    } else {
        0.0
    }
}

/// How much taller a torrent's window is on a desktop: its three buttons (Files..., Open, OK)
/// have a row of their own under the last two lines (#3691: beside them, the lines had too
/// little room in most languages).
const TORRENT_ROW: f32 = 40.0;

/// The window's client size for `item`.
fn window_size(ctx: &egui::Context, item: &Item) -> [f32; 2] {
    let more = if crate::app::phone::active(ctx) {
        phone_height(ctx)
    } else if item.torrent.is_some() {
        TORRENT_ROW
    } else {
        0.0
    };
    [width(ctx), 420.0 + more]
}

impl Properties {
    pub fn new(item: &Item, route: crate::debrid::Route) -> Self {
        let (login, password) = item.login.clone().unwrap_or_default();
        let stream = *item.file_address() != item.url;
        Properties {
            id: item.id,
            address: item.file_address().to_string(),
            stream,
            description: item.description.clone(),
            referer: item.context.referer.clone().unwrap_or_default(),
            login,
            password,
            move_to: None,
            error: None,
            route,
            direct: item.direct,
            files_requested: false,
            own: item.own.clone(),
            request: None,
            request_wanted: false,
            phone: PhoneState::default(),
        }
    }

    /// The changes a phone's page made since the last frame (each applied at once, as Android's
    /// settings are; the page stays open).
    pub fn take_applied(&mut self) -> Option<Changes> {
        self.phone.applied.take()
    }

    pub fn take_files_requested(&mut self) -> bool {
        std::mem::take(&mut self.files_requested)
    }

    /// Connection... was pressed: the app opens its window with [`Properties::open_request`].
    pub fn take_request_wanted(&mut self) -> bool {
        std::mem::take(&mut self.request_wanted)
    }

    /// Connection...'s window (#1778), its number of connections starting at what the download
    /// gets now (`current`); at most `limit`.
    pub fn open_request(&mut self, current: u32, limit: u32) {
        let edit = crate::requestedit::RequestEdit::download(&self.own, current);
        self.request = Some((edit, limit));
    }

    /// A download whose own request settings can be changed here: a file MDM's engine
    /// downloads (not a video's or gallery's helper, a torrent or a service's transfer), not
    /// finished. While it runs they show, greyed: they apply as it starts.
    pub(crate) fn request_editable(item: &Item) -> bool {
        item.status != Status::Complete
            && item.video.is_none()
            && item.gallery.is_none()
            && item.torrent.is_none()
            && item.remote.is_none()
    }

    /// `item` took a new address while this window was open (the browser's next download of
    /// its file, after Refresh download address): the window shows it, and its Referer, so OK
    /// keeps them rather than putting back what the window opened with.
    pub fn readdressed(&mut self, item: &Item) {
        self.address = item.file_address().to_string();
        self.referer = item.context.referer.clone().unwrap_or_default();
    }

    /// `item` is read every frame, so status and size stay live.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        icons: &mut ShellIcons,
        item: &Item,
    ) -> Outcome<Changes> {
        // A phone: Android's page of rows, each change applied at once (phone.rs).
        if crate::app::phone::active(ctx) {
            return self.phone_show(ctx, item);
        }
        let outcome = window(
            ctx,
            &format!("properties-{}", self.id),
            "File Properties",
            window_size(ctx, item),
            false,
            LIGHT_BG(),
            |ui, o| self.body(ui, o, icons, item),
        );
        // Connection... (#1778): its own window over this one, until OK or Cancel.
        let running = item.live.is_some();
        if let Some((edit, limit)) = &mut self.request {
            let limit = *limit;
            // Above File Properties, with the keyboard (a question's window), as its own window.
            let out = crate::dialogs::question(
                ctx,
                &format!("properties-request-{}", self.id),
                // i18n: window title: a download's own request settings (User-Agent, headers, connections, proxy), from File Properties → Connection...
                "Connection settings",
                // With the Mirrors box (#1693) under the proxy.
                [460.0, 284.0 + 26.0 + crate::requestedit::MIRRORS_H],
                false,
                LIGHT_BG(),
                |ui, o| {
                    let bottom = edit.fields(ui, o, 14.0, 460.0, !running, limit);
                    crate::options::ok_cancel(ui, o, 460.0 - 14.0 - 154.0, bottom + 6.0, !running)
                },
            );
            match out {
                Outcome::Open => {}
                Outcome::Closed => self.request = None,
                Outcome::Done(()) => match edit.read(limit) {
                    Ok(e) => {
                        self.own = crate::model::OwnRequest {
                            user_agent: e.user_agent,
                            headers: e.headers,
                            proxy: e.proxy,
                            connections: e.connections,
                            mirrors: e.mirrors,
                        };
                        self.request = None;
                    }
                    Err(why) => edit.error = Some(why),
                },
            }
        }
        match outcome {
            Outcome::Done(()) => Outcome::Done(self.changes(item)),
            Outcome::Closed => Outcome::Closed,
            Outcome::Open => Outcome::Open,
        }
    }

    /// What OK (or a phone's change) gives: the fields as they are now.
    fn changes(&mut self, item: &Item) -> Changes {
        let address = url::Url::parse(self.address.trim())
            .ok()
            .filter(|u| self.address_editable(item) && *u != item.url);
        let referer = self.referer.trim();
        Changes {
            id: self.id,
            description: self.description.clone(),
            referer: (!referer.is_empty()).then(|| referer.to_owned()),
            login: (!self.login.is_empty()).then(|| (self.login.clone(), self.password.clone())),
            address,
            move_to: self.move_to.take(),
            direct: (self.direct != item.direct).then_some(self.direct),
            own: (self.own != item.own).then(|| self.own.clone()),
        }
    }

    /// The address can be replaced (Refresh download address) while the download isn't finished
    /// or running, unless it isn't a file's address: a video's stream (#795) or a torrent's
    /// magnet link or .torrent file (#904), which are shown read only. The same answer decides
    /// the field and OK's check, so a field that can't be edited never holds OK back.
    fn address_editable(&self, item: &Item) -> bool {
        item.status != Status::Complete
            && item.live.is_none()
            // Its resume state is being moved (#1739): rewritten once it is at its place.
            && item.move_from.is_none()
            && !self.stream
            && item.torrent.is_none()
    }

    /// OK closes the window: the address, when it can be replaced, is one MDM downloads.
    fn address_ok(&self, item: &Item) -> bool {
        !self.address_editable(item)
            || url::Url::parse(self.address.trim()).is_ok_and(|u| mdm_engine::supported(&u))
    }

    fn body(&mut self, ui: &mut Ui, o: Pos2, icons: &mut ShellIcons, item: &Item) -> Outcome<()> {
        let p = ui.painter().clone();
        let phone = crate::app::phone::active(ui.ctx());
        let w = width(ui.ctx());
        let complete = item.status == Status::Complete;
        let running = item.live.is_some();
        // The address can be replaced while the download isn't finished or running.
        let editable = !complete && !running;
        // A running video's stream changes (the next one, a new address): followed.
        if self.stream || item.video.is_some() && running {
            let now = item.file_address();
            self.stream = *now != item.url;
            if self.stream {
                now.as_str().clone_into(&mut self.address);
            }
        }
        let ext = Path::new(&item.file_name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        icons.paint(ui, IconKey::ExtLarge(ext.clone()), o + vec2(11.0, 11.0));
        // Values that can be selected and copied (D2527), cut with "..." to fit until focused.
        let fit_dir = |ui: &mut Ui, x: f32, base: f32, s: &str, ltr: bool| {
            winui::select_fit(
                ui,
                o.x + x,
                o.y + base,
                s,
                LIGHT_TEXT(),
                o.x + w - 11.0,
                ltr,
                ("props", base as i32),
            );
        };
        let fit = |ui: &mut Ui, x: f32, base: f32, s: &str| fit_dir(ui, x, base, s, false);
        fit(ui, 87.0, 31.0, &item.file_name);
        winui::etched_h(&p, o.x + 11.0, o.y + 50.0, w - 21.0);
        let size = item.size.map_or_else(String::new, |s| {
            crate::i18n::fmt(
                crate::i18n::t("{size} ({bytes} Bytes)"),
                &[
                    ("size", &crate::dialogs::dialog_size(s)),
                    ("bytes", &crate::i18n::integer(s)),
                ],
            )
        });
        // The values' column: IDM's 87, or after the widest label when a translation is longer
        // (the boxes keep their right edges).
        // Complete with a warning (#2064): the warning whole.
        let status = item
            .checksum_warning_text(false)
            .unwrap_or_else(|| item.status_text());
        let col = [
            "Type:",
            "Status:",
            "Size:",
            "Save To:",
            "Address:",
            "Description:",
            "Referer:",
            "Server:",
        ]
        .iter()
        .map(|l| 11.0 + winui::text_width(&p, crate::i18n::t(l)).ceil() + 6.0)
        .fold(87.0_f32, f32::max);
        for (label, base, value) in [
            // i18n: label before the kind of file ("ZIP File")
            (
                crate::i18n::mark("Type:"),
                69.0,
                file_type(&item.file_name, &ext),
            ),
            // i18n: label before the download's state
            (crate::i18n::mark("Status:"), 88.0, status),
            (crate::i18n::mark("Size:"), 108.0, size),
        ] {
            text(
                &p,
                o.x + 11.0,
                o.y + base,
                crate::i18n::t(label),
                LIGHT_TEXT(),
            );
            fit(ui, col, base, &value);
        }
        // Where its server was (#140): as the last run saw it, or the running one sees it.
        // i18n: label before where a download's server is (its country and round trip)
        text(
            &p,
            o.x + 11.0,
            o.y + 128.0,
            crate::i18n::t("Server:"),
            LIGHT_TEXT(),
        );
        let seen = item
            .snap
            .as_ref()
            .and_then(|s| s.server.as_ref())
            .map(crate::whereis::Seen::from)
            .or_else(|| item.server.clone());
        // A video's server is its file's once MDM's engine has downloaded it (#769, #795), as
        // the progress window shows it; yt-dlp's own and gallery-dl's are theirs.
        let helpers = item.video.is_some() || item.gallery.is_some();
        if item.torrent.is_some() || helpers && seen.is_none() {
            // i18n: Properties, where a download's server is: a torrent, a video or a gallery has no single server of MDM's own
            fit(
                ui,
                col,
                128.0,
                crate::i18n::t("not one server (peers, or a helper's)"),
            );
        } else if seen.is_some() {
            crate::whereis::line(
                ui,
                o.x + col,
                o.y + 128.0,
                o.x + w - 11.0,
                seen.as_ref(),
                &format!("props-{}", self.id),
            );
        } else {
            // i18n: Properties, where a download's server is: not seen yet (it hasn't run)
            fit(ui, col, 128.0, crate::i18n::t("known once it has run"));
        }

        text(
            &p,
            o.x + 11.0,
            o.y + 154.0,
            crate::i18n::t("Save To:"),
            LIGHT_TEXT(),
        );
        let dest = match &self.move_to {
            Some(dir) => dir.join(&item.file_name),
            None => item.dest.clone(),
        };
        readonly(
            ui,
            r(o, col, 140.0, w - 94.0 - col, 23.0),
            &dest.display().to_string(),
        );
        // Moving: a finished file is moved; one that hasn't started gets a new destination; one
        // stopped part-way takes its part file and resume state along (#1739).
        let refused = item.move_refused();
        let movable = refused.is_none();
        let pick = winui::button_light(
            ui,
            r(o, w - 84.0, 141.0, 73.0, 21.0),
            // i18n: verb: move the file to another folder
            "Move",
            if movable {
                ButtonKind::Normal
            } else {
                ButtonKind::Disabled
            },
            false,
        );
        let pick = winui::why_disabled(pick, !movable, refused.unwrap_or_default()).clicked();
        if pick && movable {
            let title = crate::i18n::t("Move to folder").to_owned();
            let from = item.dest.parent().unwrap_or(Path::new(".")).to_path_buf();
            winui::start_pick(ui.ctx(), &format!("move-to-{}", self.id), move || {
                crate::winui::file_dialog(&title)
                    .set_directory(from)
                    .pick_folder()
            });
        }
        if let Some(dir) = winui::picked(ui.ctx(), &format!("move-to-{}", self.id)) {
            self.move_to = Some(dir);
        }

        text(
            &p,
            o.x + 11.0,
            o.y + 185.0,
            crate::i18n::t("Address:"),
            LIGHT_TEXT(),
        );
        let address_editable = self.address_editable(item);
        if address_editable {
            let edit = winui::edit_light(
                ui,
                r(o, col, 171.0, w - 10.0 - col, 23.0),
                &mut self.address,
                true,
                false,
            );
            if edit.changed() {
                self.error = None;
            }
        } else {
            readonly(ui, r(o, col, 171.0, w - 10.0 - col, 23.0), &self.address);
        }
        text(
            &p,
            o.x + 11.0,
            o.y + 216.0,
            crate::i18n::t("Description:"),
            LIGHT_TEXT(),
        );
        winui::edit_light(
            ui,
            r(o, col, 202.0, w - 10.0 - col, 23.0),
            &mut self.description,
            true,
            false,
        );
        winui::etched_h(&p, o.x + 11.0, o.y + 233.0, w - 21.0);
        text(
            &p,
            o.x + 11.0,
            o.y + 251.0,
            crate::i18n::t("The web page from which this file was obtained:"),
            LIGHT_TEXT(),
        );
        // A video's page, a file's referer (#795).
        match item.web_page() {
            Some(page) => fit_dir(ui, 11.0, 272.0, page, true),
            // i18n: the web page is not known
            None => fit(ui, 11.0, 272.0, crate::i18n::t("Unknown")),
        }
        winui::etched_h(&p, o.x + 11.0, o.y + 282.0, w - 21.0);
        // i18n: HTTP term (sic): the page the download was started from
        text(
            &p,
            o.x + 11.0,
            o.y + 305.0,
            crate::i18n::t("Referer:"),
            LIGHT_TEXT(),
        );
        // Changed while the download isn't finished or running; else read-only, and copied.
        if editable {
            winui::edit_light(
                ui,
                r(o, col, 291.0, w - 10.0 - col, 23.0),
                &mut self.referer,
                true,
                false,
            );
        } else {
            readonly(ui, r(o, col, 291.0, w - 10.0 - col, 23.0), &self.referer);
        }
        // i18n: noun: label before the user name
        winui::text_right(
            &p,
            o.x + 110.0,
            o.y + 334.0,
            crate::i18n::t("Login"),
            LIGHT_TEXT(),
        );
        winui::edit_light(
            ui,
            r(o, 120.0, 321.0, 189.0, 21.0),
            &mut self.login,
            editable,
            false,
        );
        winui::text_right(
            &p,
            o.x + 110.0,
            o.y + 363.0,
            crate::i18n::t("Password"),
            LIGHT_TEXT(),
        );
        password(
            ui,
            r(o, 120.0, 350.0, 189.0, 21.0),
            &mut self.password,
            editable,
        );
        // Through a debrid account (#44), beside the login: unticked, downloaded directly. It
        // changes while the download isn't running or finished.
        if let Some(service) = self.route.service(&item.url) {
            let mut on = !self.direct;
            let caption = crate::i18n::fmt(
                // i18n: File Properties: a check box beside the login, ticked when the download goes through the user's debrid account; {service} the service, "Real-Debrid". Unticked: downloaded directly
                crate::i18n::t("Through {service}"),
                &[("service", service)],
            );
            // On a phone, under the password (no room beside it).
            let at = if phone {
                vec2(11.0, 384.0)
            } else {
                vec2(322.0, 329.0)
            };
            winui::checkbox_light_until(
                ui,
                o + at,
                &mut on,
                &caption,
                editable,
                Some(o.x + w - 10.0),
            );
            self.direct = !on;
        }
        // Its own User-Agent, headers, proxy and number of connections (#1778), under the
        // debrid account's check box: changed while it isn't running, for its next start. On a
        // phone, on a row of its own under the login (and under Through {service}).
        let through_row = phone && self.route.service(&item.url).is_some();
        let mut phone_rows = f32::from(u8::from(through_row));
        if Self::request_editable(item) {
            // i18n: File Properties button: opens the download's own request settings (User-Agent, headers, connections, proxy)
            let label = crate::i18n::mark("Connection...");
            let cw = winui::button_width(&p, label, 73.0).min(140.0);
            let kind = if running {
                ButtonKind::Disabled
            } else {
                ButtonKind::Normal
            };
            let at = if phone {
                let y = 380.0 + PHONE_ROW * phone_rows;
                phone_rows += 1.0;
                r(o, 11.0, y, cw, 21.0)
            } else {
                r(o, w - 10.0 - cw, 350.0, cw, 21.0)
            };
            let pressed = winui::button_light(ui, at, label, kind, false);
            let pressed = winui::why_disabled(
                pressed,
                running,
                // i18n: tooltip of File Properties' greyed Connection... button while the download runs
                "Pause the download to change how it connects",
            )
            .clicked();
            if pressed && !running && self.request.is_none() {
                self.request_wanted = true;
            }
        }
        // What follows moves down past them on a phone.
        let o = o + vec2(0.0, PHONE_ROW * phone_rows);
        winui::etched_h(&p, o.x + 11.0, o.y + 378.0, w - 21.0);
        // The last two lines end before Open, or at the window's edge where the buttons are
        // under them (a phone, a torrent).
        let torrent = item.torrent.is_some();
        let x1 = o.x + if phone || torrent { w - 11.0 } else { 250.0 };
        if !complete {
            let last = item.last_try.clone().unwrap_or_default();
            let last_try = crate::i18n::fmt(
                // i18n: {last} = the date and time of the last attempt to download
                crate::i18n::t("Last try  {last}"),
                &[("last", &last)],
            );
            winui::select_fit(
                ui,
                o.x + 11.0,
                o.y + 396.0,
                &last_try,
                LIGHT_TEXT(),
                x1,
                false,
                "props-last-try",
            );
        }
        // A finished download: how long it took and how fast on average (#2433), in the Last try
        // and Result lines' places (it has none). Nothing for one from before the time was kept.
        if complete && let Some(time) = item.time_taken() {
            let lines = [
                Some(crate::i18n::fmt(
                    // i18n: Properties of a finished download, a line in the place of "Last try": how long it took (only the time it was receiving data: pauses, queues and waits to retry don't count). {duration} like "6 min 12 sec"
                    crate::i18n::t("Time taken  {duration}"),
                    &[("duration", &time)],
                )),
                item.average_rate().map(|bps| {
                    crate::i18n::fmt(
                        // i18n: Properties of a finished download, under "Time taken": its average speed over the time it took. {rate} like "11.300 MB/sec"
                        crate::i18n::t("Average speed  {rate}"),
                        &[("rate", &crate::model::rate(bps))],
                    )
                }),
            ];
            for (k, line) in lines.iter().enumerate() {
                if let Some(line) = line {
                    winui::select_fit(
                        ui,
                        o.x + 11.0,
                        o.y + 396.0 + 19.0 * k as f32,
                        line,
                        LIGHT_TEXT(),
                        x1,
                        false,
                        ("props-taken", k),
                    );
                }
            }
        }
        // The dialog's own error (a bad address) takes the Result line's place while it lasts.
        // Both selected and copied like the values above (D2527).
        if let Some(e) = self.error.clone() {
            winui::select_fit(
                ui,
                o.x + 11.0,
                o.y + 415.0,
                &e,
                winui::ERROR(),
                x1,
                false,
                "props-error",
            );
        } else if !complete {
            let result = item.error.clone().unwrap_or_else(|| item.status_text());
            winui::select_fit(
                ui,
                o.x + 11.0,
                o.y + 415.0,
                &crate::i18n::fmt(
                    // i18n: {result} = how the last attempt ended (a status or an error message)
                    crate::i18n::t("Result: {result}"),
                    &[("result", &result)],
                ),
                LIGHT_TEXT(),
                x1,
                false,
                "props-result",
            );
        }
        // Each as wide as its label in this language (#192).
        let (ok_at, open_at, files_at) = if phone {
            // Big buttons under the result line, OK first, then Open and Files...
            let (b, _) =
                crate::app::phone::button_rects(o, 430.0, w, 2 + usize::from(torrent), true);
            (b[0], b[1], b.get(2).copied().unwrap_or(b[1]))
        } else if torrent {
            let row = winui::button_row(
                &p,
                &[
                    ("Files...", 170.0, 78.0),
                    ("Open", 259.0, 73.0),
                    ("OK", w - 84.0, 73.0),
                ],
                8.0,
                11.0,
                200.0,
            );
            let at = |k: usize| r(o, row[k].0, 390.0 + TORRENT_ROW, row[k].1, 21.0);
            (at(2), at(1), at(0))
        } else {
            // Open into the room before OK.
            let (open_x, open_w) =
                winui::button_row_from_left(&p, &[("Open", 259.0, 73.0)], 8.0, 385.0, 120.0)[0];
            let open = r(o, open_x, 390.0, open_w, 21.0);
            (r(o, w - 84.0, 390.0, 73.0, 21.0), open, open)
        };
        let open = winui::button_light(
            ui,
            open_at,
            // i18n: verb: opens the file
            "Open",
            if complete {
                ButtonKind::Normal
            } else {
                ButtonKind::Disabled
            },
            false,
        );
        let open = winui::why_disabled(
            open,
            !complete,
            // i18n: tooltip of the greyed Open button in File Properties
            "The download isn't complete yet",
        )
        .clicked();
        if open && complete {
            crate::dialogs::open_download(&item.dest, item.moved_away);
        }
        if torrent
            && winui::button_light(
                ui,
                files_at,
                // i18n: File Properties button that opens the selected torrent's file list
                "Files...",
                ButtonKind::Normal,
                false,
            )
            .clicked()
        {
            self.files_requested = true;
        }
        let ok = winui::button_light(ui, ok_at, "OK", ButtonKind::Default, false).clicked();
        let address_ok = self.address_ok(item);
        if winui::escape_pressed(ui) {
            Outcome::Closed
        } else if ok || winui::enter_pressed(ui) {
            if address_ok {
                Outcome::Done(())
            } else {
                self.error =
                    Some(crate::i18n::t("The address must be an http(s) or ftp(s) address").into());
                Outcome::Open
            }
        } else {
            Outcome::Open
        }
    }
}

/// Windows' name for the file type ("BIN File", "Compressed (zipped) Folder").
pub(crate) fn file_type(name: &str, ext: &str) -> String {
    #[cfg(windows)]
    if let Some(t) = crate::win32::type_name(name) {
        return t;
    }
    let _ = name;
    if ext.is_empty() {
        // i18n: noun: a file of no known type
        crate::i18n::t("File").into()
    } else {
        crate::i18n::fmt(
            // i18n: a kind of file, by its extension: {ext} = "ZIP", "PDF"…
            crate::i18n::t("{ext} File"),
            &[("ext", &ext.to_ascii_uppercase())],
        )
    }
}

/// A read-only field holding a path or an address (left-to-right data): the shared one, so it
/// can be copied.
fn readonly(ui: &mut Ui, rc: egui::Rect, value: &str) {
    winui::readonly_field(ui, rc, value, LIGHT_BG(), true, ("props", rc.top() as i32));
}

fn password(ui: &mut Ui, rc: egui::Rect, value: &mut String, enabled: bool) {
    winui::password_light_on(ui, rc, value, enabled, LIGHT_BG());
}

// ---- a phone's page (phone.rs, phonekit) ------------------------------------------------------

/// What a phone's page edits in a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhoneField {
    Address,
    Description,
    Referer,
    /// Connection settings' User-Agent, connections, proxy (a choice) and its address.
    Agent,
    Connections,
    Proxy,
    ProxyAddress,
    /// Its mirrors (#1693), separated by spaces.
    Mirrors,
}

/// What a phone's page edits in a form (a sheet of fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhoneForm {
    Login,
    /// A request header: the one at this index, or a new one.
    Header(Option<usize>),
}

/// A phone's page's state: the dialog or form over it, and the changes made since the last
/// frame.
#[derive(Default)]
struct PhoneState {
    dialog: Option<(PhoneField, crate::phonekit::Dialog)>,
    form: Option<(PhoneForm, crate::phonekit::Form)>,
    applied: Option<Changes>,
}

/// A tap on a row of a phone's page.
enum PhoneTap {
    None,
    Open,
    Files,
    Move,
    Edit(PhoneField),
    Login,
    Through,
    Request,
    Header(Option<usize>),
}

impl Properties {
    /// The phone's File Properties: a page of rows (the file, its state, where it is, its
    /// address and request), each editable one opening a dialog whose change applies at once;
    /// Connection settings a page over it. Back closes what floats over it first.
    fn phone_show(&mut self, ctx: &egui::Context, item: &Item) -> Outcome<Changes> {
        use crate::phonekit as kit;
        let key = format!("properties-{}", self.id);
        // A window for Back (android.rs: it closes this, not the app).
        crate::crash::window(&key);
        // A running video's stream changes (the next one, a new address): followed.
        if self.stream || item.video.is_some() && item.live.is_some() {
            let now = item.file_address();
            self.stream = *now != item.url;
            if self.stream {
                now.as_str().clone_into(&mut self.address);
            }
        }
        let floating = self.phone.dialog.is_some() || self.phone.form.is_some();
        let id = egui::Id::unique(("phone-properties", self.id));
        let (tap, back) = kit::page_plain(
            ctx,
            id,
            // i18n: the phone's download Properties page's title
            crate::i18n::t("Properties"),
            floating || self.request.is_some(),
            |ui| self.phone_rows(ui, item),
        );
        let tap = if self.request.is_some() {
            let (tap, back) = self.phone_request(ctx, item, floating);
            if back {
                self.request = None;
            }
            tap
        } else {
            tap
        };
        self.phone_tap(ctx, tap, item);
        self.phone_floating(ctx, item);
        if let Some(dir) = winui::picked(ctx, &format!("move-to-{}", self.id)) {
            self.move_to = Some(dir);
            self.phone.applied = Some(self.changes(item));
        }
        if back { Outcome::Closed } else { Outcome::Open }
    }

    /// The page's rows; the one tapped.
    fn phone_rows(&mut self, ui: &mut Ui, item: &Item) -> PhoneTap {
        use crate::app::phone::Ico;
        use crate::phonekit::{self as kit, Row, Trailing, no_colon};
        let rid = |s: &str| egui::Id::unique(("phone-properties-row", self.id, s.to_owned()));
        let complete = item.status == Status::Complete;
        let running = item.live.is_some();
        let editable = !complete && !running;
        let mut tap = PhoneTap::None;
        let ext = Path::new(&item.file_name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        // The file: its type over its whole name; Open once it is finished.
        kit::info_row(
            ui,
            &file_type(&item.file_name, &ext),
            &crate::i18n::isolate(&item.file_name),
            None,
        );
        if complete {
            // i18n: verb: opens the file
            let r = Row::new(crate::i18n::t("Open")).icon(Ico::File);
            if kit::row(ui, rid("open"), &r).clicked() {
                tap = PhoneTap::Open;
            }
        }
        if item.torrent.is_some() {
            let r = Row::new(crate::i18n::t("Torrent files"))
                .icon(Ico::Folder)
                .trailing(Trailing::Chevron);
            if kit::row(ui, rid("files"), &r).clicked() {
                tap = PhoneTap::Files;
            }
        }
        kit::divider(ui, 0.0);
        // Its state: status (a checksum's warning whole), size, server, the last try.
        let warning = item.checksum_warning_text(false);
        let status = warning.clone().unwrap_or_else(|| item.status_text());
        let t = kit::tones();
        let status_ink = (warning.is_some() || item.status == Status::Error).then_some(t.error);
        kit::info_row(ui, no_colon(crate::i18n::t("Status:")), &status, status_ink);
        if let Some(s) = item.size {
            let size = crate::i18n::fmt(
                // i18n: the phone's Properties: a file's size, then its bytes in full: "28.61 MB (30,000,000 bytes)"
                crate::i18n::t("{size} ({bytes} bytes)"),
                &[
                    ("size", &crate::i18n::ltr(&crate::model::size(s))),
                    ("bytes", &crate::app::phonedl::grouped(s)),
                ],
            );
            kit::info_row(ui, no_colon(crate::i18n::t("Size:")), &size, None);
        }
        let seen = item
            .snap
            .as_ref()
            .and_then(|s| s.server.as_ref())
            .map(crate::whereis::Seen::from)
            .or_else(|| item.server.clone());
        let helpers = item.video.is_some() || item.gallery.is_some();
        let server = if item.torrent.is_some() || helpers && seen.is_none() {
            crate::i18n::t("not one server (peers, or a helper's)").to_owned()
        } else if let Some(seen) = &seen {
            crate::whereis::words(seen).unwrap_or_else(|| "...".to_owned())
        } else {
            crate::i18n::t("known once it has run").to_owned()
        };
        kit::info_row(ui, no_colon(crate::i18n::t("Server:")), &server, None);
        // A finished download's time and average speed (#2433), when they are known.
        if complete && let Some(time) = item.time_taken() {
            // i18n: the phone's Properties of a finished download: the label before how long it took (only the time it was receiving data)
            kit::info_row(ui, crate::i18n::t("Time taken"), &time, None);
            if let Some(bps) = item.average_rate() {
                let speed = crate::i18n::ltr(&crate::model::rate(bps));
                kit::info_row(ui, crate::i18n::t("Average speed"), &speed, None);
            }
        }
        if !complete {
            let last = item.last_try.clone().unwrap_or_default();
            let last_try = crate::i18n::fmt(crate::i18n::t("Last try  {last}"), &[("last", &last)]);
            let result = item.error.clone().unwrap_or_else(|| item.status_text());
            let result =
                crate::i18n::fmt(crate::i18n::t("Result: {result}"), &[("result", &result)]);
            kit::info_row(ui, last_try.trim(), &result, None);
        }
        kit::divider(ui, 0.0);
        // Where it is: a tap moves it (a folder picked), unless it can't move now (why, under
        // its path).
        let dest = match &self.move_to {
            Some(dir) => dir.join(&item.file_name),
            None => item.dest.clone(),
        };
        let refused = item.move_refused();
        let path = crate::i18n::ltr(&dest.display().to_string());
        let summary = match refused {
            Some(why) => format!("{path}\n{}", crate::i18n::t(why)),
            None => path,
        };
        // i18n: the phone's Properties: the folder the file is saved in
        let r = Row::new(crate::i18n::t("Save to"))
            .summary(&summary)
            .icon(Ico::Folder)
            .trailing(if refused.is_none() {
                Trailing::Chevron
            } else {
                Trailing::None
            })
            .enabled(refused.is_none());
        if kit::row(ui, rid("save-to"), &r).clicked() {
            tap = PhoneTap::Move;
        }
        // Its address: edited while it isn't finished or running (else shown whole).
        let address = crate::i18n::ltr(&self.address);
        if self.address_editable(item) {
            let r = Row::new(no_colon(crate::i18n::t("Address:")))
                .summary(&address)
                .icon(Ico::Link);
            if kit::row(ui, rid("address"), &r).clicked() {
                tap = PhoneTap::Edit(PhoneField::Address);
            }
        } else {
            kit::info_row(ui, no_colon(crate::i18n::t("Address:")), &address, None);
        }
        let r = Row::new(no_colon(crate::i18n::t("Description:")))
            .summary(&self.description)
            .icon(Ico::Pencil);
        if kit::row(ui, rid("description"), &r).clicked() {
            tap = PhoneTap::Edit(PhoneField::Description);
        }
        let page = item.web_page().unwrap_or(crate::i18n::t("Unknown"));
        kit::info_row(
            ui,
            // i18n: the phone's Properties: the web page the file was found on
            crate::i18n::t("Source page"),
            &crate::i18n::ltr(page),
            None,
        );
        let referer = crate::i18n::ltr(&self.referer);
        if editable {
            let r = Row::new(no_colon(crate::i18n::t("Referer:")))
                .summary(&referer)
                .icon(Ico::Globe);
            if kit::row(ui, rid("referer"), &r).clicked() {
                tap = PhoneTap::Edit(PhoneField::Referer);
            }
        } else if !self.referer.is_empty() {
            kit::info_row(ui, no_colon(crate::i18n::t("Referer:")), &referer, None);
        }
        // The login: user name and password in one form.
        if editable {
            let r = Row::new(crate::i18n::t("Login"))
                .summary(&self.login)
                .icon(Ico::Shield);
            if kit::row(ui, rid("login"), &r).clicked() {
                tap = PhoneTap::Login;
            }
        } else if !self.login.is_empty() {
            kit::info_row(ui, crate::i18n::t("Login"), &self.login, None);
        }
        // Through a debrid account (#44): a switch, while it isn't running or finished.
        if let Some(service) = self.route.service(&item.url) {
            let caption =
                crate::i18n::fmt(crate::i18n::t("Through {service}"), &[("service", service)]);
            let r = Row::new(&caption)
                .trailing(Trailing::Switch(!self.direct))
                .enabled(editable);
            if kit::row(ui, rid("through"), &r).clicked() {
                tap = PhoneTap::Through;
            }
        }
        // Its own request settings (#1778): a page over this one, while it doesn't run.
        if Self::request_editable(item) {
            let why = if running {
                crate::i18n::t("Pause the download to change how it connects")
            } else {
                ""
            };
            let r = Row::new(crate::i18n::t("Connection settings"))
                .summary(why)
                .icon(Ico::Sliders)
                .trailing(Trailing::Chevron)
                .enabled(!running);
            if kit::row(ui, rid("request"), &r).clicked() {
                tap = PhoneTap::Request;
            }
        }
        tap
    }

    /// Connection settings over the page: User-Agent, connections, proxy and request headers,
    /// each change applied at once. The row tapped, and whether it went back.
    fn phone_request(
        &mut self,
        ctx: &egui::Context,
        item: &Item,
        floating: bool,
    ) -> (PhoneTap, bool) {
        use crate::app::phone::Ico;
        use crate::phonekit::{self as kit, Row, Trailing, no_colon};
        let running = item.live.is_some();
        let Some((edit, _)) = &self.request else {
            return (PhoneTap::None, true);
        };
        let edit = edit.clone();
        let rid = |s: &str| egui::Id::unique(("phone-request-row", self.id, s.to_owned()));
        kit::page_plain(
            ctx,
            egui::Id::unique(("phone-properties-request", self.id)),
            crate::i18n::t("Connection settings"),
            floating,
            |ui| {
                let mut tap = PhoneTap::None;
                if running {
                    kit::info_row(
                        ui,
                        crate::i18n::t("Connection settings"),
                        crate::i18n::t("Pause the download to change how it connects"),
                        None,
                    );
                }
                let agent = if edit.agent.trim().is_empty() {
                    crate::i18n::t("Empty: the browser's, or the one set in Options").to_owned()
                } else {
                    crate::i18n::ltr(&edit.agent)
                };
                let r = Row::new(no_colon(crate::i18n::t("User-Agent:")))
                    .summary(&agent)
                    .icon(Ico::Globe)
                    .enabled(!running);
                if kit::row(ui, rid("agent"), &r).clicked() {
                    tap = PhoneTap::Edit(PhoneField::Agent);
                }
                let conns = if edit.own_conns {
                    edit.conns.clone()
                } else {
                    format!(
                        "{} ({})",
                        crate::i18n::t(crate::requestedit::PROXY_CHOICES[0]),
                        edit.conns
                    )
                };
                let r = Row::new(crate::i18n::t("Connections per download"))
                    .summary(&conns)
                    .icon(Ico::Speed)
                    .enabled(!running);
                if kit::row(ui, rid("conns"), &r).clicked() {
                    tap = PhoneTap::Edit(PhoneField::Connections);
                }
                let mut proxy =
                    crate::i18n::t(crate::requestedit::PROXY_CHOICES[edit.proxy.min(2)])
                        .trim_end_matches([':', '：'])
                        .to_owned();
                if edit.proxy == 2 {
                    proxy = format!("{proxy} {}", crate::i18n::ltr(&edit.proxy_addr));
                }
                let r = Row::new(no_colon(crate::i18n::t("Proxy:")))
                    .summary(&proxy)
                    .icon(Ico::Shield)
                    .enabled(!running);
                if kit::row(ui, rid("proxy"), &r).clicked() {
                    tap = PhoneTap::Edit(PhoneField::Proxy);
                }
                // Its mirrors (#1693): their hosts, or none.
                let mirrors = crate::requestedit::parse_mirrors(&edit.mirrors)
                    .unwrap_or_default()
                    .iter()
                    .map(|u| crate::i18n::ltr(u.host_str().unwrap_or("?")))
                    .collect::<Vec<_>>()
                    .join(", ");
                // i18n: a download's Connection settings on a phone: the row of its mirrors, other addresses of the same file that parts of it come from
                let r = Row::new(crate::i18n::t("Mirrors"))
                    .summary(&mirrors)
                    .icon(Ico::Globe)
                    .enabled(!running);
                if kit::row(ui, rid("mirrors"), &r).clicked() {
                    tap = PhoneTap::Edit(PhoneField::Mirrors);
                }
                // i18n: a download's Connection settings on a phone: the heading over its request headers (each a row: name, value)
                kit::section_header(ui, crate::i18n::t("Request headers"));
                let headers = mdm_ipc::siterules::parse_headers(&edit.headers).unwrap_or_default();
                for (k, (name, value)) in headers.iter().enumerate() {
                    let r = Row::new(name)
                        .summary(value)
                        .trailing(Trailing::Chevron)
                        .enabled(!running);
                    if kit::row(ui, rid(&format!("header-{k}")), &r).clicked() {
                        tap = PhoneTap::Header(Some(k));
                    }
                }
                // i18n: a download's Connection settings on a phone: the row that adds a request header
                let r = Row::new(crate::i18n::t("Add a header"))
                    .icon(Ico::Plus)
                    .enabled(!running);
                if kit::row(ui, rid("header-add"), &r).clicked() {
                    tap = PhoneTap::Header(None);
                }
                tap
            },
        )
    }

    /// Acts on a tap: opens its dialog or form, or does it.
    fn phone_tap(&mut self, ctx: &egui::Context, tap: PhoneTap, item: &Item) {
        use crate::phonekit::{Dialog, Form, FormField, Keyboard, no_colon};
        let text = |title: &str, value: &str| {
            Dialog::text(no_colon(title), no_colon(title), value, false, None)
        };
        match tap {
            PhoneTap::None => {}
            PhoneTap::Open => crate::dialogs::open_download(&item.dest, item.moved_away),
            PhoneTap::Files => self.files_requested = true,
            PhoneTap::Move => {
                let title = crate::i18n::t("Move to folder").to_owned();
                let from = item.dest.parent().unwrap_or(Path::new(".")).to_path_buf();
                winui::start_pick(ctx, &format!("move-to-{}", self.id), move || {
                    crate::winui::file_dialog(&title)
                        .set_directory(from)
                        .pick_folder()
                });
            }
            PhoneTap::Edit(f) => {
                let edit = self.request.as_ref().map(|(e, _)| e.clone());
                let d = match f {
                    PhoneField::Address => text(crate::i18n::t("Address:"), &self.address),
                    PhoneField::Description => {
                        text(crate::i18n::t("Description:"), &self.description)
                    }
                    PhoneField::Referer => text(crate::i18n::t("Referer:"), &self.referer),
                    PhoneField::Agent => text(
                        crate::i18n::t("User-Agent:"),
                        &edit.map(|e| e.agent).unwrap_or_default(),
                    ),
                    PhoneField::Connections => {
                        let e = edit.unwrap_or_else(|| {
                            crate::requestedit::RequestEdit::download(&self.own, 1)
                        });
                        let mut d = Dialog::text(
                            crate::i18n::t("Connections per download"),
                            crate::i18n::t("Connections per download"),
                            if e.own_conns { &e.conns } else { "" },
                            true,
                            None,
                        );
                        if let Dialog::Text { label, .. } = &mut d {
                            *label = format!(
                                "{} ({})",
                                crate::i18n::t("Connections per download"),
                                crate::i18n::fmt(
                                    // i18n: a download's Connection settings on a phone, the connections dialog's label: left empty, Options' number applies
                                    crate::i18n::t("empty: {n}, as in Options"),
                                    &[("n", &e.conns)],
                                )
                            );
                        }
                        d
                    }
                    PhoneField::Proxy => Dialog::choice(
                        no_colon(crate::i18n::t("Proxy:")),
                        crate::requestedit::PROXY_CHOICES
                            .iter()
                            .map(|c| crate::i18n::t(c).trim_end_matches([':', '：']).to_owned())
                            .collect(),
                        edit.map(|e| e.proxy),
                    ),
                    PhoneField::ProxyAddress => text(
                        crate::i18n::t("Proxy:"),
                        &edit.map(|e| e.proxy_addr).unwrap_or_default(),
                    ),
                    PhoneField::Mirrors => Dialog::text(
                        crate::i18n::t("Mirrors"),
                        // i18n: a download's Connection settings on a phone: the label of the box of its mirrors, other addresses of the same file
                        crate::i18n::t("Other addresses of the same file, separated by spaces"),
                        &edit
                            .map(|e| e.mirrors.split_whitespace().collect::<Vec<_>>().join(" "))
                            .unwrap_or_default(),
                        false,
                        None,
                    ),
                };
                self.phone.dialog = Some((f, d));
            }
            PhoneTap::Login => {
                let mut f = Form::new(
                    crate::i18n::t("Login"),
                    vec![
                        FormField::new(crate::i18n::t("Login"), &self.login, Keyboard::Text),
                        FormField::new(crate::i18n::t("Password"), &self.password, Keyboard::Text)
                            .secret(),
                    ],
                    // i18n: verb: a phone's form's main button: keep what was typed
                    crate::i18n::t("Save"),
                );
                if !self.login.is_empty() {
                    f = f.deletable();
                }
                self.phone.form = Some((PhoneForm::Login, f));
            }
            PhoneTap::Through => {
                crate::phonekit::haptic();
                self.direct = !self.direct;
                self.phone.applied = Some(self.changes(item));
            }
            PhoneTap::Request => {
                if self.request.is_none() {
                    self.request_wanted = true;
                }
            }
            PhoneTap::Header(at) => {
                let headers = self
                    .request
                    .as_ref()
                    .and_then(|(e, _)| mdm_ipc::siterules::parse_headers(&e.headers).ok())
                    .unwrap_or_default();
                let (name, value) = at.and_then(|k| headers.get(k).cloned()).unwrap_or_default();
                let mut f = Form::new(
                    // i18n: a download's Connection settings on a phone: the title of the form of one request header
                    crate::i18n::t("Request header"),
                    vec![
                        // i18n: a request header's name (X-Token), in its form on a phone
                        FormField::new(crate::i18n::t("Name"), &name, Keyboard::Text),
                        // i18n: a request header's value, in its form on a phone
                        FormField::new(crate::i18n::t("Value"), &value, Keyboard::Text),
                    ],
                    crate::i18n::t("Save"),
                );
                if at.is_some() {
                    f = f.deletable();
                }
                self.phone.form = Some((PhoneForm::Header(at), f));
            }
        }
    }

    /// The dialog or form over the page, and what it gives applied at once.
    fn phone_floating(&mut self, ctx: &egui::Context, item: &Item) {
        use crate::phonekit::{self as kit, DialogOut, FormOut};
        if let Some((f, d)) = &mut self.phone.dialog {
            let f = *f;
            let mut out = kit::dialog(
                ctx,
                kit::on_top(ctx, egui::Id::unique(("phone-properties-dialog", self.id))),
                d,
            );
            if out == DialogOut::Open && kit::back_pressed(ctx) {
                out = DialogOut::Cancelled;
            }
            match out {
                DialogOut::Open | DialogOut::Confirmed => {}
                DialogOut::Cancelled => self.phone.dialog = None,
                DialogOut::Chose(k) => {
                    // The proxy: its address asked for when it is one of its own.
                    self.phone.dialog = None;
                    if k == 2 {
                        self.phone_tap(ctx, PhoneTap::Edit(PhoneField::ProxyAddress), item);
                    } else {
                        match self.request_with(|e| e.proxy = k) {
                            Some(None) => self.phone.applied = Some(self.changes(item)),
                            Some(Some(why)) => tracing::warn!("a proxy choice refused: {why}"),
                            None => {}
                        }
                    }
                }
                DialogOut::Text(s) => {
                    let error = match f {
                        PhoneField::Address => {
                            let ok =
                                url::Url::parse(s.trim()).is_ok_and(|u| mdm_engine::supported(&u));
                            if ok {
                                self.address = s.trim().to_owned();
                                None
                            } else {
                                Some(
                                    crate::i18n::t(
                                        "The address must be an http(s) or ftp(s) address",
                                    )
                                    .to_owned(),
                                )
                            }
                        }
                        PhoneField::Description => {
                            self.description = s;
                            None
                        }
                        PhoneField::Referer => {
                            self.referer = s;
                            None
                        }
                        PhoneField::Agent => self.request_with(|e| e.agent = s).flatten(),
                        PhoneField::Connections => self
                            .request_with(|e| {
                                e.own_conns = !s.trim().is_empty();
                                if e.own_conns {
                                    e.conns = s.trim().to_owned();
                                }
                            })
                            .flatten(),
                        PhoneField::ProxyAddress => self
                            .request_with(|e| {
                                e.proxy = 2;
                                e.proxy_addr = s.trim().to_owned();
                            })
                            .flatten(),
                        PhoneField::Mirrors => self.request_with(|e| e.mirrors = s).flatten(),
                        PhoneField::Proxy => None,
                    };
                    match error {
                        Some(e) => {
                            if let Some((_, d)) = &mut self.phone.dialog {
                                d.set_error(Some(e));
                            }
                        }
                        None => {
                            self.phone.dialog = None;
                            self.phone.applied = Some(self.changes(item));
                        }
                    }
                }
            }
        }
        if let Some((f, form)) = &mut self.phone.form {
            let f = *f;
            let out = kit::form_sheet(
                ctx,
                kit::on_top(ctx, egui::Id::unique(("phone-properties-form", self.id))),
                form,
            );
            match (f, out) {
                (_, FormOut::Open) => {}
                (_, FormOut::Cancelled) => self.phone.form = None,
                (PhoneForm::Login, FormOut::Done(v)) => {
                    self.login = v.first().cloned().unwrap_or_default();
                    self.password = v.get(1).cloned().unwrap_or_default();
                    self.phone.form = None;
                    self.phone.applied = Some(self.changes(item));
                }
                (PhoneForm::Login, FormOut::Delete) => {
                    self.login.clear();
                    self.password.clear();
                    self.phone.form = None;
                    self.phone.applied = Some(self.changes(item));
                }
                (PhoneForm::Header(at), out) => {
                    let mut headers = self
                        .request
                        .as_ref()
                        .and_then(|(e, _)| mdm_ipc::siterules::parse_headers(&e.headers).ok())
                        .unwrap_or_default();
                    match out {
                        FormOut::Done(v) => {
                            let h = (
                                v.first().map(|s| s.trim().to_owned()).unwrap_or_default(),
                                v.get(1).map(|s| s.trim().to_owned()).unwrap_or_default(),
                            );
                            match at {
                                Some(k) if k < headers.len() => headers[k] = h,
                                _ => headers.push(h),
                            }
                        }
                        _ => {
                            if let Some(k) = at.filter(|k| *k < headers.len()) {
                                headers.remove(k);
                            }
                        }
                    }
                    let text = mdm_ipc::siterules::headers_text(&headers);
                    match self.request_with(|e| e.headers = text).flatten() {
                        Some(why) => {
                            if let Some((_, form)) = &mut self.phone.form {
                                form.set_error(0, why);
                            }
                        }
                        None => {
                            self.phone.form = None;
                            self.phone.applied = Some(self.changes(item));
                        }
                    }
                }
            }
        }
    }

    /// Connection settings changed by `change`: taken when they read well (the download's own
    /// settings then follow), else why not (they stay as they were). None without the page.
    fn request_with(
        &mut self,
        change: impl FnOnce(&mut crate::requestedit::RequestEdit),
    ) -> Option<Option<String>> {
        let (edit, limit) = self.request.as_mut()?;
        let mut next = edit.clone();
        change(&mut next);
        Some(match next.read(*limit) {
            Ok(e) => {
                *edit = next;
                self.own = crate::model::OwnRequest {
                    user_agent: e.user_agent,
                    headers: e.headers,
                    proxy: e.proxy,
                    connections: e.connections,
                    mirrors: e.mirrors,
                };
                None
            }
            Err(why) => Some(why),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(url: &str) -> Item {
        let mut item = Item::new(
            1,
            url::Url::parse(url).unwrap(),
            PathBuf::from("file.iso"),
            crate::model::Category::Programs,
        );
        item.status = Status::Stopped;
        item
    }

    fn torrent_spec() -> crate::torrents::TorrentSpec {
        crate::torrents::TorrentSpec {
            ownership: None,
            hash: "0123456789abcdef0123456789abcdef01234567".into(),
            files: None,
            folder: PathBuf::from("f"),
            create_subfolder: true,
            uploaded: 0,
            seeded_secs: 0,
            peers: 0,
            up_speed: 0.0,
            upload_limit: None,
            in_order: false,
            ends_first: false,
            public_list: 0,
            share: None,
            idle_secs: 0,
            other_seeds: 0,
            priorities: Vec::new(),
        }
    }

    /// #904: a torrent's address is its magnet link (or .torrent), shown read only; OK closes
    /// the window instead of asking for an http(s) or ftp(s) address it can't be given.
    #[test]
    fn a_torrents_properties_close_with_ok() {
        let mut torrent = item("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
        torrent.torrent = Some(torrent_spec());
        let props = Properties::new(&torrent, crate::debrid::Route::default());
        assert!(!props.address_editable(&torrent));
        assert!(props.address_ok(&torrent));
    }

    /// A file's address that isn't finished stays editable, and a bad one still holds OK back.
    #[test]
    fn a_files_address_is_still_checked() {
        let file = item("https://example.com/file.iso");
        let mut props = Properties::new(&file, crate::debrid::Route::default());
        assert!(props.address_editable(&file));
        assert!(props.address_ok(&file));
        "not an address".clone_into(&mut props.address);
        assert!(!props.address_ok(&file));
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
            .clone_into(&mut props.address);
        assert!(!props.address_ok(&file));
        "ftp://example.com/file.iso".clone_into(&mut props.address);
        assert!(props.address_ok(&file));
        let mut done = item("https://example.com/file.iso");
        done.status = Status::Complete;
        assert!(!props.address_editable(&done));
    }

    /// Set in the program [`no_button_covers_the_last_lines_in_any_language`] starts.
    const CHILD: &str = "MDM_TEST_PROPERTIES_LANGUAGES";

    /// #3691: the lines at the window's foot (Last try, Result, Time taken, Average speed) are
    /// clear of Files..., Open and OK in every language, inside the window, and whole in a
    /// torrent's; every button's label is whole. The window itself is drawn, in a program of its
    /// own: the interface language is the whole program's, and other tests read English.
    #[test]
    fn no_button_covers_the_last_lines_in_any_language() {
        if std::env::var_os(CHILD).is_some() {
            return feet_in_every_language();
        }
        let data = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "properties::tests::no_button_covers_the_last_lines_in_any_language",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .env("MDM_DATA_DIR", data.path())
            .output()
            .unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        println!("{said}");
        assert!(out.status.success(), "{said}");
        assert!(said.contains("1 passed"), "the child ran no test: {said}");
    }

    /// The window's foot as drawn: each button's label and rect, each text's string and the rect
    /// it shows in, on screen.
    struct Foot {
        buttons: Vec<(String, egui::Rect)>,
        texts: Vec<(String, egui::Rect)>,
        window: egui::Rect,
    }

    fn foot(ctx: &egui::Context, item: &Item) -> Foot {
        let size = window_size(ctx, item);
        let window = egui::Rect::from_min_size(Pos2::ZERO, size.into());
        let mut props = Properties::new(item, crate::debrid::Route::default());
        let input = || egui::RawInput {
            screen_rect: Some(window),
            ..Default::default()
        };
        let mut draw = || {
            let mut out = ctx.run_ui(input(), |ui| {
                let _surface = winui::Surface::enter(0.0, size[0]);
                let _ = props.body(ui, Pos2::ZERO, &mut ShellIcons, item);
            });
            out.textures_delta.clear();
            out
        };
        draw();
        let out = draw();
        // Below the last etched line, where the login is over.
        let below = 380.0;
        let nodes = out.platform_output.accesskit_update.expect("on").nodes;
        let buttons = nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::Button)
            .filter_map(|(_, n)| {
                let b = n.bounds()?;
                let rc = egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                );
                (rc.top() > below).then(|| (n.label().unwrap_or_default().to_owned(), rc))
            })
            .collect();
        let texts = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                // A line shown cut keeps its whole text under it, unseen.
                egui::Shape::Text(t)
                    if !t.galley.job.sections.is_empty()
                        && t.galley
                            .job
                            .sections
                            .iter()
                            .all(|s| s.format.color == egui::Color32::TRANSPARENT) =>
                {
                    None
                }
                egui::Shape::Text(t) => {
                    let rc = t.galley.rect.translate(t.pos.to_vec2());
                    (rc.top() > below)
                        .then(|| (t.galley.text().to_owned(), rc.intersect(c.clip_rect)))
                }
                _ => None,
            })
            .collect();
        Foot {
            buttons,
            texts,
            window,
        }
    }

    fn feet_in_every_language() {
        let plain = |s: &str| -> String {
            s.chars()
                .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{2066}'..='\u{2069}'))
                .collect()
        };
        let stopped = |torrent: bool| {
            let mut i = item("https://example.com/file.iso");
            i.torrent = torrent.then(torrent_spec);
            i.last_try = Some("Dec 28 20:48:08 2026".into());
            i.size = Some(4_713_264_967);
            i.downloaded = 134_328_051;
            i
        };
        let done = |torrent: bool| {
            let mut i = stopped(torrent);
            i.status = Status::Complete;
            i.downloaded = 4_713_264_967;
            // The longest a time gets: hours, minutes and seconds.
            i.active_ms = Some(45_296_000);
            i
        };
        let mut wrong = Vec::new();
        println!("language\tkind\twidest line\tits end\tfirst button\tlines and buttons");
        for (_, code, _) in crate::i18n::languages() {
            crate::i18n::set_lang(Some(code));
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::theme::font_definitions(code, false));
            ctx.enable_accesskit();
            for (kind, it) in [
                ("torrent, stopped", stopped(true)),
                ("torrent, finished", done(true)),
                ("file, stopped", stopped(false)),
                ("file, finished", done(false)),
            ] {
                let foot = foot(&ctx, &it);
                let torrent = it.torrent.is_some();
                // Checked whole in a torrent's; a file's window keeps its widths.
                let labels: Vec<&str> = if torrent {
                    vec!["Files...", "Open", "OK"]
                } else {
                    vec!["Open", "OK"]
                };
                assert_eq!(foot.buttons.len(), labels.len(), "{code} {kind}");
                // A button's own label is inside its sides, and in the middle of its height (a
                // script's line can be taller than the button).
                let (on, lines): (Vec<_>, Vec<_>) = foot.texts.iter().partition(|(_, rc)| {
                    foot.buttons.iter().any(|(_, b)| {
                        b.contains(rc.center()) && b.left() <= rc.left() && rc.right() <= b.right()
                    })
                });
                assert_eq!(lines.len(), 2, "{code} {kind}: {:?}", foot.texts);
                for label in labels {
                    let whole = crate::i18n::t(label).replace('&', "");
                    if torrent && !on.iter().any(|(t, _)| *t == whole) {
                        wrong.push(format!("{code} {kind}: {label} is cut: {on:?}"));
                    }
                }
                for (text, rc) in &lines {
                    for (b, at) in &foot.buttons {
                        let over = rc.intersect(*at);
                        if over.is_positive() {
                            wrong.push(format!(
                                "{code} {kind}: {b:?} covers {:.0} px of {text:?}",
                                over.width()
                            ));
                        }
                    }
                    if !foot.window.contains_rect(*rc) {
                        wrong.push(format!("{code} {kind}: {text:?} leaves the window: {rc:?}"));
                    }
                }
                if torrent {
                    let whole = if it.status == Status::Complete {
                        [
                            crate::i18n::fmt(
                                crate::i18n::t("Time taken  {duration}"),
                                &[("duration", &it.time_taken().unwrap())],
                            ),
                            crate::i18n::fmt(
                                crate::i18n::t("Average speed  {rate}"),
                                &[("rate", &crate::model::rate(it.average_rate().unwrap()))],
                            ),
                        ]
                    } else {
                        [
                            crate::i18n::fmt(
                                crate::i18n::t("Last try  {last}"),
                                &[("last", it.last_try.as_deref().unwrap())],
                            ),
                            crate::i18n::fmt(
                                crate::i18n::t("Result: {result}"),
                                &[("result", &it.status_text())],
                            ),
                        ]
                    };
                    for w in whole {
                        if !lines.iter().any(|(t, _)| plain(t) == plain(&w)) {
                            wrong.push(format!("{code} {kind}: {w:?} is cut: {lines:?}"));
                        }
                    }
                }
                let widest = lines
                    .iter()
                    .max_by(|a, b| a.1.width().total_cmp(&b.1.width()))
                    .unwrap();
                let rtl = crate::i18n::rtl();
                let w = foot.window.width();
                let end = |rc: &egui::Rect| if rtl { w - rc.left() } else { rc.right() };
                let start = |rc: &egui::Rect| if rtl { w - rc.right() } else { rc.left() };
                let buttons: Vec<String> = foot
                    .buttons
                    .iter()
                    .map(|(l, b)| format!("{l} {:.0}+{:.0}", start(b), b.width()))
                    .collect();
                let first = foot
                    .buttons
                    .iter()
                    .map(|(_, b)| start(b))
                    .fold(f32::INFINITY, f32::min);
                println!(
                    "{code}\t{kind}\t{:.0}\t{:.0}\t{first:.0}\t{} | {}",
                    widest.1.width(),
                    end(&widest.1),
                    widest.0,
                    buttons.join(", ")
                );
            }
        }
        assert!(
            wrong.is_empty(),
            "{} wrong:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }
}
