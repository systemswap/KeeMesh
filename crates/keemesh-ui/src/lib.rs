//! User interface of KeeMesh: the pages and components and their binding to
//! the application logic.
//!
//! The user interface contains no domain logic. It shows what the service
//! reports and passes on what the user does.

#![deny(unsafe_code)]

mod desk;
#[cfg(not(target_os = "android"))]
mod front;
mod jobs;
mod presenter;
mod rows;
mod secret_input;
mod system;

/// What the Slint compiler makes of the files in `ui/`.
#[allow(missing_docs, unreachable_pub, unsafe_code, clippy::todo)]
mod generated {
    slint::include_modules!();
}

mod app;
// They use links and rights of files as they are on Linux.
#[cfg(all(test, unix))]
mod tests;

pub use app::App;
pub use system::{LocalTime, System};
