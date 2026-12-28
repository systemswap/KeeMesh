//! Copied texts that disappear again (SEC-10, SEC-11).

use std::{fmt, io, time::Duration};

use keemesh_platform::{Clipboard, Moment};

/// The clipboard with a time after which the own text is removed.
///
/// It has no clock of its own: whoever calls it gives the time.
pub struct SecretClipboard {
    clipboard: Box<dyn Clipboard + Send>,
    /// When the text was copied, and for how long. `None` if the clipboard
    /// holds nothing of this program.
    copied: Option<(Moment, Duration)>,
}

impl SecretClipboard {
    /// Uses this clipboard, usually
    /// [`keemesh_platform::system_clipboard`].
    #[must_use]
    pub fn new(clipboard: Box<dyn Clipboard + Send>) -> Self {
        Self {
            clipboard,
            copied: None,
        }
    }

    /// Copies a text for this number of seconds, see
    /// [`crate::config::Settings::clear_clipboard_after_seconds`]. The time
    /// starts anew with every copy.
    ///
    /// # Errors
    ///
    /// The clipboard is not available. A text that was copied before is still
    /// removed in time.
    pub fn copy(&mut self, text: &str, seconds: u32, now: Moment) -> io::Result<()> {
        self.clipboard.copy(text)?;
        self.copied = Some((now, Duration::from_secs(seconds.into())));
        Ok(())
    }

    /// Removes the text when its time is over. To be called about once a
    /// second as long as [`SecretClipboard::remaining`] gives a time. Returns
    /// whether this was the moment.
    ///
    /// # Errors
    ///
    /// The clipboard is not available. The next call tries again.
    pub fn tick(&mut self, now: Moment) -> io::Result<bool> {
        if self.remaining(now) != Some(Duration::ZERO) {
            return Ok(false);
        }
        self.clear().map(|()| true)
    }

    /// The time until the text is removed, or `None` if there is none.
    #[must_use]
    pub fn remaining(&self, now: Moment) -> Option<Duration> {
        let (time, period) = self.copied?;
        Some(period.saturating_sub(now.since(time)))
    }

    /// Removes the text at once, for the locking and the end of the program.
    /// What another program has copied in the meantime stays.
    ///
    /// # Errors
    ///
    /// The clipboard is not available. [`SecretClipboard::tick`] tries again.
    pub fn clear(&mut self) -> io::Result<()> {
        if let Some((_, period)) = &mut self.copied {
            // From now on every call of `tick` tries it.
            *period = Duration::ZERO;
            self.clipboard.clear_own()?;
            self.copied = None;
        }
        Ok(())
    }

    /// The clipboard itself, for pasting.
    pub fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut *self.clipboard
    }
}

impl fmt::Debug for SecretClipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretClipboard")
            .field("copied", &self.copied)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keemesh_platform::testing::MemoryClipboard;

    const fn at(seconds: u64) -> Moment {
        Moment::from_start(Duration::from_secs(seconds))
    }

    fn clipboard() -> (MemoryClipboard, SecretClipboard) {
        let seen = MemoryClipboard::default();
        let own = SecretClipboard::new(Box::new(seen.clone()));
        (seen, own)
    }

    #[test]
    fn a_text_disappears_after_its_time() {
        let (seen, mut own) = clipboard();
        assert_eq!(own.remaining(at(0)), None);
        assert!(!own.tick(at(0)).unwrap());
        own.copy("first", 12, at(100)).unwrap();
        assert_eq!(own.remaining(at(105)), Some(Duration::from_secs(7)));
        assert!(!own.tick(at(111)).unwrap());
        assert_eq!(seen.text().as_deref(), Some("first"));
        assert!(own.tick(at(112)).unwrap());
        assert_eq!(seen.text(), None);
        assert_eq!(own.remaining(at(112)), None);
        assert!(!own.tick(at(113)).unwrap());
    }

    #[test]
    fn every_copy_has_its_full_time() {
        let (seen, mut own) = clipboard();
        own.copy("first", 12, at(0)).unwrap();
        own.copy("second", 12, at(11)).unwrap();
        assert!(!own.tick(at(12)).unwrap());
        assert_eq!(seen.text().as_deref(), Some("second"));
        assert!(own.tick(at(23)).unwrap());
        assert_eq!(seen.text(), None);
    }

    #[test]
    fn what_another_program_has_copied_stays() {
        let (seen, mut own) = clipboard();
        own.copy("first", 12, at(0)).unwrap();
        seen.put("foreign");
        assert!(own.tick(at(12)).unwrap());
        assert_eq!(seen.text().as_deref(), Some("foreign"));
        own.copy("second", 12, at(20)).unwrap();
        seen.put("foreign");
        own.clear().unwrap();
        assert_eq!(seen.text().as_deref(), Some("foreign"));
        assert_eq!(own.remaining(at(20)), None);
    }

    #[test]
    fn a_clipboard_that_fails_is_tried_again() {
        let (seen, mut own) = clipboard();
        own.copy("first", 12, at(0)).unwrap();
        seen.set_broken(true);
        assert!(own.copy("second", 12, at(5)).is_err());
        assert!(own.tick(at(12)).is_err());
        assert_eq!(own.remaining(at(12)), Some(Duration::ZERO));
        seen.set_broken(false);
        assert_eq!(seen.text().as_deref(), Some("first"));
        assert!(own.tick(at(13)).unwrap());
        assert_eq!(seen.text(), None);

        // The same after a failure when locking.
        own.copy("third", 12, at(20)).unwrap();
        seen.set_broken(true);
        assert!(own.clear().is_err());
        seen.set_broken(false);
        assert!(own.tick(at(21)).unwrap());
        assert_eq!(seen.text(), None);
    }

    #[test]
    fn nothing_secret_is_printed() {
        let (_, mut own) = clipboard();
        own.copy("invented", 12, at(0)).unwrap();
        assert!(!format!("{own:?}").contains("invented"));
    }
}
