//! Helpers on a phone (the full edition; a child of helpers.rs, whose state it draws), built
//! from phonekit's parts: a row for each helper (yt-dlp, ffmpeg, gallery-dl, Node.js) with its
//! version and how its updates stand; a tap offers what can be done with it (Install, Update,
//! Go back to the version before). Check for updates checks them all. A phone has no program
//! of the person's to choose (the desktop's "Choose..."): MDM's own copies only. The Play
//! edition has no Helpers (its helpers come built into the app, `mdm_tools::freeze_helpers`).

use super::*;
use crate::app::phone::Ico;
use crate::phonekit::{self as kit, Dialog, DialogOut, Row, Trailing, Type};

/// The helpers the phone's page lists, in order: yt-dlp, ffmpeg, gallery-dl, and Node.js only
/// where MDM has a Node.js to install (`node`: `mdm_tools::jsruntime::available`). Android has
/// none (nodejs.org builds no Android program, and Android runs no program an app downloads):
/// yt-dlp runs its JavaScript with the QuickJS the APK carries. Listed there, its Install could
/// only fail (#3359).
pub(super) fn phone_rows(node: bool) -> Vec<Tool> {
    Tool::ALL
        .into_iter()
        .filter(|t| *t != Tool::Node || node)
        .collect()
}

/// What a row's dialog offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Install,
    Update,
    GoBack,
}

#[derive(Default)]
pub(super) struct PhoneUi {
    /// A row's dialog: its helper, what each choice does, the dialog.
    dialog: Option<(Tool, Vec<Act>, Dialog)>,
}

impl Programs {
    pub(super) fn phone_page(
        &mut self,
        ctx: &egui::Context,
        rt: &tokio::runtime::Handle,
    ) -> Outcome<()> {
        crate::crash::window("video-helpers");
        let id = egui::Id::unique("helpers-phone-page");
        let busy = self.updating.is_some()
            || self.installing.is_some()
            || self.installing_runtime.is_some()
            || self.any_update_running();
        let modal = self.phone.dialog.is_some();
        let checking = self.updating.is_some();
        let out = kit::page(
            ctx,
            id,
            crate::i18n::t("Helpers"),
            busy,
            modal,
            |ui| self.phone_body(ui, id, busy),
            16.0 + 40.0 + 16.0,
            |ui, foot| {
                let b = egui::Rect::from_min_size(
                    foot.min + egui::vec2(kit::dp::MARGIN, 16.0),
                    egui::vec2(foot.width() - 2.0 * kit::dp::MARGIN, 40.0),
                );
                kit::button(
                    ui,
                    b,
                    id.with("check"),
                    crate::i18n::t("Check for updates"),
                    kit::Style::Tonal,
                    !busy,
                    checking,
                )
                .clicked()
            },
        );
        if out.footer
            && let Some(dir) = self.dir.clone()
        {
            let tools: Vec<Tool> = Tool::ALL
                .into_iter()
                .filter(|t| self.own[*t as usize].current.is_some())
                .collect();
            self.update(tools, dir, rt, ctx);
        }
        self.phone_dialog(ctx, rt);
        if out.back {
            return Outcome::Closed;
        }
        Outcome::Open
    }

    fn phone_body(&mut self, ui: &mut Ui, id: egui::Id, busy: bool) {
        let t = kit::tones();
        if let Some(e) = &self.error {
            kit::paragraph(ui, e, Type::BodyMedium.font(), t.error, 12.0, 4.0);
        }
        let mut tapped = None;
        for tool in phone_rows(mdm_tools::jsruntime::available()) {
            let own = &self.own[tool as usize];
            let found = match tool {
                Tool::YtDlp => self.found[0].as_ref(),
                Tool::Ffmpeg => self.found[1].as_ref(),
                Tool::GalleryDl => self.found[2].as_ref(),
                Tool::Node => own.current.as_ref(),
            };
            let installing = self
                .installing
                .as_ref()
                .is_some_and(|(h, _)| tool_of(*h) == tool)
                || (tool == Tool::Node && self.installing_runtime.is_some());
            let mut summary = match found {
                Some(i) => crate::i18n::ltr(&i.version),
                // i18n: the phone's Helpers: a helper isn't on the phone
                None => crate::i18n::t("Not installed").to_owned(),
            };
            if let Some(s) = self.update_status(tool) {
                summary = format!("{summary} · {s}");
            } else if installing {
                summary = downloading_own(self.dir.as_deref(), tool);
            }
            let row = Row::new(display_name(tool))
                .summary(&summary)
                .icon(match tool {
                    Tool::YtDlp => Ico::Play,
                    Tool::Ffmpeg => Ico::Sliders,
                    Tool::GalleryDl => Ico::File,
                    Tool::Node => Ico::Gear,
                })
                .trailing(if installing {
                    Trailing::Busy
                } else {
                    Trailing::Chevron
                })
                .enabled(!busy);
            if kit::row(ui, id.with(("tool", tool as u8)), &row).clicked() {
                tapped = Some(tool);
            }
        }
        if let Some(tool) = tapped {
            let own = &self.own[tool as usize];
            let mut acts = Vec::new();
            let mut options = Vec::new();
            if own.current.is_none() {
                acts.push(Act::Install);
                options.push(crate::i18n::t(install_label(tool)).to_owned());
            } else {
                acts.push(Act::Update);
                // i18n: the phone's Helpers: look for a newer version of this helper and download it
                options.push(crate::i18n::t("Update now").to_owned());
            }
            if let Some(prev) = &own.previous {
                acts.push(Act::GoBack);
                options.push(crate::i18n::fmt(
                    crate::i18n::t("Go back to {version}"),
                    &[("version", &crate::i18n::ltr(&prev.version))],
                ));
            }
            self.phone.dialog = Some((
                tool,
                acts,
                Dialog::choice(display_name(tool), options, None),
            ));
        }
        kit::paragraph(
            ui,
            // i18n: the phone's Helpers: what the page is about
            crate::i18n::t(
                "MDM downloads its own copies of these programs, checked against their publishers' signatures, and keeps them up to date.",
            ),
            Type::BodyMedium.font(),
            t.on_surface_variant,
            12.0,
            0.0,
        );
    }

    fn phone_dialog(&mut self, ctx: &egui::Context, rt: &tokio::runtime::Handle) {
        let Some((tool, acts, d)) = &mut self.phone.dialog else {
            return;
        };
        let (tool, acts) = (*tool, acts.clone());
        let out = kit::dialog(ctx, egui::Id::unique("helpers-phone-dialog"), d);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.phone.dialog = None;
            return;
        }
        match out {
            DialogOut::Open => {}
            DialogOut::Chose(i) => {
                self.phone.dialog = None;
                let Some(dir) = self.dir.clone() else {
                    return;
                };
                match acts.get(i) {
                    Some(Act::Install) if tool == Tool::Node => self.install_runtime(dir, rt, ctx),
                    Some(Act::Install) => {
                        let h = HELPERS
                            .into_iter()
                            .find(|h| tool_of(*h) == tool)
                            .unwrap_or(Helper::YtDlp);
                        self.install_own(h, dir, rt, ctx);
                    }
                    Some(Act::Update) => self.update(vec![tool], dir, rt, ctx),
                    Some(Act::GoBack) => self.go_back(tool, dir, ctx),
                    None => {}
                }
            }
            _ => self.phone.dialog = None,
        }
    }
}
