//! Brings the window to the front when the program was started once more
//! (CFG-06).
//!
//! What is possible depends on the desktop. With X11, a program may bring its
//! window to the front itself. Windows lets it do so because the further start
//! has passed on its right to that. With Wayland, only the desktop does that, and
//! only for somebody who shows the mark that it has given to the further
//! start. The window library hands such a mark on only for a new window.
//! Therefore the window is closed and opened again, with everything that is in
//! it: Slint keeps the state of the window apart from the one of the desktop.

use keemesh_platform::StartMark;
use slint::{
    ComponentHandle,
    winit_030::{
        WinitWindowAccessor, invoke_from_active_event_loop, winit::event_loop::ActiveEventLoop,
    },
};

use crate::generated::MainWindow;

/// Brings the window to the front as soon as the event loop is free. `mark` is
/// what the desktop has given to the further start.
///
/// Where the desktop does not allow it, the user is told that the window waits.
pub(crate) fn bring_to_front(window: &MainWindow, mark: Option<StartMark>) {
    let window = window.as_weak();
    // Not at once: whoever calls this works on the state that the window shows,
    // and closing the window calls back. Without an event loop there is no
    // window that could be behind another one.
    let _ = invoke_from_active_event_loop(move |event_loop| {
        if let Some(window) = window.upgrade() {
            come(event_loop, &window, mark);
        }
    });
}

#[cfg(target_os = "linux")]
fn come(event_loop: &ActiveEventLoop, window: &MainWindow, mark: Option<StartMark>) {
    use slint::winit_030::winit::platform::wayland::ActiveEventLoopExtWayland;

    if event_loop.is_wayland() {
        linux::come_with_wayland(window, mark);
    } else {
        ask_for_the_front(window);
        if let Some(mark) = mark {
            linux::end_start_notice(event_loop, &mark);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn come(_: &ActiveEventLoop, window: &MainWindow, _: Option<StartMark>) {
    ask_for_the_front(window);
}

/// Shows the window if it is minimised, and gives it the keyboard.
fn ask_for_the_front(window: &MainWindow) {
    window.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
}

#[cfg(target_os = "linux")]
mod linux {
    use keemesh_platform::StartMark;
    use slint::{
        ComponentHandle, LogicalSize, PlatformError,
        platform::WindowEvent,
        winit_030::{
            WinitWindowAccessor,
            winit::{
                dpi,
                event_loop::ActiveEventLoop,
                platform::startup_notify::{
                    WindowAttributesExtStartupNotify, set_activation_token_env,
                },
                window::{ActivationToken, UserAttentionType, WindowAttributes},
            },
        },
    };

    use crate::generated::{MainWindow, Metrics};

    fn token(mark: &StartMark) -> ActivationToken {
        ActivationToken::from_raw(mark.as_str().to_owned())
    }

    pub(super) fn come_with_wayland(window: &MainWindow, mark: Option<StartMark>) {
        let has_focus = window
            .window()
            .with_winit_window(|window| window.has_focus());
        if has_focus == Some(true) {
            return;
        }
        match mark {
            // An error would leave the window where it is, and the program has
            // done what it was asked for all the same.
            Some(mark) => drop(open_again(window, &mark)),
            None => {
                window.window().with_winit_window(|window| {
                    window.request_user_attention(Some(UserAttentionType::Informational));
                });
            }
        }
    }

    /// Closes the window and opens it again with the mark.
    ///
    /// The new window knows nothing of the old one. Slint gives it the title,
    /// the icon and the content; the rest is done here. Where the window was
    /// is up to the desktop.
    fn open_again(main: &MainWindow, mark: &StartMark) -> Result<(), PlatformError> {
        let window = main.window();
        let (is_maximized, is_fullscreen) = (window.is_maximized(), window.is_fullscreen());
        let size = if is_maximized || is_fullscreen {
            // Only the desktop knows which size the window had before. This one
            // counts when the user makes it smaller again.
            let metrics = main.global::<Metrics>();
            LogicalSize::new(
                metrics.get_window_usual_width(),
                metrics.get_window_usual_height(),
            )
        } else {
            window.size().to_logical(window.scale_factor())
        };
        // The desktop tells nothing about a window that is gone. Without this,
        // Slint would take the new window for one that has the keyboard
        // already, and the caret would not come back.
        window.dispatch_event_with_result(WindowEvent::PointerExited)?;
        window.dispatch_event_with_result(WindowEvent::WindowActiveChanged(false))?;
        window.hide()?;

        window.set_size(size);
        // These states reach the new window only when they change.
        if is_maximized {
            window.set_maximized(false);
            window.set_maximized(true);
        }
        if is_fullscreen {
            window.set_fullscreen(false);
            window.set_fullscreen(true);
        }
        // The only way to give the mark to a window of Slint. It is taken out
        // of the environment again when the window is created.
        set_activation_token_env(token(mark));
        window.show()?;
        keep_least_size(main);
        Ok(())
    }

    /// Slint gives the smallest size to the window only when it changes. The new
    /// window gets it here, as soon as it is there.
    fn keep_least_size(main: &MainWindow) {
        let metrics = main.global::<Metrics>();
        let least = dpi::LogicalSize::new(
            metrics.get_window_least_width(),
            metrics.get_window_least_height(),
        );
        let main = main.as_weak();
        let wait = async move {
            let Some(main) = main.upgrade() else { return };
            if let Ok(window) = main.window().winit_window().await {
                window.set_min_inner_size(Some(least));
            }
        };
        // It is called by the event loop, so there is one.
        let _ = slint::spawn_local(wait);
    }

    /// Tells the desktop that the further start has come to its end. Otherwise
    /// it would go on showing for a while that a program is being started.
    ///
    /// The window library does that for a window that is created with the mark.
    /// This one is never seen.
    pub(super) fn end_start_notice(event_loop: &ActiveEventLoop, mark: &StartMark) {
        let attributes = WindowAttributes::default()
            .with_visible(false)
            .with_activation_token(token(mark));
        let _ = event_loop.create_window(attributes);
    }
}
