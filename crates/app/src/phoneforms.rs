//! A download's sheets on the phone that the desktop asks of its own dialogs: Move/Rename (a
//! name and a folder; Android's picker gives only a folder, so the name is typed here).

use super::*;
use crate::app::phone::Ico;
use crate::phonekit::{self as kit, Keyboard, Row, Style, Trailing};

/// Move/Rename on a phone: the downloads it moves, the name typed (one download), the folder.
pub(crate) struct MoveSheet {
    ids: Vec<u64>,
    name: Option<String>,
    dir: PathBuf,
    error: Option<String>,
    /// Move was tapped: whether another file has the name there, looked at beside the window.
    /// The sheet stays until it is known.
    look: Option<(Places, Look)>,
}

/// Where the file is and where it goes.
type Places = (PathBuf, PathBuf);
type Look = crate::launch::Asked<Places, bool>;

/// Whether another file is at the new place. The files being deleted there go first.
fn name_taken((from, to): &Places) -> bool {
    if let Some(dir) = to.parent() {
        mdm_engine::naming::wait_cleared(dir);
    }
    crate::mover::would_replace(from, to)
}

impl MoveSheet {
    pub(crate) fn new(ids: Vec<u64>, name: Option<String>, dir: PathBuf) -> Self {
        MoveSheet {
            ids,
            name,
            dir,
            error: None,
            look: None,
        }
    }
}

/// A file name typed on a phone (Move/Rename, Add a link's Rename): one a folder can hold, or
/// why not.
pub(crate) fn name_ok(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.contains(['/', '\\', '\0']) {
        // i18n: Move/Rename on a phone: a file name typed with a slash in it
        return Err(crate::i18n::t("A file name can't hold / or \\").to_owned());
    }
    // Nothing, dots only, or a control character: no name a folder can hold.
    if !mdm_engine::folder::plain_name(name) {
        // i18n: Move/Rename on a phone: the file name field is empty
        return Err(crate::i18n::t("Type the file's name").to_owned());
    }
    Ok(name.to_owned())
}

impl App {
    /// The phone's Move/Rename sheet while it is open: the name (one download) full width, the
    /// folder as a row that opens Android's folder picker, and Move at its bottom. Back, or a
    /// tap above it, closes it. A name another file has there is said under the name: nothing
    /// here asks about replacing a file, so none is ever replaced.
    pub(super) fn phone_move_sheet(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.phone_move.take() else {
            return;
        };
        crate::crash::window("phone-move");
        if let Some(dir) = winui::picked(ctx, "phone-move-folder") {
            m.dir = dir;
            m.error = None;
            m.look = None;
        }
        let id = egui::Id::unique("phone-move");
        let mut submitted = false;
        let mut pick = false;
        let (_, go, closed) = kit::sheet_with_footer(
            ctx,
            id,
            Some(crate::i18n::t("Move/Rename")),
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if let Some(name) = &mut m.name {
                    let out = kit::field(
                        ui,
                        id.with("name"),
                        // i18n: Move/Rename on a phone: the label over the file's new name
                        crate::i18n::t("File name"),
                        name,
                        Keyboard::Text,
                        false,
                        "",
                        m.error.as_deref(),
                    );
                    if out.changed {
                        m.error = None;
                        m.look = None;
                    }
                    submitted = out.submitted;
                }
                let dir = crate::i18n::ltr(&m.dir.display().to_string());
                // i18n: Move/Rename on a phone: the row of the folder the file goes to (a tap picks another)
                let r = Row::new(crate::i18n::t("Folder"))
                    .summary(&dir)
                    .icon(Ico::Folder)
                    .trailing(Trailing::Chevron);
                if kit::row(ui, id.with("folder"), &r).clicked() {
                    pick = true;
                }
            },
            16.0 + 48.0 + 16.0,
            |ui, foot| {
                let b = egui::Rect::from_min_size(
                    pos2(foot.min.x + kit::dp::MARGIN, foot.min.y + 16.0),
                    egui::vec2(foot.width() - 2.0 * kit::dp::MARGIN, 48.0),
                );
                // i18n: verb: move the file to another folder
                kit::button(
                    ui,
                    b,
                    id.with("go"),
                    crate::i18n::t("Move"),
                    Style::Primary,
                    true,
                    false,
                )
                .clicked()
            },
        );
        if closed {
            return;
        }
        if pick {
            let from = m.dir.clone();
            let title = crate::i18n::t("Move/Rename").to_owned();
            winui::start_pick(ctx, "phone-move-folder", move || {
                crate::winui::file_dialog(&title)
                    .set_directory(from)
                    .pick_folder()
            });
        }
        if go || submitted {
            match &m.name {
                Some(name) => match name_ok(name) {
                    Ok(name) => {
                        kit::haptic();
                        let from = (m.ids.first())
                            .and_then(|id| self.items.iter().find(|i| i.id == *id))
                            .map(|i| i.dest.clone());
                        // Gone from the list meanwhile: nothing to move.
                        let Some(from) = from else { return };
                        m.look = Some(((from, m.dir.join(name)), Look::default()));
                    }
                    Err(why) => m.error = Some(why),
                },
                None => {
                    kit::haptic();
                    let ids = std::mem::take(&mut m.ids);
                    self.move_many_to(ids, m.dir.clone());
                    return;
                }
            }
        }
        if let Some((places, look)) = &m.look {
            let never = std::time::Duration::MAX;
            let at_once = std::time::Duration::ZERO;
            match look.get(places, never, at_once, Some(ctx), name_taken) {
                None => {}
                Some(false) => {
                    if let Some(&id) = m.ids.first() {
                        self.start_move(id, places.1.clone());
                        self.dirty = true;
                    }
                    return;
                }
                Some(true) => {
                    m.look = None;
                    let taken = crate::i18n::t("A file with this name is already in this folder.");
                    m.error = Some(taken.to_owned());
                    ctx.request_repaint();
                }
            }
        }
        self.phone_move = Some(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_is_one_a_folder_can_hold() {
        assert_eq!(name_ok("  a b.zip ").unwrap(), "a b.zip");
        assert!(name_ok("").is_err());
        assert!(name_ok("..").is_err());
        assert!(name_ok("a/b.zip").is_err());
        assert!(name_ok("a\\b.zip").is_err());
        assert!(name_ok("...").is_err());
        assert!(name_ok("a\u{7}b.zip").is_err());
    }

    /// What the sheet asks the disk before it moves anything: another file has the name.
    #[test]
    fn a_name_another_file_has_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::write(at("a.bin"), b"a").unwrap();
        std::fs::write(at("b.bin"), b"b").unwrap();
        assert!(name_taken(&(at("a.bin"), at("b.bin"))));
        assert!(!name_taken(&(at("a.bin"), at("c.bin"))));
        assert!(!name_taken(&(at("a.bin"), at("a.bin"))));
    }
}
