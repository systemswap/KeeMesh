//! A file decides about the lanes of Argon2, but not about the number of
//! threads (KDBX-07).
//!
//! The test counts all threads of its process. It is therefore the only one
//! in its binary.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use keemesh_core::{
    crypto::{Argon2, Argon2Variant, Argon2Version, KdfParams, NoControl},
    kdbx::TransformedKey,
    key::{CompositeKey, PasswordKey},
    secret::SecretText,
};

/// Number of threads of this process.
fn threads() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"));
    line.unwrap().trim().parse().unwrap()
}

#[test]
fn a_thousand_lanes_do_not_start_a_thousand_threads() {
    let password = SecretText::from("Invented test passphrase 3".to_string());
    let key = CompositeKey::new(vec![Box::new(PasswordKey::new(&password))]).unwrap();
    let kdf = KdfParams::Argon2(Argon2 {
        variant: Argon2Variant::Id,
        version: Argon2Version::V13,
        salt: vec![1; 32],
        memory: 64 << 20,
        iterations: 20,
        parallelism: 1024,
        secret_key: None,
        associated_data: None,
    });
    let before = threads();
    let finished = AtomicBool::new(false);
    let most = thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let result = TransformedKey::derive(&kdf, &key, &NoControl);
            finished.store(true, Ordering::Release);
            result
        });
        let mut most = 0;
        while !finished.load(Ordering::Acquire) {
            most = most.max(threads());
            thread::sleep(Duration::from_micros(200));
        }
        worker.join().unwrap().unwrap();
        most
    });
    let cores = thread::available_parallelism().unwrap().get();
    // The thread that waits for the result and the threads that compute.
    let started = most - before;
    assert!(started > 1, "no thread was seen at work");
    assert!(started <= 1 + cores, "{started} threads on {cores} cores");
}
