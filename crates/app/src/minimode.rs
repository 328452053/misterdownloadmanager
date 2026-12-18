//! Mini mode (#2689): a small window of the running downloads that stays up while the main
//! window is hidden in the notification area. Opened from the tray icon's menu and from View →
//! Mini mode; it doesn't replace the main window, which its button (and its menu) opens.
//!
//! Each row is the tray icon's panel's (traypanel.rs, #1365: one painter for both, and the
//! list's bar and speed): the file's name, its bar, how far it is (its share, how much of how
//! much, its speed and time left), Pause or Resume, and Cancel. Where the tray icon's panel is a
//! flyout that shows on a click and goes with the focus, mini mode is a window that stays: moved
//! by its head, resized by its corner, where it was left at the next start (its place and size,
//! and whether it was open), on top of other windows unless its menu's "Stay on top" is
//! unticked. Its × (or its menu's Close mini mode) closes it; MDM stays where it was, in the
//! notification area when the main window is hidden there.
//!
//! A borderless window of ours, as the drop target and the tray icon's panel are
//! ([`crate::chrome::floating_frame`], [`crate::chrome::style_popup`]). Linux on Wayland's own
//! windows: the compositor places windows, so the place it was left at is not given back there
//! (its size is); everything else works the same.

use egui::{CursorIcon, Pos2, Rect, Sense, Vec2, ViewportCommand, ViewportId, pos2, vec2};

use crate::chrome::{MenuEntry, MenuKind, PopupResult};
use crate::model::Item;
use crate::traypanel::{self, FOOT, HEAD, NOTE, ROW, Spot};
use crate::winui::{self, r};

/// The smallest it is made: a row, the line under it and its button.
pub const MIN: Vec2 = vec2(300.0, HEAD + ROW + NOTE + FOOT);
/// Its size the first time: the tray icon's panel's width, three rows.
pub const FIRST: Vec2 = vec2(traypanel::W, HEAD + 3.0 * ROW + FOOT);
/// The corner a drag resizes it by.
const GRIP: f32 = 14.0;

/// Its window's title: the name screen readers and the window list know it by, and its head's.
pub fn title() -> &'static str {
    // i18n: mini mode (#2689): a small window of the running downloads, its title (also the View menu's and the tray menu's item)
    crate::i18n::t("Mini mode")
}

/// Its viewport.
fn viewport() -> ViewportId {
    ViewportId::from_hash_of("mini-mode")
}

/// Bring its window to the front (the tray icon's menu's Mini mode while it is open: behind
/// other windows with "Stay on top" unticked).
pub fn bring_forward(ctx: &egui::Context) {
    crate::dialogs::focus(ctx, viewport());
}

/// What its menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuCmd {
    Open,
    OnTop,
    Close,
}

/// What mini mode asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// What a row or its button asked, as the tray icon's panel asks it (Pause, Resume, Cancel,
    /// open the main window, close).
    Panel(traypanel::Event),
    /// Its menu's "Stay on top", ticked or not.
    OnTop(bool),
    /// Moved or resized: its place and size now (screen, points), to keep.
    Placed(Rect),
}

/// Mini mode while it shows.
pub struct Mini {
    /// Where it is and how big (screen, points).
    rect: Rect,
    on_top: bool,
    /// Downloads paused from it: still listed, with Resume, as the tray icon's panel keeps them.
    paused: Vec<u64>,
    /// Its menu, open at this point of its window.
    menu_at: Option<Pos2>,
    /// A drag on its corner: its size and the pointer (screen) when it started.
    resizing: Option<(Vec2, Pos2)>,
}

/// Where it opens: `saved` (screen, points), kept inside the work area of the screen it is on
/// when that is known (`area`: a screen taken away since leaves it out of reach otherwise), at
/// least [`MIN`]; with nothing saved, `first`.
pub fn opening_rect(saved: Option<[i32; 4]>, first: Rect, area: Option<Rect>) -> Rect {
    let rect = saved.map_or(first, |[x, y, w, h]| {
        Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32).max(MIN))
    });
    match area {
        Some(a) => {
            let size = rect.size().min(a.size()).max(MIN);
            Rect::from_min_size(crate::scale::keep_inside(rect.min, size, a), size)
        }
        None => rect,
    }
}

/// Its place and size as the settings keep them (whole points).
pub fn saved(rect: Rect) -> [i32; 4] {
    [
        rect.min.x.round() as i32,
        rect.min.y.round() as i32,
        rect.width().round() as i32,
        rect.height().round() as i32,
    ]
}

/// The size a corner drag gives: `start` grown by how far the pointer went, at least [`MIN`].
pub fn dragged_size(start: Vec2, from: Pos2, to: Pos2) -> Vec2 {
    (start + (to - from)).round().max(MIN)
}

impl Mini {
    pub fn new(rect: Rect, on_top: bool) -> Mini {
        Mini {
            rect,
            on_top,
            paused: Vec::new(),
            menu_at: None,
            resizing: None,
        }
    }

    /// Whether its window is on the screen (as `traypanel::Panel::up`): until then the main
    /// window's pass is asked for, which a hidden main window runs only when asked.
    pub fn up(&self, ctx: &egui::Context) -> bool {
        ctx.input(|i| {
            i.raw
                .viewports
                .get(&viewport())
                .and_then(|v| v.visible())
                .unwrap_or(false)
        })
    }

    /// Paused from it: kept in its list, with Resume.
    pub fn paused(&mut self, id: u64) {
        if !self.paused.contains(&id) {
            self.paused.push(id);
        }
    }

    /// Resumed or cancelled: listed again only while it runs.
    pub fn forget(&mut self, id: u64) {
        self.paused.retain(|p| *p != id);
    }

    /// What it lists: the tray icon's panel's rows (`traypanel::followed`).
    pub fn rows(&self, items: &[Item]) -> Vec<traypanel::Row> {
        traypanel::followed(items, &self.paused)
    }

    /// The interface size changed (`ratio`: the old zoom over the new): kept where it is on the
    /// screen, its place being in points, as the drop target is.
    pub fn rescale(&mut self, ratio: f32) {
        self.rect = Rect::from_min_size(
            (self.rect.min.to_vec2() * ratio).round().to_pos2(),
            self.rect.size(),
        );
    }

    /// Its menu opened as a right-click opens it (the off-screen checks: `/show mini-mode:menu`).
    pub fn open_menu(&mut self) {
        self.menu_at = Some(pos2(self.rect.width() - 60.0, HEAD - 4.0));
    }

    /// Show it; what was asked in it this frame.
    pub fn show(&mut self, ctx: &egui::Context, items: &[Item]) -> Vec<Event> {
        let rows = self.rows(items);
        let name = title();
        let level = if self.on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        // The drop target's and the tray icon's panel's window (chrome::popup_viewport), on top
        // only while "Stay on top" is ticked.
        let builder = crate::chrome::borderless(crate::window_builder())
            .with_title(crate::i18n::os_text(name))
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_window_level(level)
            .with_position(self.rect.min)
            .with_inner_size(self.rect.size())
            // Hidden until styled, then shown (chrome::show_popup).
            .with_visible(!cfg!(windows));
        let vid = viewport();
        let mut events = Vec::new();
        let mut styled = false;
        let mut menu = None;
        let size = self.rect.size();
        ctx.show_viewport_immediate(vid, builder, |ui, _| {
            styled = crate::chrome::style_popup(name, crate::chrome::PopupLook::Floating);
            crate::dialogs::keyboard_to_click(ui.ctx());
            let o = ui.max_rect().min;
            let w = size.x;
            let _surface = winui::Surface::enter(o.x, o.x + w);
            let p = ui.painter().clone();
            crate::chrome::floating_frame(&p, Rect::from_min_size(o, size), false);
            // Its head: moved by a drag on it; a right-click anywhere opens its menu.
            // Up to its two buttons, on the reading side (mirrored right to left, as they are).
            let head = r(o, 0.0, 0.0, w - 8.0 - 2.0 * 26.0, HEAD);
            let resp = ui.interact(head, ui.scope_id().with("mini-head"), winui::pointer_drag());
            if resp.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
            winui::text_font(
                &p,
                winui::tahoma_bold(),
                o.x + 12.0,
                o.y + 20.0,
                name,
                winui::TEXT(),
            );
            let dots = r(o, w - 8.0 - 24.0 - 26.0, 4.0, 24.0, 24.0);
            // i18n: mini mode (#2689): the tip of the button with three dots that opens its menu
            // Under its button, from its leading edge (a menu's top-right in right to left).
            let under = if winui::rtl() {
                dots.right_bottom()
            } else {
                dots.left_bottom()
            } - o.to_vec2();
            if winui::menu_dots_button(ui, dots, "mini-mode-menu-button", "Menu").clicked() {
                menu = Some(under);
            }
            let close = r(o, w - 8.0 - 24.0, 4.0, 24.0, 24.0);
            if winui::close_button(ui, close, "mini-mode-close", "Close").clicked() {
                events.push(Event::Panel(traypanel::Event::Close));
            }
            winui::etched_h(&p, o.x + 8.0, o.y + HEAD - 2.0, w - 16.0);
            let at = Spot {
                o,
                w,
                salt: "mini-mode",
            };
            let most = traypanel::rows_in(size.y - HEAD - FOOT, rows.len());
            let mut asked = Vec::new();
            traypanel::draw_rows(ui, &p, &at, HEAD, &rows, most, &mut asked);
            traypanel::draw_open(ui, &p, &at, size.y - FOOT, &mut asked);
            events.extend(asked.into_iter().map(Event::Panel));
            // Its corner, at the bottom right on the screen in either direction.
            let grip = Rect::from_min_size(o + size - vec2(GRIP, GRIP), vec2(GRIP, GRIP));
            let g = ui.interact(grip, ui.scope_id().with("mini-grip"), Sense::drag());
            let pointer = ui.ctx().input(|i| {
                i.pointer
                    .interact_pos()
                    .zip(i.viewport().inner_rect)
                    .map(|(at, win)| win.min + (at - o))
            });
            if g.drag_started() {
                self.resizing = pointer.map(|at| (size, at));
            }
            if g.dragged()
                && let (Some((start, from)), Some(to)) = (self.resizing, pointer)
            {
                let new = dragged_size(start, from, to);
                if new != self.rect.size() {
                    self.rect = Rect::from_min_size(self.rect.min, new);
                    events.push(Event::Placed(self.rect));
                }
            }
            if g.drag_stopped() {
                self.resizing = None;
            }
            if g.hovered() || g.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeSouthEast);
            }
            for k in 0..3 {
                let d = 4.0 + 3.0 * k as f32;
                let corner = o + size - vec2(3.0, 3.0);
                p.line_segment(
                    [corner - vec2(d, 0.0), corner - vec2(0.0, d)],
                    egui::Stroke::new(1.0, winui::MUTED()),
                );
            }
            if ui.input(|i| i.pointer.secondary_clicked())
                && let Some(at) = ui.input(|i| i.pointer.interact_pos())
            {
                menu = Some(at - o.to_vec2());
            }
            if ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10)
                    || i.consume_key(egui::Modifiers::NONE, egui::Key::Menu)
            }) {
                menu = Some(under);
            }
            if menu.is_some() {
                self.menu_at = menu;
            }
            if let Some(at) = self.menu_at {
                match self.menu(ui.ctx(), o + at.to_vec2()) {
                    PopupResult::Open | PopupResult::Neighbor(_) => {}
                    PopupResult::Chosen(cmd) => {
                        self.menu_at = None;
                        match cmd {
                            MenuCmd::Open => events.push(Event::Panel(traypanel::Event::OpenMain)),
                            MenuCmd::OnTop => {
                                self.on_top = !self.on_top;
                                events.push(Event::OnTop(self.on_top));
                            }
                            MenuCmd::Close => events.push(Event::Panel(traypanel::Event::Close)),
                        }
                    }
                    PopupResult::Dismissed => self.menu_at = None,
                }
            }
            // The system asked it to close (Alt+F4, macOS Cmd+W, a test closing its windows).
            if crate::dialogs::close_requested(ui) {
                events.push(Event::Panel(traypanel::Event::Close));
            }
            // Moved by its head (or by the window manager): its place kept.
            if self.resizing.is_none()
                && let Some(now) = ui.ctx().input(|i| i.viewport().outer_rect)
                && (now.min - self.rect.min).length() > 0.5
            {
                self.rect = Rect::from_min_size(now.min, self.rect.size());
                events.push(Event::Placed(self.rect));
            }
        });
        if styled {
            crate::chrome::show_popup(ctx, vid);
        }
        // Its figures move: drawn again on the tray icon's panel's beat while it shows.
        ctx.request_repaint_after(traypanel::BEAT);
        events
    }

    /// Its menu at `at` (its window's points): open the main window, Stay on top, Close mini mode.
    fn menu(&self, ctx: &egui::Context, at: Pos2) -> PopupResult<MenuCmd> {
        let entries = [
            MenuEntry::Item(
                crate::i18n::mark("Open Mister Download Manager"),
                MenuCmd::Open,
                true,
                false,
            ),
            // i18n: mini mode's menu (#2689): a check item; its window stays over other windows
            MenuEntry::Item("Stay on &top", MenuCmd::OnTop, true, self.on_top),
            MenuEntry::Sep,
            // i18n: mini mode's menu (#2689): closes the small window of downloads (MDM keeps running)
            MenuEntry::Item("&Close mini mode", MenuCmd::Close, true, false),
        ];
        crate::chrome::popup(
            ctx,
            MenuKind::Context,
            "mini-mode-menu",
            at,
            &entries,
            &|_| None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;

    fn item(id: u64, status: Status) -> Item {
        let mut i = Item::new(
            id,
            "https://x.example/big.iso".parse().unwrap(),
            std::path::PathBuf::from("dl").join(format!("file{id}.iso")),
            crate::model::Category::General,
        );
        (i.size, i.downloaded, i.status) = (Some(4 * 1024 * 1024), 1024 * 1024, status);
        i
    }

    /// Its rows follow the list's running downloads, in the list's order; one paused from it
    /// stays, with Resume, until resumed, cancelled or finished; the others go when they stop.
    /// (Running here: Downloading; in the app, a download with a job, `traypanel::followed`.)
    #[test]
    fn its_rows_follow_the_running_downloads() {
        let mut mini = Mini::new(Rect::from_min_size(Pos2::ZERO, FIRST), true);
        let mut items = vec![
            item(1, Status::Downloading),
            item(2, Status::Stopped),
            item(3, Status::Downloading),
            item(4, Status::Complete),
        ];
        let ids = |m: &Mini, items: &[Item]| -> Vec<u64> {
            traypanel::followed_by(items, &m.paused, |i| i.status == Status::Downloading)
                .iter()
                .map(|r| r.id)
                .collect()
        };
        assert_eq!(ids(&mini, &items), [1, 3]);
        // 3 paused from it: still listed, where it was.
        mini.paused(3);
        items[2].status = Status::Stopped;
        assert_eq!(ids(&mini, &items), [1, 3]);
        // 1 stopped elsewhere (the main window, a queue): gone from it.
        items[0].status = Status::Stopped;
        assert_eq!(ids(&mini, &items), [3]);
        // 3 resumed from it, then finished: listed while it ran, not once complete.
        mini.forget(3);
        assert!(ids(&mini, &items).is_empty());
        items[1].status = Status::Downloading;
        assert_eq!(ids(&mini, &items), [2]);
        mini.paused(2);
        items[1].status = Status::Complete;
        assert!(ids(&mini, &items).is_empty(), "a finished one isn't listed");
        // With no job running in a test, the app's own rows list none of them.
        assert!(mini.rows(&items).is_empty());
        // Each row says its share, how much of how much (the list's numbers, one row painter).
        let row = &traypanel::followed_by(&items, &[], |_| true)[0];
        assert_eq!(row.fraction, Some(0.25));
        assert_eq!(row.line, "25% · 1.000 MB of 4.000 MB");
    }

    /// Its place and size are kept as whole points and given back as they were; a place off
    /// every screen now is brought inside the work area, and a size under the least grows to it.
    #[test]
    fn its_place_and_size_are_kept_and_given_back() {
        let first = Rect::from_min_size(pos2(100.0, 100.0), FIRST);
        assert_eq!(opening_rect(None, first, None), first, "nothing saved");
        let left = Rect::from_min_size(pos2(1234.4, 56.6), vec2(420.2, 300.0));
        let kept = saved(left);
        assert_eq!(kept, [1234, 57, 420, 300]);
        let back = opening_rect(Some(kept), first, None);
        assert_eq!(
            back,
            Rect::from_min_size(pos2(1234.0, 57.0), vec2(420.0, 300.0))
        );
        // A screen at the left of the first one (negative) is a place like any other.
        let far = opening_rect(Some([-1800, 200, 400, 300]), first, None);
        assert_eq!(far.min, pos2(-1800.0, 200.0));
        // Its screen gone: inside the work area left.
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        let moved = opening_rect(Some([3000, 900, 400, 300]), first, Some(area));
        assert_eq!(
            moved,
            Rect::from_min_size(pos2(1520.0, 740.0), vec2(400.0, 300.0))
        );
        // Too small (a settings file edited by hand): the least.
        assert_eq!(opening_rect(Some([10, 10, 5, 5]), first, None).size(), MIN);
        // A corner drag: grown by the pointer's way, never under the least.
        let size = dragged_size(FIRST, pos2(500.0, 500.0), pos2(540.5, 480.0));
        assert_eq!(size, vec2(FIRST.x + 41.0, FIRST.y - 20.0));
        assert_eq!(dragged_size(FIRST, pos2(500.0, 500.0), pos2(0.0, 0.0)), MIN);
    }

    /// Mini mode's rows are the tray icon's panel's, drawn by its painters (one place for the
    /// list's bar and speed): this file draws no bar, formats no speed and builds no row itself.
    #[test]
    fn its_rows_use_the_shared_painters() {
        let src = include_str!("minimode.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for shared in [
            "traypanel::draw_rows(",
            "traypanel::draw_open(",
            "traypanel::followed(",
        ] {
            assert!(
                code.contains(shared),
                "mini mode draws its rows with {shared}"
            );
        }
        for own in ["winui::meter", "model::rate", "time_left(", "fraction()"] {
            assert!(
                !code.contains(own),
                "mini mode paints {own} itself: use traypanel's rows"
            );
        }
        // And the panel's rows draw the list's bar and format its speed with the shared ones.
        let panel = include_str!("traypanel.rs");
        assert!(panel.contains("winui::meter(p, bar"));
        assert!(panel.contains("model::rate(item.rate())"));
    }
}
