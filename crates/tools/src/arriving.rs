//! Something a thread of its own makes, as the Android app's helpers are unpacked beside its
//! window (`crate::android`): waited for off the window's thread, only looked at on it.

use std::sync::OnceLock;

/// The thing, once made.
pub struct Arriving<T>(OnceLock<T>);

impl<T: Send + Sync + 'static> Arriving<T> {
    pub const fn new() -> Self {
        Arriving(OnceLock::new())
    }

    /// `make` it on a thread named `name`. It always arrives: when `make` panics or no thread
    /// starts, as what `failed` makes of the reason, so [`Self::wait`] never waits for ever.
    pub fn start(
        &'static self,
        name: &str,
        make: impl FnOnce() -> T + Send + 'static,
        failed: impl Fn(String) -> T + Clone + Send + 'static,
    ) {
        let on_thread = failed.clone();
        let started = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make));
                let _ = self
                    .0
                    .set(made.unwrap_or_else(|_| on_thread("it stopped with a panic".into())));
            });
        if let Err(e) = started {
            let _ = self.0.set(failed(format!("no thread for it: {e}")));
        }
    }

    /// It, waited for until it is made. Never on the window's thread.
    pub fn wait(&self) -> &T {
        self.0.wait()
    }

    /// It, if it is made already; never waits.
    pub fn now(&self) -> Option<&T> {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// What `ask` answers on a thread of its own, or None when it still waits after `limit`.
    fn within<T: Send + 'static>(
        limit: Duration,
        ask: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(ask()));
        rx.recv_timeout(limit).ok()
    }

    /// #2736: the app's first frame looked whether the helpers were unpacked, and waited until
    /// they were. A look answers at once, before and after.
    #[test]
    fn a_look_does_not_wait_for_what_is_being_made() {
        static MADE: Arriving<u32> = Arriving::new();
        let (go, held) = mpsc::channel::<()>();
        MADE.start(
            "slow unpacking",
            move || {
                let _ = held.recv();
                7
            },
            |_| 0,
        );
        // It can't be made before `go`: a look that waited would never answer.
        let looked = within(Duration::from_secs(20), || MADE.now().copied());
        assert_eq!(looked, Some(None), "None: the look waited");
        go.send(()).unwrap();
        assert_eq!(*MADE.wait(), 7);
        assert_eq!(MADE.now(), Some(&7));
    }

    /// A panic while it is made still ends the wait, with the reason.
    #[test]
    fn a_panic_while_it_is_made_ends_the_wait() {
        static MADE: Arriving<String> = Arriving::new();
        MADE.start("breaks", || panic!("a broken zip"), |why| why);
        let waited = within(Duration::from_secs(20), || MADE.wait().clone());
        assert_eq!(waited.as_deref(), Some("it stopped with a panic"));
    }
}
