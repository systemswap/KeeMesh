//! Interfaces of KeeMesh to the operating system: keystore, biometrics,
//! clipboard, network state, lock signals, screen protection, file picker,
//! storage locations, system language and permissions.
//!
//! Every capability is a trait with one implementation per platform and a
//! test double. Calls into the operating system are the only place besides
//! the entry points where `unsafe` is allowed, each time with a comment that
//! explains why it is sound.
