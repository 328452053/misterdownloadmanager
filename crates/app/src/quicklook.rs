//! macOS: Space on one finished download opens the system's Quick Look panel for its file, as in
//! Finder; Space or Esc closes it (discussion #3563). While it is open it follows the list's
//! selection to another finished file, and closes on anything else or when the file goes away.
//!
//! What each key does is decided here ([`act`]), the panel itself is AppKit's
//! (`unix::quick_look`). Windows and Linux have no such panel in the system, so nothing of this
//! is in their builds; their tests run it with a panel of their own.
//!
//! The window never waits for the disk: whether the file is there is asked on a thread of its
//! own (`preview::look_now`), and the panel opens when the answer comes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::model::{Item, Status};
use crate::preview::Presence;

/// How long Space waits for a slow disk (a sleeping drive spins up in that time). Later than
/// this a panel would open out of nowhere.
const OPEN_WITHIN: Duration = Duration::from_secs(15);
/// How long an open panel may go on showing the last row's file while the disk is asked about
/// the new row's; then it closes.
const FOLLOW_WITHIN: Duration = Duration::from_secs(1);
/// How often the file shown is looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// The system's panel.
pub trait Panel {
    /// Show this file, in a panel opened for it or in the one that is open. False: it can't.
    fn show(&mut self, ctx: &egui::Context, file: &Path) -> bool;
    /// Close it and give the keys back to the window. Nothing when it is closed.
    fn close(&mut self);
    /// Open, and still MDM's (the user may have closed it with its own keys or button).
    fn is_open(&self) -> bool;
}

/// What the list's selection is to Quick Look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    Nothing,
    Several,
    /// One download with no finished file of its own: still to come, failed, or moved away.
    Unfinished,
    /// One finished download, saved here. Whether that is a file, a folder or gone, only the
    /// disk knows.
    Finished(PathBuf),
}

impl Picked {
    /// `selected`: the selected downloads.
    pub fn of(selected: &[&Item]) -> Picked {
        match selected {
            [] => Picked::Nothing,
            [one] if one.status == Status::Complete && !one.moved_away => {
                Picked::Finished(one.dest.clone())
            }
            [_] => Picked::Unfinished,
            _ => Picked::Several,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    Esc,
}

/// A press of Space or Esc in the main window, and who has its keys.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub key: Key,
    /// No modifier is held.
    pub plain: bool,
    /// The key is held down: the system sends it again and again.
    pub repeat: bool,
    /// The download list has the keys (not the toolbar, the Categories tree or the preview pane).
    pub list: bool,
    /// A text box or a menu has them.
    pub taken: bool,
    /// A name is being typed to jump to its row: a Space is a letter of it.
    pub typing: bool,
    /// A key that moves the list's selection came before it in the same frame (a slow Mac draws
    /// once for several keys): it is for the row that key went to.
    pub moved: bool,
}

impl Press {
    /// The press in this frame, if there is one.
    pub fn read(ctx: &egui::Context, list: bool, taken: bool, typing: bool) -> Option<Press> {
        let (mut typing, mut moved) = (typing, false);
        ctx.input(|i| {
            i.events.iter().find_map(|e| {
                let (key, repeat, modifiers) = match e {
                    // A name's first letter, in this same frame.
                    egui::Event::Text(text) if !text.trim().is_empty() => {
                        typing = true;
                        return None;
                    }
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } => (key, *repeat, modifiers),
                    _ => return None,
                };
                let key = match key {
                    egui::Key::Space => Key::Space,
                    egui::Key::Escape => Key::Esc,
                    egui::Key::ArrowUp
                    | egui::Key::ArrowDown
                    | egui::Key::PageUp
                    | egui::Key::PageDown
                    | egui::Key::Home
                    | egui::Key::End
                        if !modifiers.alt =>
                    {
                        // It ends a name being typed, as in the list.
                        (typing, moved) = (false, true);
                        return None;
                    }
                    _ => return None,
                };
                Some(Press {
                    key,
                    plain: modifiers.is_none(),
                    repeat,
                    list,
                    taken,
                    typing,
                    moved,
                })
            })
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// Open the panel for this file, if it is there.
    Open(PathBuf),
    Close,
}

/// What a press does. `open`: the panel is open, or about to be.
pub fn act(press: Press, picked: &Picked, open: bool) -> Act {
    if !press.plain || press.repeat || press.taken {
        return Act::Nothing;
    }
    match (press.key, picked) {
        (Key::Esc, _) if open => Act::Close,
        (Key::Esc, _) => Act::Nothing,
        (Key::Space, _) if !press.list || press.typing => Act::Nothing,
        (Key::Space, _) if open => Act::Close,
        (Key::Space, Picked::Finished(file)) => Act::Open(file.clone()),
        (Key::Space, _) => Act::Nothing,
    }
}

/// What the keyboard sends of a Space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Down,
    /// Still held down.
    Repeat,
    Up,
}

/// The Space the panel opened or closed on, until it is let go: what else it sends is kept from
/// every window. Its repeats would close the panel it opened and open it again, and the panel
/// takes its release after a long hold as the end of a short look and closes.
#[derive(Default)]
pub struct HeldSpace(bool);

impl HeldSpace {
    /// The panel opened or closed.
    pub fn turned(&mut self) {
        self.0 = true;
    }

    /// Whether this is kept from the windows. `panel`: it would go to the panel. A release goes
    /// to MDM's window when that one had the press (the panel open, a click in the list, Space):
    /// kept from it, the key would count as held there, and the next Space as its repeat.
    pub fn keeps(&mut self, sent: Sent, panel: bool) -> bool {
        match sent {
            // A new press: the last one is over, wherever its release went.
            Sent::Down => {
                self.0 = false;
                false
            }
            Sent::Repeat => self.0,
            Sent::Up => std::mem::take(&mut self.0) && panel,
        }
    }
}

/// Why the disk was asked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    Open,
    /// The selection moved while the panel is open.
    Follow,
    /// Whether the file shown is still there.
    Watch,
}

struct Ask {
    file: PathBuf,
    why: Why,
    since: Instant,
    answer: Receiver<Presence>,
}

/// The disk asked about a file, beside the window.
type Look = fn(&egui::Context, &Path) -> Receiver<Presence>;

pub struct QuickLook {
    panel: Box<dyn Panel>,
    look: Look,
    /// The file the panel shows.
    shown: Option<PathBuf>,
    ask: Option<Ask>,
    /// When the file shown was last seen there.
    seen: Instant,
}

impl QuickLook {
    pub fn new(panel: Box<dyn Panel>) -> Self {
        QuickLook {
            panel,
            look: crate::preview::look_now,
            shown: None,
            ask: None,
            seen: Instant::now(),
        }
    }

    /// The panel is open, or opens once the disk has answered.
    pub fn is_open(&self) -> bool {
        self.shown.is_some() && self.panel.is_open()
            || self.ask.as_ref().is_some_and(|a| a.why == Why::Open)
    }

    /// The disk is being asked.
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.ask.is_some()
    }

    pub fn close(&mut self) {
        self.ask = None;
        if self.shown.take().is_some() {
            self.panel.close();
        }
    }

    /// MDM's main window lost the keys: a panel still waiting for the disk doesn't open any more,
    /// over the window that is in front now.
    pub fn left(&mut self) {
        if self.ask.as_ref().is_some_and(|a| a.why == Why::Open) {
            self.ask = None;
        }
    }

    /// The panel closed by its own keys or button, or taken from MDM's main window (another
    /// window of MDM's came in front, this one was minimized), is over. Asked at every tick,
    /// also while the main window draws nothing.
    pub fn tend(&mut self) {
        if self.shown.is_some() && !self.panel.is_open() {
            self.close();
        }
    }

    /// One frame of the list: what its keys asked for, and what is selected now.
    pub fn step(&mut self, ctx: &egui::Context, act: Act, picked: &Picked) {
        self.tend();
        match act {
            Act::Nothing => {}
            Act::Open(file) => self.ask(ctx, file, Why::Open),
            Act::Close => return self.close(),
        }
        self.follow(ctx, picked);
        self.take_answer(ctx);
        if self.shown.is_some() {
            if self.ask.is_none() && self.seen.elapsed() >= LOOK_AGAIN {
                let file = self.shown.clone().unwrap_or_default();
                self.ask(ctx, file, Why::Watch);
            }
            ctx.request_repaint_after(LOOK_AGAIN);
        }
    }

    fn ask(&mut self, ctx: &egui::Context, file: PathBuf, why: Why) {
        self.ask = Some(Ask {
            answer: (self.look)(ctx, &file),
            file,
            why,
            since: Instant::now(),
        });
    }

    /// The panel, open or about to be, goes with the selection.
    fn follow(&mut self, ctx: &egui::Context, picked: &Picked) {
        let asked = self
            .ask
            .as_ref()
            .filter(|a| a.why != Why::Watch)
            .map(|a| &a.file);
        if asked.is_none() && self.shown.is_none() {
            return;
        }
        let Picked::Finished(file) = picked else {
            return self.close();
        };
        if asked == Some(file) {
            return;
        }
        if self.shown.as_ref() == Some(file) {
            // Back on the row on show before the other one's answer came.
            if asked.is_some() {
                self.ask = None;
            }
        } else if self.shown.is_some() {
            self.ask(ctx, file.clone(), Why::Follow);
        } else {
            // Space was pressed on another row.
            self.ask = None;
        }
    }

    /// What the disk said, if it has, or that it took too long.
    fn take_answer(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.ask else {
            return;
        };
        let there = match ask.answer.try_recv() {
            Ok(presence) => matches!(presence, Presence::Found { dir: false, .. }),
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => {
                let within = match ask.why {
                    Why::Open => OPEN_WITHIN,
                    Why::Follow => FOLLOW_WITHIN,
                    // A drive gone to sleep wakes for this: what is on show stays meanwhile.
                    Why::Watch => return,
                };
                let left = within.saturating_sub(ask.since.elapsed());
                if left.is_zero() {
                    tracing::debug!("Quick Look: no answer from the disk within {within:?}");
                    self.close();
                } else {
                    ctx.request_repaint_after(left);
                }
                return;
            }
        };
        let Some(Ask { file, why, .. }) = self.ask.take() else {
            return;
        };
        if why != Why::Watch {
            tracing::debug!("Quick Look: the disk has the file: {there}");
        }
        if !there {
            return self.close();
        }
        self.seen = Instant::now();
        if why != Why::Watch {
            if self.panel.show(ctx, &file) {
                self.shown = Some(file);
            } else {
                self.close();
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};

    const SPACE: Press = Press {
        key: Key::Space,
        plain: true,
        repeat: false,
        list: true,
        taken: false,
        typing: false,
        moved: false,
    };
    const ESC: Press = Press {
        key: Key::Esc,
        ..SPACE
    };

    fn file(name: &str) -> PathBuf {
        Path::new("Downloads").join(name)
    }

    fn finished(name: &str) -> Picked {
        Picked::Finished(file(name))
    }

    /// A Space held down opens the panel once, and neither its repeats nor its release reach the
    /// panel; the next Space is the panel's again.
    #[test]
    fn a_held_space_is_over_when_it_is_let_go() {
        let mut held = HeldSpace::default();
        assert!(!held.keeps(Sent::Down, false));
        held.turned();
        assert!(held.keeps(Sent::Repeat, true) && held.keeps(Sent::Repeat, true));
        assert!(held.keeps(Sent::Up, true), "its release closes the panel");
        assert!(
            !held.keeps(Sent::Down, true) && !held.keeps(Sent::Up, true),
            "the next"
        );
        // Opened after the key was let go (a slow disk): the next press is whole.
        held.turned();
        for sent in [Sent::Down, Sent::Repeat, Sent::Up] {
            assert!(!held.keeps(sent, true), "{sent:?}");
        }
    }

    /// The panel open, a click in the list, Space: MDM's window has the press that closed it, and
    /// gets its release too. Without it the next Space would be a repeat there.
    #[test]
    fn the_window_that_had_the_space_hears_it_let_go() {
        let mut held = HeldSpace::default();
        assert!(!held.keeps(Sent::Down, false));
        held.turned();
        assert!(held.keeps(Sent::Repeat, false), "it doesn't open it again");
        assert!(!held.keeps(Sent::Up, false));
        assert!(!held.keeps(Sent::Down, false) && !held.keeps(Sent::Up, false));
    }

    // ---- which key does what ------------------------------------------------------------------

    #[test]
    fn space_opens_one_finished_download_only() {
        let photo = finished("photo 1.jpg");
        assert_eq!(act(SPACE, &photo, false), Act::Open(file("photo 1.jpg")));
        for other in [Picked::Nothing, Picked::Several, Picked::Unfinished] {
            assert_eq!(act(SPACE, &other, false), Act::Nothing, "{other:?}");
        }
    }

    #[test]
    fn space_and_esc_close_an_open_panel_whatever_is_selected() {
        for picked in [
            finished("a.pdf"),
            Picked::Nothing,
            Picked::Several,
            Picked::Unfinished,
        ] {
            assert_eq!(act(SPACE, &picked, true), Act::Close, "{picked:?}");
            assert_eq!(act(ESC, &picked, true), Act::Close, "{picked:?}");
            assert_eq!(act(ESC, &picked, false), Act::Nothing, "{picked:?}");
        }
        // Esc closes it from the toolbar too, where Space presses a button.
        let toolbar = |p| Press { list: false, ..p };
        assert_eq!(act(toolbar(ESC), &finished("a.pdf"), true), Act::Close);
        assert_eq!(act(toolbar(SPACE), &finished("a.pdf"), true), Act::Nothing);
    }

    /// Every way a press isn't Quick Look's, for each selection, the panel open or closed.
    #[test]
    fn a_press_that_is_not_quick_looks_does_nothing() {
        for picked in [finished("a.pdf"), Picked::Nothing, Picked::Several] {
            for open in [false, true] {
                for (why, press) in [
                    (
                        "a modifier",
                        Press {
                            plain: false,
                            ..SPACE
                        },
                    ),
                    (
                        "held down",
                        Press {
                            repeat: true,
                            ..SPACE
                        },
                    ),
                    (
                        "not the list's",
                        Press {
                            list: false,
                            ..SPACE
                        },
                    ),
                    (
                        "a text box or a menu",
                        Press {
                            taken: true,
                            ..SPACE
                        },
                    ),
                    (
                        "a name typed",
                        Press {
                            typing: true,
                            ..SPACE
                        },
                    ),
                    (
                        "Esc, a modifier",
                        Press {
                            plain: false,
                            ..ESC
                        },
                    ),
                    (
                        "Esc, held down",
                        Press {
                            repeat: true,
                            ..ESC
                        },
                    ),
                    ("Esc, a menu's", Press { taken: true, ..ESC }),
                ] {
                    assert_eq!(act(press, &picked, open), Act::Nothing, "{why}, {open}");
                }
            }
        }
    }

    #[test]
    fn what_is_selected() {
        let item = |status| {
            let url = url::Url::parse("http://127.0.0.1:9/a.pdf").unwrap();
            let mut i = Item::new(1, url, file("a.pdf"), crate::model::Category::General);
            i.status = status;
            i
        };
        let done = item(Status::Complete);
        assert_eq!(Picked::of(&[]), Picked::Nothing);
        assert_eq!(Picked::of(&[&done]), finished("a.pdf"));
        assert_eq!(Picked::of(&[&done, &done]), Picked::Several);
        for status in [Status::Downloading, Status::Stopped, Status::Error] {
            assert_eq!(Picked::of(&[&item(status)]), Picked::Unfinished);
        }
        let mut moved = item(Status::Complete);
        moved.moved_away = true;
        assert_eq!(Picked::of(&[&moved]), Picked::Unfinished);
    }

    // ---- the panel ----------------------------------------------------------------------------

    /// What became of a panel: every file it was given, and the one it shows.
    #[derive(Default)]
    pub struct Seen {
        pub given: Vec<PathBuf>,
        pub now: Option<PathBuf>,
    }

    pub struct Fake(pub Rc<RefCell<Seen>>);

    impl Panel for Fake {
        fn show(&mut self, _: &egui::Context, file: &Path) -> bool {
            let mut seen = self.0.borrow_mut();
            seen.given.push(file.to_owned());
            seen.now = Some(file.to_owned());
            true
        }
        fn close(&mut self) {
            self.0.borrow_mut().now = None;
        }
        fn is_open(&self) -> bool {
            self.0.borrow().now.is_some()
        }
    }

    pub fn fake() -> (QuickLook, Rc<RefCell<Seen>>) {
        let seen = Rc::new(RefCell::new(Seen::default()));
        let mut q = QuickLook::new(Box::new(Fake(seen.clone())));
        q.look = at_once;
        (q, seen)
    }

    /// The real disk, its answer there before the next frame: on a busy machine it can take
    /// longer than [`FOLLOW_WITHIN`], and an open panel then closes, as it should.
    fn at_once(_: &egui::Context, file: &Path) -> Receiver<Presence> {
        let (tx, rx) = channel();
        let _ = tx.send(crate::preview::on_disk(file).0);
        rx
    }

    /// Files of a folder of the test's own.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mdm-ql-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        fn file(&self, name: &str) -> PathBuf {
            let f = self.0.join(name);
            std::fs::write(&f, b"text").unwrap();
            f
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Frames with nothing pressed, until the disk has answered.
    fn settle(q: &mut QuickLook, picked: &Picked) {
        let ctx = egui::Context::default();
        let start = Instant::now();
        q.step(&ctx, Act::Nothing, picked);
        while q.ask.is_some() {
            assert!(start.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(2)); // sleep-ok: between two looks at the answer
            q.step(&ctx, Act::Nothing, picked);
        }
    }

    fn open(q: &mut QuickLook, file: &Path) -> Picked {
        let picked = Picked::Finished(file.to_owned());
        q.step(
            &egui::Context::default(),
            Act::Open(file.to_owned()),
            &picked,
        );
        settle(q, &picked);
        picked
    }

    #[test]
    fn it_opens_for_a_file_and_closes_again() {
        let dir = Dir::new("open");
        let (mut q, seen) = fake();
        q.look = crate::preview::look_now;
        let f = dir.file("Übersicht 日本 1.txt");
        let picked = open(&mut q, &f);
        assert!(q.is_open());
        assert_eq!(seen.borrow().given, [f]);
        q.step(&egui::Context::default(), Act::Close, &picked);
        assert!(!q.is_open());
        assert_eq!(seen.borrow().now, None);
    }

    #[test]
    fn a_folder_or_a_missing_file_opens_nothing() {
        let dir = Dir::new("none");
        let (mut q, seen) = fake();
        for path in [
            dir.0.clone(),
            dir.0.join("gone.pdf"),
            dir.0.join("no/x.pdf"),
        ] {
            open(&mut q, &path);
            assert!(!q.is_open(), "{path:?}");
        }
        assert!(seen.borrow().given.is_empty());
    }

    #[test]
    fn an_open_panel_follows_the_selection() {
        let dir = Dir::new("follow");
        let (mut q, seen) = fake();
        let (a, b) = (dir.file("a.txt"), dir.file("b.txt"));
        open(&mut q, &a);
        settle(&mut q, &Picked::Finished(b.clone()));
        assert_eq!(seen.borrow().given, [a.clone(), b]);
        assert!(q.is_open());
        // Anything but one finished file closes it, and it stays closed.
        for other in [
            Picked::Nothing,
            Picked::Several,
            Picked::Unfinished,
            Picked::Finished(dir.0.clone()),
            Picked::Finished(dir.0.join("gone.txt")),
        ] {
            open(&mut q, &a);
            assert!(q.is_open());
            settle(&mut q, &other);
            assert!(!q.is_open(), "{other:?}");
            settle(&mut q, &Picked::Finished(a.clone()));
            assert!(!q.is_open(), "{other:?}, then the file again");
        }
    }

    #[test]
    fn it_closes_when_its_file_goes_away() {
        let dir = Dir::new("away");
        let (mut q, seen) = fake();
        let f = dir.file("a.txt");
        let picked = open(&mut q, &f);
        // Still there: it stays, and isn't opened again.
        q.seen -= LOOK_AGAIN;
        settle(&mut q, &picked);
        assert!(q.is_open());
        assert_eq!(seen.borrow().given.len(), 1);
        std::fs::remove_file(&f).unwrap();
        q.seen -= LOOK_AGAIN;
        settle(&mut q, &picked);
        assert!(!q.is_open());
        assert_eq!(seen.borrow().now, None);
    }

    #[test]
    fn one_closed_by_the_user_is_over() {
        let dir = Dir::new("user");
        let (mut q, seen) = fake();
        let (a, b) = (dir.file("a.txt"), dir.file("b.txt"));
        open(&mut q, &a);
        seen.borrow_mut().now = None;
        assert!(!q.is_open());
        settle(&mut q, &Picked::Finished(b));
        assert_eq!(
            seen.borrow().given,
            std::slice::from_ref(&a),
            "the next row opens nothing"
        );
        open(&mut q, &a);
        assert!(q.is_open(), "Space opens it again");
    }

    // ---- a disk that doesn't answer -----------------------------------------------------------

    /// The answers of a disk held by the test: kept unanswered.
    static HELD: Mutex<Vec<(PathBuf, Sender<Presence>)>> = Mutex::new(Vec::new());

    fn held(_: &egui::Context, file: &Path) -> Receiver<Presence> {
        let (tx, rx) = channel();
        HELD.lock().unwrap().push((file.to_owned(), tx));
        rx
    }

    /// `q` with a disk that never answers.
    pub fn unanswered(q: &mut QuickLook) {
        q.look = held;
    }

    fn answer(file: &Path) {
        let mut held = HELD.lock().unwrap();
        let at = held.iter().position(|(f, _)| f == file).unwrap();
        let found = Presence::Found { len: 4, dir: false };
        let _ = held.remove(at).1.send(found);
    }

    #[test]
    fn a_slow_disk_never_opens_it_late_or_for_another_row() {
        let ctx = egui::Context::default();
        let (mut q, seen) = fake();
        q.look = held;
        let [a, b, c, d] = ["slow-a", "slow-b", "slow-c", "slow-d"].map(file);
        let pick = |f: &PathBuf| Picked::Finished(f.clone());

        // The selection moves on before the answer: nothing opens.
        q.step(&ctx, Act::Open(a.clone()), &pick(&a));
        assert!(q.is_open(), "about to: the next Space takes it back");
        q.step(&ctx, Act::Nothing, &pick(&b));
        assert!(!q.is_open());
        answer(&a);
        q.step(&ctx, Act::Nothing, &pick(&a));
        assert!(seen.borrow().given.is_empty());

        // Too late an answer opens nothing.
        q.step(&ctx, Act::Open(b.clone()), &pick(&b));
        q.ask.as_mut().unwrap().since -= OPEN_WITHIN;
        q.step(&ctx, Act::Nothing, &pick(&b));
        assert!(!q.is_open());

        // Another window came in front before the answer: nothing opens over it.
        q.step(&ctx, Act::Open(b.clone()), &pick(&b));
        q.left();
        assert!(!q.is_open());
        q.step(&ctx, Act::Nothing, &pick(&b));
        assert!(seen.borrow().given.is_empty());

        // Open, then a row whose disk doesn't answer: the last file isn't left on show.
        q.step(&ctx, Act::Open(c.clone()), &pick(&c));
        answer(&c);
        q.step(&ctx, Act::Nothing, &pick(&c));
        assert_eq!(seen.borrow().now.as_ref(), Some(&c));
        // On show, it has the keys itself.
        q.left();
        assert!(q.is_open());
        q.step(&ctx, Act::Nothing, &pick(&d));
        assert!(q.is_open());
        // Back on the first row meanwhile: it stays, whatever the other answers.
        q.step(&ctx, Act::Nothing, &pick(&c));
        assert!(q.ask.is_none() && q.is_open());
        q.step(&ctx, Act::Nothing, &pick(&d));
        q.ask.as_mut().unwrap().since -= FOLLOW_WITHIN;
        q.step(&ctx, Act::Nothing, &pick(&d));
        assert!(!q.is_open());
        assert_eq!(seen.borrow().given, [c]);
    }
}
