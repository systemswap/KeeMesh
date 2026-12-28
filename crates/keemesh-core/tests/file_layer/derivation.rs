//! Key derivation: limits, confirmation, cancelling, and rare parameters.

use std::sync::Mutex;

use keemesh_core::{
    Error,
    crypto::{Control, KdfParams, NoControl, Progress},
    error::{KdfParameter, KeyFileProblem, ParameterProblem},
    kdbx::{Confirmed, CostKind, LimitKind, Limits, LockedFile, Threshold},
    key::KeyFile,
};

use crate::{
    forge::{self, Forge, Item},
    samples,
    support::{CLASSIC, PASSWORD, default_key, plain, save_plain, unlock},
};

fn with_kdf(kdf: Vec<Item>) -> Forge {
    Forge {
        kdf,
        ..Forge::default()
    }
}

/// A file that claims these parameters without really using them.
fn claiming(kdf: &[Item]) -> Vec<u8> {
    Forge {
        claimed: vec![(11, forge::write_dictionary(kdf))],
        ..Forge::default()
    }
    .file(CLASSIC, PASSWORD)
}

fn argon2(memory: u64, iterations: u64, lanes: u32) -> Vec<Item> {
    forge::kdf_argon2(forge::KDF_ARGON2ID, memory, iterations, lanes, 0x13)
}

/// What the check says before any derivation.
fn check(data: &[u8], limits: &Limits) -> Result<(), Error> {
    LockedFile::read(data, limits)?.check(&Confirmed::nothing())
}

const MIB: u64 = 1 << 20;

#[test]
fn hostile_costs_end_before_the_derivation_starts() {
    let range = |parameter| Error::KdfParameter {
        parameter,
        problem: ParameterProblem::OutOfRange,
    };
    use KdfParameter::{Iterations, Memory, Parallelism};
    for (kdf, error) in [
        (argon2(0, 1, 1), range(Memory)),
        (argon2(8191, 1, 1), range(Memory)),
        (argon2(1 << 31, 1, 1), range(Memory)),
        (argon2(1 << 42, 1, 1), range(Memory)),
        // Cut to 32 bits, these two would look harmless.
        (argon2((1 << 42) + MIB, 1, 1), range(Memory)),
        (argon2(MIB, (1 << 32) + 1, 1), range(Iterations)),
        (argon2(u64::MAX, 1, 1), range(Memory)),
        (argon2(MIB, 0, 1), range(Iterations)),
        (argon2(MIB, u64::MAX, 1), range(Iterations)),
        (argon2(MIB, 1, 0), range(Parallelism)),
        (argon2(MIB, 1, 1 << 24), range(Parallelism)),
        (argon2(MIB, 1, u32::MAX), range(Parallelism)),
        (
            argon2(MIB, 1, 129),
            Error::KdfParameter {
                parameter: Memory,
                problem: ParameterProblem::NotSupported,
            },
        ),
        (
            argon2(16 * MIB, 1, 1025),
            Error::LimitExceeded {
                limit: LimitKind::Kdf(CostKind::Argon2Parallelism),
                value: 1025,
                maximum: 1024,
            },
        ),
    ] {
        for limits in [Limits::DESKTOP, Limits::MOBILE] {
            assert_eq!(check(&claiming(&kdf), &limits), Err(error.clone()));
        }
    }
    let large = claiming(&argon2(1025 * MIB, 1, 1));
    assert_eq!(
        check(&large, &Limits::MOBILE),
        Err(Error::LimitExceeded {
            limit: LimitKind::Kdf(CostKind::Argon2Memory),
            value: 1025 * MIB,
            maximum: 1024 * MIB,
        })
    );
    assert_eq!(
        check(&large, &Limits::DESKTOP).unwrap_err().code(),
        "confirmation-needed"
    );
}

/// `unlock` itself never starts an expensive derivation without an answer.
#[test]
fn an_expensive_file_asks_first_and_opens_after_the_answer() {
    let limits = Limits {
        argon2_memory: Threshold {
            confirm_from: MIB,
            maximum: 4 * MIB,
        },
        argon2_iterations: Threshold {
            confirm_from: 3,
            maximum: 10,
        },
        ..Limits::DESKTOP
    };
    let data = with_kdf(argon2(2 * MIB, 3, 2)).file(CLASSIC, PASSWORD);
    let locked = LockedFile::read(&data, &limits).unwrap();
    let unlock = |confirmed: &Confirmed| {
        locked
            .unlock(&default_key().composite(), confirmed, &NoControl)
            .map(|(file, _)| file)
    };
    let Err(Error::ConfirmationNeeded(costs)) = unlock(&Confirmed::nothing()) else {
        panic!("no question");
    };
    let shown: Vec<_> = costs.iter().map(|cost| (cost.kind, cost.value)).collect();
    assert_eq!(
        shown,
        [
            (CostKind::Argon2Memory, 2 * MIB),
            (CostKind::Argon2Iterations, 3)
        ]
    );
    // One answer is not enough for two questions.
    let half = Confirmed::values(costs[..1].to_vec());
    let Err(Error::ConfirmationNeeded(open)) = unlock(&half) else {
        panic!("no question");
    };
    assert_eq!(open, costs[1..]);
    assert!(unlock(&Confirmed::values(costs)).is_ok());
}

/// Memory and iterations that are harmless each for itself can still take
/// minutes together.
#[test]
fn much_work_asks_first_even_if_no_single_value_is_large() {
    let limits = Limits {
        argon2_work: Threshold {
            confirm_from: 6 * MIB,
            maximum: u64::MAX,
        },
        ..Limits::DESKTOP
    };
    let ask = |iterations, confirmed: &Confirmed| {
        let data = with_kdf(argon2(2 * MIB, iterations, 2)).file(CLASSIC, PASSWORD);
        let locked = LockedFile::read(&data, &limits).unwrap();
        locked
            .unlock(&default_key().composite(), confirmed, &NoControl)
            .map(|_| ())
    };
    assert_eq!(ask(2, &Confirmed::nothing()), Ok(()));
    let Err(Error::ConfirmationNeeded(costs)) = ask(3, &Confirmed::nothing()) else {
        panic!("no question");
    };
    let shown: Vec<_> = costs.iter().map(|cost| (cost.kind, cost.value)).collect();
    assert_eq!(shown, [(CostKind::Argon2Work, 6 * MIB)]);
    assert_eq!(ask(3, &Confirmed::values(costs)), Ok(()));
}

#[test]
fn rounds_of_version_3_1_ask_as_well() {
    let claimed = |rounds: u64| {
        let forge = Forge {
            claimed: vec![(6, rounds.to_le_bytes().to_vec())],
            ..Forge::version_3_1()
        };
        check(&forge.file(CLASSIC, PASSWORD), &Limits::DESKTOP)
    };
    assert_eq!(claimed(99_999_999), Ok(()));
    for rounds in [100_000_000, 1 << 32, u64::MAX] {
        assert_eq!(claimed(rounds).unwrap_err().code(), "confirmation-needed");
    }
}

/// `K` and `A` of Argon2 change the key. No program writes them, but a file
/// that has them opens and keeps them.
#[test]
fn secret_key_and_associated_data_of_argon2() {
    let mut kdf = argon2(MIB, 1, 1);
    kdf.push((0x42, "K".into(), b"a secret key".to_vec()));
    kdf.push((0x42, "A".into(), b"associated data".to_vec()));
    let data = with_kdf(kdf).file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let saved = save_plain(&plain(&file), &file.settings, &key).unwrap();
    assert_eq!(forge::read(&saved, PASSWORD).major, 4);
    let (again, _) = unlock(&saved, &default_key()).unwrap();
    assert_eq!(again.settings.kdf, file.settings.kdf);
    assert!(matches!(&file.settings.kdf, KdfParams::Argon2(params)
        if params.secret_key.as_deref() == Some(b"a secret key")
            && params.associated_data.as_deref() == Some(b"associated data")));
}

#[test]
fn the_second_identifier_of_aes_kdf_is_read_and_replaced() {
    let data = with_kdf(forge::kdf_aes(forge::KDF_AES_OTHER, 50)).file(CLASSIC, PASSWORD);
    let (file, key) = unlock(&data, &default_key()).unwrap();
    let saved = save_plain(&plain(&file), &file.settings, &key).unwrap();
    let dictionary = forge::read(&saved, PASSWORD).outer_field(11).to_vec();
    let items = forge::read_dictionary(&dictionary);
    assert!(items.contains(&(0x42, "$UUID".into(), forge::KDF_AES.to_vec())));
}

/// Writes down the progress and cancels after some reports.
struct Recorder {
    reports: Mutex<Vec<Progress>>,
    cancel_after: usize,
}

impl Control for Recorder {
    fn is_cancelled(&self) -> bool {
        self.reports.lock().unwrap().len() >= self.cancel_after
    }

    fn progress(&self, progress: Progress) {
        self.reports.lock().unwrap().push(progress);
    }
}

#[test]
fn a_derivation_shows_progress_and_can_be_cancelled() {
    let rounds = 1_000_000;
    let data = with_kdf(forge::kdf_aes(forge::KDF_AES, rounds)).file(CLASSIC, PASSWORD);
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let run = |cancel_after| {
        let control = Recorder {
            reports: Mutex::default(),
            cancel_after,
        };
        let result = locked.unlock(&default_key().composite(), &Confirmed::nothing(), &control);
        (result.map(|_| ()), control.reports.into_inner().unwrap())
    };
    let (result, reports) = run(usize::MAX);
    assert_eq!(result, Ok(()));
    assert!(reports.len() > 10);
    let last = reports.last();
    let done = Progress::Rounds {
        done: rounds,
        total: rounds,
    };
    assert_eq!(last, Some(&done));
    let (result, reports) = run(3);
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(reports.len(), 3);
}

/// The key file of the corpus with a hash that does not fit is an error of
/// its own and not just a wrong key.
#[test]
fn a_damaged_key_file_is_reported_as_such() {
    let bad = samples::key_file("xml-v2-wrong-hash.keyfile");
    assert_eq!(
        KeyFile::parse(&bad).err(),
        Some(Error::KeyFile(KeyFileProblem::HashMismatch))
    );
    assert!(KeyFile::parse(&samples::key_file("xml-v2.keyfile")).is_ok());
}
