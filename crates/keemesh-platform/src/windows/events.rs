//! What Windows announces: the locked screen, another user, standby and the end.
//!
//! The announcements are messages to a window. This one is never shown and has a thread of
//! its own, so that nothing else can keep it from hearing them, and so that Windows can wait
//! for it while the rest of the program saves and locks.

use std::{
    cell::RefCell,
    io,
    sync::mpsc::{Sender, channel},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_CLASS_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Power::{
                HPOWERNOTIFY, RegisterSuspendResumeNotification,
                UnregisterSuspendResumeNotification,
            },
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
                WTSUnRegisterSessionNotification,
            },
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow,
            DispatchMessageW, GetMessageW, MSG, PBT_APMSUSPEND, PostQuitMessage, RegisterClassW,
            WINDOW_EX_STYLE, WM_ENDSESSION, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WTS_CONSOLE_DISCONNECT,
            WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK,
        },
    },
    core::{Error, PCWSTR, w},
};

use super::system_error;
use crate::{Delay, SystemEvent, SystemNews};

/// How long the program can take before standby. Windows goes on after two seconds,
/// whatever a program does.
const BEFORE_STANDBY: Duration = Duration::from_millis(1900);

/// How long it can take before the user is signed out. After five seconds Windows would say
/// that the program does not answer.
const BEFORE_END: Duration = Duration::from_millis(4500);

const CLASS: PCWSTR = w!("KeeMesh.Events");

thread_local! {
    /// Where the news of the window in this thread go.
    static NEWS: RefCell<Option<Sender<SystemNews>>> = const { RefCell::new(None) };
}

/// Starts to watch the system.
pub(crate) fn watch_system(news: &Sender<SystemNews>) {
    let own = news.clone();
    let run = move || watch(own, |_| ());
    if thread::Builder::new()
        .name("events".into())
        .spawn(run)
        .is_err()
    {
        unwatched(news, &SystemEvent::ALL);
    }
}

fn unwatched(news: &Sender<SystemNews>, events: &[SystemEvent]) {
    for event in events {
        let _ = news.send(SystemNews::Unwatched(*event));
    }
}

/// Watches the system until nobody listens any more. `started` gets the window.
fn watch(news: Sender<SystemNews>, started: impl FnOnce(HWND)) {
    NEWS.set(Some(news.clone()));
    let Ok(window) = EventWindow::create() else {
        return unwatched(&news, &SystemEvent::ALL);
    };
    if !window.has_session {
        unwatched(
            &news,
            &[SystemEvent::ScreenLocked, SystemEvent::UserSwitched],
        );
    }
    if window.power.is_none() {
        unwatched(&news, &[SystemEvent::GoingToSleep]);
    }
    drop(news);
    started(window.handle);
    let mut message = MSG::default();
    // SAFETY: The place has the type that the call fills. It returns -1 after an error,
    // which no other message can end.
    #[allow(unsafe_code)]
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: The message is one that the system has just returned.
        #[allow(unsafe_code)]
        unsafe {
            DispatchMessageW(&raw const message);
        }
    }
}

/// A window that nobody sees. It is a real one because the end of a session is announced
/// to no other kind.
struct EventWindow {
    handle: HWND,
    /// Whether Windows tells it what happens to the session.
    has_session: bool,
    /// The registration for standby. Without it, computers that sleep with a running
    /// processor say nothing.
    power: Option<HPOWERNOTIFY>,
}

impl EventWindow {
    fn create() -> io::Result<Self> {
        // SAFETY: The texts are constants. The class names a function that lives as long as
        // the program and has the signature that the system wants. The handle is that of
        // the window that was just created.
        #[allow(unsafe_code)]
        unsafe {
            let program = GetModuleHandleW(None).map_err(system_error)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: HINSTANCE(program.0),
                lpszClassName: CLASS,
                ..WNDCLASSW::default()
            };
            if RegisterClassW(&raw const class) == 0 {
                let error = Error::from_thread();
                if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    return Err(system_error(error));
                }
            }
            let style: WINDOW_EX_STYLE = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let program = Some(HINSTANCE(program.0));
            let handle = CreateWindowExW(
                style, CLASS, CLASS, WS_POPUP, 0, 0, 0, 0, None, None, program, None,
            )
            .map_err(system_error)?;
            Ok(Self {
                handle,
                has_session: WTSRegisterSessionNotification(handle, NOTIFY_FOR_THIS_SESSION)
                    .is_ok(),
                power: RegisterSuspendResumeNotification(
                    HANDLE(handle.0),
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )
                .ok(),
            })
        }
    }
}

impl Drop for EventWindow {
    fn drop(&mut self) {
        // SAFETY: The window belongs to this thread and exists. Each registration that
        // was successful is taken back once.
        #[allow(unsafe_code)]
        unsafe {
            if let Some(power) = self.power {
                let _ = UnregisterSuspendResumeNotification(power);
            }
            if self.has_session {
                let _ = WTSUnRegisterSessionNotification(self.handle);
            }
            let _ = DestroyWindow(self.handle);
        }
    }
}

/// Is called by the system for every message to the window.
#[allow(unsafe_code)]
unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    if let Some((event, limit)) = event_of(message, first) {
        if tell(event, limit).is_err() {
            // Nobody wants to have the news any more.
            // SAFETY: The call has no conditions. It ends the loop of this thread.
            unsafe { PostQuitMessage(0) };
        }
        // For standby this means "agreed", for the others nothing.
        return LRESULT(isize::from(message == WM_POWERBROADCAST));
    }
    // SAFETY: These are the arguments that the system has passed.
    unsafe { DefWindowProcW(window, message, first, second) }
}

/// The event that a message stands for, and how long the system can wait.
fn event_of(message: u32, kind: WPARAM) -> Option<(SystemEvent, Option<Duration>)> {
    let kind = u32::try_from(kind.0).ok()?;
    match (message, kind) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some((SystemEvent::ScreenLocked, None)),
        // Another user at this screen, or the end of the connection to a remote one. The
        // session goes on in the background.
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT) => {
            Some((SystemEvent::UserSwitched, None))
        }
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
            Some((SystemEvent::GoingToSleep, Some(BEFORE_STANDBY)))
        }
        // Zero says that another program has stopped it.
        (WM_ENDSESSION, 1..) => Some((SystemEvent::SessionEnding, Some(BEFORE_END))),
        _ => None,
    }
}

/// Passes on an event, and waits at most for this time until the program is ready.
fn tell(event: SystemEvent, limit: Option<Duration>) -> Result<(), ()> {
    let news = NEWS.with_borrow(Clone::clone).ok_or(())?;
    let Some(limit) = limit else {
        let event = SystemNews::Event(event, Delay::default());
        return news.send(event).map_err(drop);
    };
    let (ready, waiting) = channel::<()>();
    let delay = Delay::new(move || drop(ready));
    news.send(SystemNews::Event(event, delay)).map_err(drop)?;
    // It ends without a message, when the other side is gone.
    let _ = waiting.recv_timeout(limit);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, RecvTimeoutError};

    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, SendMessageW, WM_QUERYENDSESSION, WTS_SESSION_UNLOCK,
    };

    use super::*;

    #[test]
    fn only_the_announcements_that_count_are_events() {
        let event = |message, kind: u32| {
            event_of(message, WPARAM(kind as usize)).map(|(event, limit)| (event, limit.is_some()))
        };
        let lock = Some((SystemEvent::ScreenLocked, false));
        let switched = Some((SystemEvent::UserSwitched, false));
        assert_eq!(event(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK), lock);
        assert_eq!(
            event(WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT),
            switched
        );
        assert_eq!(event(WM_WTSSESSION_CHANGE, WTS_REMOTE_DISCONNECT), switched);
        let sleep = Some((SystemEvent::GoingToSleep, true));
        assert_eq!(event(WM_POWERBROADCAST, PBT_APMSUSPEND), sleep);
        assert_eq!(
            event(WM_ENDSESSION, 1),
            Some((SystemEvent::SessionEnding, true))
        );
        assert_eq!(event(WM_ENDSESSION, 0), None);
        assert_eq!(event(WM_QUERYENDSESSION, 0), None);
        assert_eq!(event(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK), None);
        // The battery, and the end of standby.
        assert_eq!(event(WM_POWERBROADCAST, 10), None);
        assert_eq!(event(WM_POWERBROADCAST, 18), None);
    }

    #[allow(unsafe_code)]
    fn send(window: isize, message: u32, kind: u32) -> isize {
        // SAFETY: The messages carry numbers only, and a window that is gone is an error.
        unsafe {
            let window = HWND(window as *mut _);
            SendMessageW(window, message, Some(WPARAM(kind as usize)), None).0
        }
    }

    fn event(news: &Receiver<SystemNews>) -> (SystemEvent, Delay) {
        loop {
            match news.recv().unwrap() {
                SystemNews::Event(event, delay) => return (event, delay),
                SystemNews::Unwatched(_) => {}
            }
        }
    }

    #[test]
    fn the_system_waits_until_the_program_is_ready() {
        let ((sender, news), (started, window)) = (channel(), channel());
        let running = thread::spawn(move || {
            watch(sender, |window| started.send(window.0 as isize).unwrap());
        });
        // Without a desktop there is no window, and that is said for every event.
        let Ok(window) = window.recv() else {
            assert_eq!(news.iter().count(), SystemEvent::ALL.len());
            return;
        };
        send(window, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK);
        assert_eq!(event(&news).0, SystemEvent::ScreenLocked);
        assert_eq!(send(window, WM_QUERYENDSESSION, 0), 1);
        for (message, kind, expected) in [
            (WM_POWERBROADCAST, PBT_APMSUSPEND, SystemEvent::GoingToSleep),
            (WM_ENDSESSION, 1, SystemEvent::SessionEnding),
        ] {
            let (done, answer) = channel();
            let system = thread::spawn(move || {
                send(window, message, kind);
                done.send(()).unwrap();
            });
            let (found, delay) = event(&news);
            assert_eq!(found, expected);
            // An answer that comes too early would be here long before this.
            let early = answer.recv_timeout(Duration::from_millis(100));
            assert_eq!(early, Err(RecvTimeoutError::Timeout));
            drop(delay);
            answer.recv().unwrap();
            system.join().unwrap();
        }
        // The window goes when nobody listens any more.
        drop(news);
        send(window, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK);
        running.join().unwrap();
        // SAFETY: The call only asks for a number.
        #[allow(unsafe_code)]
        let is_there = unsafe { IsWindow(Some(HWND(window as *mut _))) };
        assert!(!is_there.as_bool());
    }
}
