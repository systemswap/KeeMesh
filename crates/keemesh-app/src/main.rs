//! Entry point of the KeeMesh desktop program.

// The entry point is the one place that talks to the terminal.
#![allow(clippy::print_stdout)]

fn main() {
    println!("KeeMesh {}", env!("CARGO_PKG_VERSION"));
}
