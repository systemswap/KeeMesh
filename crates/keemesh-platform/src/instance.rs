//! One running program for each configuration (CFG-06).
//!
//! Two programs with the same configuration would have the same database open
//! twice and overwrite each other's settings. So a further start hands over
//! what it was started for to the program that runs, and ends.

#[cfg(any(target_os = "linux", windows))]
mod claim;
#[cfg(any(target_os = "linux", windows))]
mod message;

use std::{
    error::Error,
    fmt,
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};

/// What a start of the program is to bring about: the window comes to the
/// front and shows these databases.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// The databases to open, with their full paths.
    pub files: Vec<PathBuf>,
    /// What the desktop has given to this start.
    pub mark: Option<StartMark>,
}

/// Without the paths: they can contain the name of the user (SEC-43).
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("files", &self.files.len())
            .field("mark", &self.mark.is_some())
            .finish()
    }
}

/// The mark that a desktop of Linux gives to a program when the user starts it.
/// The program that shows it may take the foreground; without one, the desktop
/// takes a window that comes to the front for an intruder.
///
/// Windows has nothing of the kind. There the further start passes its right to
/// the foreground on while it hands over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartMark(String);

impl StartMark {
    /// Marks are much shorter than this.
    const LONGEST: usize = 1024;

    /// The variables of the environment with the mark, for Wayland and for
    /// X11. A desktop that sets both gives them the same value.
    const VARIABLES: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

    /// `None` if the text cannot be a mark.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        let is_usable =
            !text.is_empty() && text.len() <= Self::LONGEST && !text.contains(char::is_control);
        is_usable.then_some(Self(text))
    }

    /// The mark of this start, if the program was started from the desktop.
    #[must_use]
    pub fn of_environment() -> Option<Self> {
        let mut values = Self::VARIABLES.iter().map(std::env::var);
        values.find_map(|value| value.ok().and_then(Self::new))
    }

    /// The text for the desktop.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How a start of the program goes on.
#[derive(Debug)]
pub enum Start {
    /// No other program uses the configuration: this one runs.
    First(Instance),
    /// The program that runs has taken over the request. This one ends.
    HandedOver,
}

/// Why a program must not run: the configuration is in use, and the program that
/// uses it has not taken over the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    /// The other program does not answer. It is stuck, or it runs on another
    /// computer that has the same folder for its configuration.
    NoAnswer,
    /// The other program comes from another version that does not understand this
    /// one.
    OtherVersion,
    /// There are more files than one start can hand over.
    TooManyFiles,
    /// A file is named without its folder, and that is not known.
    UnknownFolder,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoAnswer => "the program is running already, but it does not answer",
            Self::OtherVersion => "another version of the program is running",
            Self::TooManyFiles => "there are too many files to open them at once",
            Self::UnknownFolder => "the folder of a file is not known",
        })
    }
}

impl Error for StartError {}

/// Becomes the only running program for the configuration in `folder`, or hands
/// `request` over to the one that runs.
///
/// Where such a claim is not possible, for example because the folder cannot
/// be written, every start is the first one: a program that does not start
/// would be worse. The same holds for platforms on which this is not
/// implemented.
///
/// # Errors
///
/// The configuration is in use, and the request was not taken over. This
/// program must not run then.
pub fn claim(folder: &Path, request: &Request) -> Result<Start, StartError> {
    #[cfg(any(target_os = "linux", windows))]
    return claim::claim(folder, request);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (folder, request);
        Ok(Start::First(Instance::alone()))
    }
}

/// The claim of the running program. It ends when this is dropped, which has
/// to be after the last access to the configuration.
#[derive(Debug)]
pub struct Instance {
    handovers: Option<Handovers>,
    /// Keeps the configuration.
    #[cfg(any(target_os = "linux", windows))]
    _claim: Option<claim::Claim>,
}

impl Instance {
    /// A program that nobody can reach.
    fn alone() -> Self {
        Self {
            handovers: None,
            #[cfg(any(target_os = "linux", windows))]
            _claim: None,
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    fn with_claim(claim: claim::Claim, handovers: Receiver<Handover>) -> Self {
        Self {
            handovers: Some(handovers.into()),
            _claim: Some(claim),
        }
    }

    /// What further starts of the program hand over, from the moment of the
    /// claim on. Only the first call gives something.
    pub fn handovers(&mut self) -> Handovers {
        self.handovers.take().unwrap_or(Handovers(None))
    }
}

/// Waits for further starts of the program.
///
/// Each call of `next` waits until there is one, so this belongs in a thread
/// of its own. It ends with the [`Instance`].
#[derive(Debug)]
pub struct Handovers(Option<Receiver<Handover>>);

impl Iterator for Handovers {
    type Item = Handover;

    fn next(&mut self) -> Option<Handover> {
        self.0.as_ref()?.recv().ok()
    }
}

/// Tests hand over by themselves.
impl From<Receiver<Handover>> for Handovers {
    fn from(handovers: Receiver<Handover>) -> Self {
        Self(Some(handovers))
    }
}

/// The request of a further start, which waits for the answer.
///
/// If this is dropped without [`Handover::accept`], the other program learns
/// that this one is about to end. It waits for that and runs itself then, so
/// no request gets lost.
pub struct Handover {
    request: Request,
    answer: Option<Box<dyn FnOnce(bool) + Send>>,
}

impl Handover {
    /// `answer` is called once, with whether the request was taken over.
    pub fn new(request: Request, answer: impl FnOnce(bool) + Send + 'static) -> Self {
        Self {
            request,
            answer: Some(Box::new(answer)),
        }
    }

    /// What is asked for.
    #[must_use]
    pub fn request(&self) -> &Request {
        &self.request
    }

    /// Everything that was asked for has happened or will happen here.
    pub fn accept(mut self) {
        self.reply(true);
    }

    fn reply(&mut self, is_taken: bool) {
        if let Some(answer) = self.answer.take() {
            answer(is_taken);
        }
    }
}

impl Drop for Handover {
    fn drop(&mut self) {
        self.reply(false);
    }
}

impl fmt::Debug for Handover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Handover").field(&self.request).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_mark_is_one_short_line() {
        let is_mark = |text: &str| StartMark::new(text).is_some_and(|mark| mark.as_str() == text);
        assert!(is_mark("gnome-shell/Files/1234-5-computer_TIME678"));
        assert!(is_mark("with a space"));
        assert!(is_mark(&"m".repeat(1024)));
        for wrong in ["", "two\nlines", "with\0zero", &"m".repeat(1025)] {
            assert_eq!(StartMark::new(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_handover_is_answered_once() {
        let answers = |act: fn(Handover)| {
            let (sender, receiver) = channel();
            act(Handover::new(Request::default(), move |is_taken| {
                sender.send(is_taken).unwrap();
            }));
            receiver.into_iter().collect::<Vec<_>>()
        };
        assert_eq!(answers(Handover::accept), [true]);
        assert_eq!(answers(drop), [false]);
    }

    #[test]
    fn no_path_is_shown_for_debugging() {
        let request = Request {
            files: vec!["/home/user/secret.kdbx".into()],
            mark: StartMark::new("mark"),
        };
        let handover = Handover::new(request, |_| {});
        let text = format!("{handover:?}");
        assert_eq!(text, "Handover(Request { files: 1, mark: true })");
    }

    #[test]
    fn a_program_that_nobody_can_reach_hears_nothing() {
        assert_eq!(Instance::alone().handovers().count(), 0);
    }
}
