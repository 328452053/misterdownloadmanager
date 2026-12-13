//! The screen's menu bar on macOS (#2699): MDM's own menus, as the window's menu bar has them,
//! in the terms of a native menu bar, which `unix::menu_bar` puts on the screen.
//!
//! There is one model, not two: every item here is made from the entries the window's menu bar
//! draws (`App::menu_entries`), with their labels, their translations, their enabled and checked
//! states and their commands, at the moment they are built. The application menu (About,
//! Settings…, Services, Hide, Quit) and an Edit menu for text boxes are added around them, as
//! every Mac app has them; their commands are MDM's own (About, Options, Exit) or the system's
//! (Services, Hide, Hide Others, Show All), and Edit's are the text box's right-click menu's
//! (`winui::menu_bar_edit_entries`).
//!
//! Built on every system, so its tests run everywhere; only macOS shows it (a Windows or Linux
//! window has no menu bar of the screen's to put it in: its menu bar is the window's own).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::chrome::{self, MenuEntry};
use crate::winui::EditCmd;

/// A key equivalent, as a native menu item takes it: the character and its modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The key's character: a lower-case letter or digit, "\r" for Return, or one of AppKit's
    /// function-key characters (F1–F12, Forward Delete).
    pub chars: String,
    /// ⌘ (Ctrl in the window's own shortcut list, which macOS shows as ⌘: `chrome::key_label`).
    pub command: bool,
    pub shift: bool,
    /// ⌥ (Alt).
    pub option: bool,
}

impl Key {
    fn command(c: char) -> Self {
        Key {
            chars: c.to_string(),
            command: true,
            shift: false,
            option: false,
        }
    }
}

/// AppKit's characters for keys without one of their own (NSEvent.h's function-key constants).
const F1: u32 = 0xF704;
const FORWARD_DELETE: char = '\u{F728}';

/// The key equivalent for a shortcut as the window's shortcut list writes it ("Ctrl+N",
/// "Shift+Delete", "F3", "Alt+P"); None for a key a menu item can't take.
pub fn key_of(spec: &str) -> Option<Key> {
    let mut key = Key {
        chars: String::new(),
        command: false,
        shift: false,
        option: false,
    };
    let mut parts: Vec<&str> = spec.split('+').collect();
    let last = parts.pop()?;
    for m in parts {
        match m {
            "Ctrl" => key.command = true,
            "Shift" => key.shift = true,
            "Alt" => key.option = true,
            _ => return None,
        }
    }
    key.chars = match last {
        "Delete" => FORWARD_DELETE.to_string(),
        "Enter" => "\r".to_owned(),
        f if f.len() >= 2 && f.starts_with('F') => {
            let n: u32 = f[1..].parse().ok().filter(|n| (1..=12).contains(n))?;
            char::from_u32(F1 + n - 1)?.to_string()
        }
        k if k.chars().count() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric()) => {
            k.to_ascii_lowercase()
        }
        _ => return None,
    };
    Some(key)
}

/// What the system does for an item of the application menu that isn't MDM's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Hide,
    HideOthers,
    ShowAll,
}

/// What choosing an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The bar's command `tag` ([`Bar::commands`]), as the window's menu runs it. `window_key`:
    /// the item's key is one the window handles itself (the window's own menus' shortcuts), so a
    /// press of it goes on to the window, which decides as it always did (a text box keeps its
    /// Delete); a click runs the command.
    Run {
        tag: usize,
        window_key: bool,
    },
    /// A text box's editing command, on the text box that has the keyboard.
    Edit(EditCmd),
    System(System),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Item {
        title: String,
        key: Option<Key>,
        enabled: bool,
        checked: bool,
        act: Act,
    },
    Sub {
        title: String,
        enabled: bool,
        items: Vec<Node>,
    },
    Sep,
}

impl Node {
    /// The same item but for its enabled and checked states and its command's number, which
    /// the native menu changes in place; any other difference builds the menu again.
    pub fn same_shape(&self, other: &Node) -> bool {
        match (self, other) {
            (
                Node::Item {
                    title: a, key: ka, ..
                },
                Node::Item {
                    title: b, key: kb, ..
                },
            ) => a == b && ka == kb,
            (
                Node::Sub {
                    title: a, items: x, ..
                },
                Node::Sub {
                    title: b, items: y, ..
                },
            ) => a == b && same_shape(x, y),
            (Node::Sep, Node::Sep) => true,
            _ => false,
        }
    }
}

/// Whether two lists of items differ only in what [`Node::same_shape`] leaves out.
pub fn same_shape(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same_shape(y))
}

/// Which menu of the bar it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The application menu (macOS titles it with the app's name).
    App,
    /// The window's menu bar's menu `i` (Tasks is 0, Help 4).
    Window(usize),
    Edit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub role: Role,
    pub title: String,
    pub items: Vec<Node>,
    /// Laid out right to left: the interface language is written so (Arabic, Hebrew…), as the
    /// window's menus are, whatever the system's language.
    pub rtl: bool,
}

/// The whole bar, and the commands its items run ([`Act::Run`]'s tags index them).
pub struct Bar<C> {
    pub menus: Vec<Menu>,
    pub commands: Vec<C>,
}

/// MDM's commands behind the application menu's own items.
pub struct AppCommands<C> {
    pub about: C,
    pub settings: C,
    pub quit: C,
}

/// The Help menu: the one macOS gives its search field (the window's bar's last).
pub const HELP: usize = 4;
/// Where Edit goes among the window's menus: after File, where Mac apps have it.
const EDIT_AFTER: usize = 1;

/// A menu label as the native menu shows it: translated (context "menu", as the window's menus
/// translate theirs), without its access key's `&` (a Mac menu has none), without the shortcut
/// IDM writes into some labels ("Find (Ctrl-F)") when the item shows it in its own place (as the
/// window's menus drop it), and with a Mac's ellipsis ("…") for three dots.
pub fn title(label: &str, keyed: bool) -> String {
    let (shown, _) = chrome::plain(crate::i18n::tc("menu", label));
    let shown = if keyed {
        chrome::without_shortcut(&shown).to_owned()
    } else {
        shown
    };
    match shown.strip_suffix("...") {
        Some(rest) => format!("{rest}…"),
        None => shown,
    }
}

/// The window's menu `entries` as native items: each command goes into `commands`, its key
/// equivalent is the one the window's menu shows beside it (`hint`).
fn nodes<C: Clone>(
    entries: &[MenuEntry<C>],
    hint: &dyn Fn(&C) -> Option<&'static str>,
    commands: &mut Vec<C>,
) -> Vec<Node> {
    entries
        .iter()
        .map(|e| match e {
            MenuEntry::Item(label, c, enabled, checked)
            | MenuEntry::Radio(label, c, enabled, checked) => {
                let keys = hint(c);
                commands.push(c.clone());
                Node::Item {
                    title: title(label, keys.is_some()),
                    key: keys.and_then(key_of),
                    enabled: *enabled,
                    checked: *checked,
                    act: Act::Run {
                        tag: commands.len() - 1,
                        window_key: true,
                    },
                }
            }
            MenuEntry::Sub(label, enabled, children) => Node::Sub {
                title: title(label, false),
                enabled: *enabled,
                items: nodes(children, hint, commands),
            },
            MenuEntry::Sep => Node::Sep,
        })
        .collect()
}

/// What an item of the application menu does: MDM's command (with its own key), or the
/// system's.
#[derive(Clone)]
enum AppItem<C> {
    Run(C, Option<Key>),
    System(System, Option<Key>),
}

/// The application menu: About, Settings… (⌘,), Services, Hide (⌘H), Hide Others (⌥⌘H), Show
/// All and Quit (⌘Q), as every Mac app has it. About, Settings… and Quit are MDM's own About,
/// Options and Exit, so they do what the window's menus do.
fn app_menu<C: Clone>(app: AppCommands<C>, commands: &mut Vec<C>) -> Menu {
    use MenuEntry::{Item as I, Sep, Sub};
    let cmd = Key::command;
    let hide_others = Key {
        option: true,
        ..cmd('h')
    };
    let entries = vec![
        // The window's own Help → About item.
        I(
            "&About Mister Download Manager",
            AppItem::Run(app.about, None),
            true,
            false,
        ),
        Sep,
        // The window's own Speed Limiter → Settings... label, here for MDM's Options window
        // (Downloads → Options), which a Mac app calls its settings.
        I(
            "S&ettings...",
            AppItem::Run(app.settings, Some(cmd(','))),
            true,
            false,
        ),
        Sep,
        // i18n: the macOS application menu: the system's Services submenu (other apps' actions on the selection)
        Sub("Services", true, Vec::new()),
        Sep,
        // i18n: the macOS application menu: hides MDM's windows until it is chosen again
        I(
            "Hide Mister Download Manager",
            AppItem::System(System::Hide, Some(cmd('h'))),
            true,
            false,
        ),
        // i18n: the macOS application menu: hides every other app's windows
        I(
            "Hide Others",
            AppItem::System(System::HideOthers, Some(hide_others)),
            true,
            false,
        ),
        // i18n: the macOS application menu: shows every app's hidden windows again
        I(
            "Show All",
            AppItem::System(System::ShowAll, None),
            true,
            false,
        ),
        Sep,
        // i18n: the macOS application menu: ends MDM, as Tasks → Exit does
        I(
            "Quit Mister Download Manager",
            AppItem::Run(app.quit, Some(cmd('q'))),
            true,
            false,
        ),
    ];
    let items = entries
        .into_iter()
        .map(|e| match e {
            MenuEntry::Item(label, what, ..) | MenuEntry::Radio(label, what, ..) => {
                let (key, act) = match what {
                    AppItem::Run(c, key) => {
                        commands.push(c);
                        let tag = commands.len() - 1;
                        // Its key is the menu's, not the window's: a press runs it here.
                        (
                            key,
                            Act::Run {
                                tag,
                                window_key: false,
                            },
                        )
                    }
                    AppItem::System(s, key) => (key, Act::System(s)),
                };
                Node::Item {
                    title: title(label, false),
                    key,
                    enabled: true,
                    checked: false,
                    act,
                }
            }
            MenuEntry::Sub(label, enabled, _) => Node::Sub {
                title: title(label, false),
                enabled,
                items: Vec::new(),
            },
            MenuEntry::Sep => Node::Sep,
        })
        .collect();
    Menu {
        role: Role::App,
        title: "Mister Download Manager".to_owned(),
        items,
        rtl: crate::i18n::rtl(),
    }
}

/// The Edit menu: the text box's right-click menu's commands (Undo, Cut, Copy, Paste, Select
/// all), with the keys a Mac gives them, on the text box that has the keyboard.
fn edit_menu() -> Menu {
    let items = crate::winui::menu_bar_edit_entries()
        .into_iter()
        .map(|e| match e {
            MenuEntry::Item(label, cmd, ..) => Node::Item {
                title: title(label, false),
                key: Some(Key::command(edit_key(cmd))),
                enabled: true,
                checked: false,
                act: Act::Edit(cmd),
            },
            _ => Node::Sep,
        })
        .collect();
    Menu {
        role: Role::Edit,
        // The menu bar's title for it, as the toolbar's Edit button (#1270) translates it.
        title: chrome::plain(crate::i18n::t("Edit")).0,
        items,
        rtl: crate::i18n::rtl(),
    }
}

/// The key a text box's command has on a Mac (⌘ and this letter).
pub fn edit_key(cmd: EditCmd) -> char {
    match cmd {
        EditCmd::Undo => 'z',
        EditCmd::Cut => 'x',
        EditCmd::Copy => 'c',
        EditCmd::Paste => 'v',
        EditCmd::Delete => '\u{8}',
        EditCmd::SelectAll => 'a',
    }
}

/// The screen's menu bar: the application menu, the window's menus in their order (`window`:
/// each one's entries, Tasks first) with Edit after File, all made from the entries given.
pub fn bar<C: Clone>(
    app: AppCommands<C>,
    window: &[Vec<MenuEntry<C>>],
    hint: &dyn Fn(&C) -> Option<&'static str>,
) -> Bar<C> {
    let mut commands = Vec::new();
    let mut menus = vec![app_menu(app, &mut commands)];
    let titles = chrome::bar_labels();
    for (i, entries) in window.iter().enumerate() {
        menus.push(Menu {
            role: Role::Window(i),
            title: chrome::plain(titles.get(i).copied().unwrap_or_default()).0,
            items: nodes(entries, hint, &mut commands),
            rtl: crate::i18n::rtl(),
        });
        if i == EDIT_AFTER {
            menus.push(edit_menu());
        }
    }
    Bar { menus, commands }
}

// ---- the window's side of a choice ---------------------------------------------------------

/// The bar as last shown: the commands its items run ([`Act::Run`]'s tags), when it was made,
/// and whether to make it once more after the window's pass of the frame that made it.
pub struct Shown<C> {
    pub commands: Vec<C>,
    pub at: Option<Instant>,
    pub again: bool,
}

impl<C> Default for Shown<C> {
    fn default() -> Self {
        Shown {
            commands: Vec::new(),
            at: None,
            again: false,
        }
    }
}

/// How often at most the bar is made again without a click, a key or a choice of its own: a
/// state that changed by itself (a download that finished) shows within this.
pub const EVERY: Duration = Duration::from_millis(250);

/// Commands chosen in the native menu since the window last looked ([`take`]): their tags.
static CHOSEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// A command of the bar chosen (the native menu's action, on the main thread).
pub fn choose(tag: usize) {
    CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).push(tag);
}

/// The commands chosen since the last call, oldest first.
pub fn take() -> Vec<usize> {
    std::mem::take(&mut *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Edit's commands waiting for the text box that has the keyboard, with when they were chosen.
static EDITS: Mutex<Vec<(Instant, egui::Event)>> = Mutex::new(Vec::new());

/// How long an Edit command waits for a window of MDM's with the keyboard: one with it gets a
/// frame at once (the menu's action asks for it), so an older one found no window of MDM's.
const EDIT_WAIT: Duration = Duration::from_secs(1);

/// The events a press of `cmd`'s keys gives egui, so the text box with the keyboard does what
/// its key does: Cut, Copy and Paste as egui-winit turns ⌘X, ⌘C and ⌘V into them (Paste with
/// the clipboard's text, `paste`), the others as the key itself, pressed and let go.
pub fn edit_events(cmd: EditCmd, paste: Option<String>) -> Vec<egui::Event> {
    let key = |key: egui::Key| {
        let modifiers = egui::Modifiers {
            mac_cmd: cfg!(target_os = "macos"),
            command: true,
            ..Default::default()
        };
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    match cmd {
        EditCmd::Cut => vec![egui::Event::Cut],
        EditCmd::Copy => vec![egui::Event::Copy],
        EditCmd::Paste => paste
            .map(|t| t.replace("\r\n", "\n"))
            .filter(|t| !t.is_empty())
            .map(egui::Event::Paste)
            .into_iter()
            .collect(),
        EditCmd::Undo => key(egui::Key::Z),
        EditCmd::SelectAll => key(egui::Key::A),
        EditCmd::Delete => Vec::new(),
    }
}

/// An Edit command chosen with the pointer (or a screen reader): its events go to the window of
/// MDM's that has the keyboard, at its next frame ([`EditKeys`]).
pub fn edit(cmd: EditCmd, paste: Option<String>) {
    let now = Instant::now();
    let mut edits = EDITS.lock().unwrap_or_else(|e| e.into_inner());
    edits.extend(edit_events(cmd, paste).into_iter().map(|e| (now, e)));
}

/// Hands Edit's commands to the window with the keyboard: the main window or a dialog (each
/// MDM window is a viewport of its own; a viewport's input says whether its window has the
/// keyboard).
pub struct EditKeys;

impl egui::Plugin for EditKeys {
    fn debug_name(&self) -> &'static str {
        "mdm-native-edit"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut edits = EDITS.lock().unwrap_or_else(|e| e.into_inner());
        if edits.is_empty() {
            return;
        }
        edits.retain(|(at, _)| at.elapsed() < EDIT_WAIT);
        let focused = input
            .viewports
            .get(&input.viewport_id)
            .and_then(|v| v.focused)
            .unwrap_or(false);
        if focused {
            input.events.extend(edits.drain(..).map(|(_, e)| e));
        }
    }
}

/// Puts [`EditKeys`] in place (once, as the app starts).
pub fn install(ctx: &egui::Context) {
    ctx.add_plugin(EditKeys);
}

/// Every item of `entries` beside the native item made from it, in order, for the test that
/// the screen's menu bar shows what the window's does: the same titles, states and commands.
#[cfg(test)]
pub fn mirror_mismatch<C: Clone + PartialEq + std::fmt::Debug>(
    entries: &[MenuEntry<C>],
    items: &[Node],
    commands: &[C],
    hint: &dyn Fn(&C) -> Option<&'static str>,
) -> Option<String> {
    if entries.len() != items.len() {
        return Some(format!("{} entries, {} items", entries.len(), items.len()));
    }
    for (e, n) in entries.iter().zip(items) {
        let bad = match (e, n) {
            (
                MenuEntry::Item(l, c, en, on) | MenuEntry::Radio(l, c, en, on),
                Node::Item {
                    title: t,
                    key,
                    enabled,
                    checked,
                    act: Act::Run { tag, window_key },
                },
            ) => {
                *t != title(l, hint(c).is_some())
                    || key != &hint(c).and_then(key_of)
                    || enabled != en
                    || checked != on
                    || commands.get(*tag) != Some(c)
                    || !window_key
            }
            (
                MenuEntry::Sub(l, en, children),
                Node::Sub {
                    title: t,
                    enabled,
                    items,
                },
            ) => {
                if let Some(m) = mirror_mismatch(children, items, commands, hint) {
                    return Some(format!("{l}: {m}"));
                }
                *t != title(l, false) || enabled != en
            }
            (MenuEntry::Sep, Node::Sep) => false,
            _ => true,
        };
        if bad {
            let label = match e {
                MenuEntry::Item(l, ..) | MenuEntry::Radio(l, ..) | MenuEntry::Sub(l, ..) => l,
                MenuEntry::Sep => "separator",
            };
            return Some(format!("{label}: {n:?}"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_from_the_shortcut_list() {
        assert_eq!(key_of("Ctrl+N"), Some(Key::command('n')));
        assert_eq!(key_of("Ctrl+0"), Some(Key::command('0')));
        assert_eq!(
            key_of("Shift+Delete"),
            Some(Key {
                chars: FORWARD_DELETE.to_string(),
                command: false,
                shift: true,
                option: false
            })
        );
        assert_eq!(key_of("F3").map(|k| k.chars), Some("\u{F706}".to_owned()));
        assert_eq!(
            key_of("Alt+P"),
            Some(Key {
                chars: "p".into(),
                command: false,
                shift: false,
                option: true
            })
        );
        assert_eq!(key_of("Alt+Enter").map(|k| k.chars), Some("\r".to_owned()));
        // A key a menu item can't take is left out, not guessed.
        assert_eq!(key_of("Home / End"), None);
        assert_eq!(key_of("F13"), None);
        assert_eq!(key_of("Win+N"), None);
    }

    // The window's labels, named here so the catalog's extractor doesn't take this file's tests
    // for places they are shown.
    const ADD: &str = "&Add new download";
    const FIND: &str = "Find (Ctrl-F)";
    const TORRENT: &str = "Open &torrent file...";
    const AMPERSAND: &str = "Tom && Jerry";
    const REMOVE: &str = "&Remove";
    const REMOVE_FILES: &str = "Remove with &files";
    const CLASSIC: &str = "Classic";
    const THEME: &str = "Theme";
    const HELP_CONTENTS: &str = "H&elp contents";

    #[test]
    fn titles_lose_access_keys_and_shortcuts_and_take_an_ellipsis() {
        assert_eq!(title(ADD, true), "Add new download");
        assert_eq!(title(FIND, true), "Find");
        // Without its key shown, the label keeps what it says.
        assert_eq!(title(FIND, false), "Find (Ctrl-F)");
        assert_eq!(title(TORRENT, false), "Open torrent file…");
        assert_eq!(title(AMPERSAND, false), "Tom & Jerry");
    }

    #[derive(Clone, Debug, PartialEq)]
    enum T {
        About,
        Settings,
        Quit,
        A,
        B,
        C,
    }

    fn sample() -> Vec<Vec<MenuEntry<T>>> {
        use MenuEntry::{Item, Radio, Sep, Sub};
        vec![
            vec![Item(ADD, T::A, true, false), Sep],
            vec![Item(REMOVE, T::B, false, false)],
            vec![Sub(THEME, true, vec![Radio(CLASSIC, T::C, true, true)])],
            vec![],
            vec![Item(HELP_CONTENTS, T::A, true, false)],
        ]
    }

    fn hint(t: &T) -> Option<&'static str> {
        match t {
            T::A => Some("Ctrl+N"),
            T::B => Some("Delete"),
            _ => None,
        }
    }

    fn sample_bar() -> Bar<T> {
        let app = AppCommands {
            about: T::About,
            settings: T::Settings,
            quit: T::Quit,
        };
        bar(app, &sample(), &hint)
    }

    #[test]
    fn the_bar_is_the_app_menu_then_the_window_s_menus_with_edit_after_file() {
        let b = sample_bar();
        let roles: Vec<Role> = b.menus.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            [
                Role::App,
                Role::Window(0),
                Role::Window(1),
                Role::Edit,
                Role::Window(2),
                Role::Window(3),
                Role::Window(4),
            ]
        );
        let windows: Vec<&Menu> = b
            .menus
            .iter()
            .filter(|m| matches!(m.role, Role::Window(_)))
            .collect();
        for (i, entries) in sample().iter().enumerate() {
            assert_eq!(
                mirror_mismatch(entries, &windows[i].items, &b.commands, &hint),
                None
            );
        }
        // The window's bar's titles, without their access keys.
        assert_eq!(windows[0].title, "Tasks");
        assert_eq!(windows[4].title, "Help");
    }

    #[test]
    fn the_app_menu_runs_mdm_s_own_about_options_and_exit() {
        let b = sample_bar();
        let app = &b.menus[0];
        let runs: Vec<(&str, &T, bool)> = app
            .items
            .iter()
            .filter_map(|n| match n {
                Node::Item {
                    title,
                    act: Act::Run { tag, window_key },
                    ..
                } => Some((title.as_str(), &b.commands[*tag], *window_key)),
                _ => None,
            })
            .collect();
        assert_eq!(
            runs,
            [
                ("About Mister Download Manager", &T::About, false),
                ("Settings…", &T::Settings, false),
                ("Quit Mister Download Manager", &T::Quit, false),
            ]
        );
        let keys: Vec<Option<Key>> = app
            .items
            .iter()
            .filter_map(|n| match n {
                Node::Item { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect();
        assert!(keys.contains(&Some(Key::command(','))));
        assert!(keys.contains(&Some(Key::command('q'))));
    }

    #[test]
    fn edit_is_the_text_box_menu_without_delete() {
        let b = sample_bar();
        let edit = b.menus.iter().find(|m| m.role == Role::Edit).unwrap();
        let acts: Vec<(EditCmd, char)> = edit
            .items
            .iter()
            .filter_map(|n| match n {
                Node::Item {
                    act: Act::Edit(c),
                    key: Some(k),
                    ..
                } => Some((*c, k.chars.chars().next().unwrap())),
                _ => None,
            })
            .collect();
        assert_eq!(
            acts,
            [
                (EditCmd::Undo, 'z'),
                (EditCmd::Cut, 'x'),
                (EditCmd::Copy, 'c'),
                (EditCmd::Paste, 'v'),
                (EditCmd::SelectAll, 'a'),
            ]
        );
    }

    #[test]
    fn a_changed_state_keeps_the_shape_a_changed_item_does_not() {
        let a = sample_bar();
        let mut entries = sample();
        entries[1] = vec![MenuEntry::Item(REMOVE, T::B, true, false)];
        let app = || AppCommands {
            about: T::About,
            settings: T::Settings,
            quit: T::Quit,
        };
        let b = bar(app(), &entries, &hint);
        assert_ne!(a.menus, b.menus);
        assert!(
            a.menus
                .iter()
                .zip(&b.menus)
                .all(|(x, y)| same_shape(&x.items, &y.items))
        );
        entries[1] = vec![MenuEntry::Item(REMOVE_FILES, T::B, true, false)];
        let c = bar(app(), &entries, &hint);
        assert!(!same_shape(&a.menus[2].items, &c.menus[2].items));
    }

    #[test]
    fn edit_events_are_what_the_keys_give() {
        assert_eq!(edit_events(EditCmd::Copy, None), [egui::Event::Copy]);
        assert_eq!(
            edit_events(EditCmd::Paste, Some("a\r\nb".into())),
            [egui::Event::Paste("a\nb".into())]
        );
        // Nothing on the clipboard: nothing pasted.
        assert!(edit_events(EditCmd::Paste, None).is_empty());
        let all = edit_events(EditCmd::SelectAll, None);
        assert!(matches!(
            all.as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::A,
                    pressed: true,
                    modifiers,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::A,
                    pressed: false,
                    ..
                },
            ] if modifiers.command
        ));
    }
}
