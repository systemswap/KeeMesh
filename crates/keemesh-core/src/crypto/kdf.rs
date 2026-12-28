//! The key derivations: they make every guess of a password expensive.

use core::fmt;

use super::{aes_kdf, argon2_kdf, random_bytes};
use crate::{
    error::{Error, KdfParameter, ParameterProblem, Result},
    memory::copy_of,
    secret::SecretKey,
};

/// Size of a new salt in bytes, as the format recommends it.
const SALT_LEN: usize = 32;

/// How far a key derivation has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Progress {
    /// The derivation runs, but cannot say how far it is. This is the case
    /// for Argon2, see [`derive_key`].
    Running,
    /// Rounds done and rounds in total.
    Rounds {
        /// Rounds done.
        done: u64,
        /// Rounds in total.
        total: u64,
    },
}

/// The connection to a running key derivation (KDBX-07).
///
/// Both functions are called on the thread that runs the derivation.
pub trait Control {
    /// Whether the user has cancelled.
    fn is_cancelled(&self) -> bool;

    /// Tells how far the derivation has come.
    fn progress(&self, progress: Progress);
}

/// A [`Control`] that never cancels and shows no progress.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoControl;

impl Control for NoControl {
    fn is_cancelled(&self) -> bool {
        false
    }

    fn progress(&self, _: Progress) {}
}

/// A key derivation with its salt and its cost (KDBX-03).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KdfParams {
    /// AES-KDF, the only one in KDBX 3.1.
    Aes(AesKdf),
    /// Argon2 (RFC 9106).
    Argon2(Argon2),
}

/// The parameters of AES-KDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AesKdf {
    /// The salt. It serves as the key of the cipher.
    pub salt: [u8; 32],
    /// How many times the key is encrypted.
    pub rounds: u64,
}

/// The parameters of Argon2.
#[derive(Clone, PartialEq, Eq)]
pub struct Argon2 {
    /// Argon2d or Argon2id.
    pub variant: Argon2Variant,
    /// Version of the algorithm.
    pub version: Argon2Version,
    /// The salt, at least 8 bytes.
    pub salt: Vec<u8>,
    /// Memory in bytes, from 8192 to 2³¹ - 1. Less than 8 KiB for every lane
    /// is allowed by the format but not supported by this program.
    /// Argon2 counts in KiB; a rest is ignored but kept in the file.
    pub memory: u64,
    /// Passes over the memory, from 1 to 2³² - 1.
    pub iterations: u64,
    /// Number of lanes, from 1 to 2²⁴ - 1. The result depends on it; the
    /// number of threads that share the work does not matter.
    pub parallelism: u32,
    /// The optional secret key `K` of Argon2. No program offers a setting
    /// for it, but the format has a place for it.
    pub secret_key: Option<Vec<u8>>,
    /// The optional associated data `A` of Argon2, at most 32 bytes.
    pub associated_data: Option<Vec<u8>>,
}

/// The variants of Argon2 that KDBX knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Argon2Variant {
    /// Argon2d.
    D,
    /// Argon2id.
    Id,
}

/// The versions of Argon2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Argon2Version {
    /// Version 1.0 (`0x10`).
    V10,
    /// Version 1.3 (`0x13`), the one of RFC 9106.
    V13,
}

impl Argon2Version {
    /// The number in the file.
    #[must_use]
    pub fn number(self) -> u32 {
        match self {
            Argon2Version::V10 => 0x10,
            Argon2Version::V13 => 0x13,
        }
    }

    /// The version with this number, or `None` if there is none.
    #[must_use]
    pub fn from_number(number: u32) -> Option<Self> {
        match number {
            0x10 => Some(Argon2Version::V10),
            0x13 => Some(Argon2Version::V13),
            _ => None,
        }
    }
}

impl fmt::Debug for Argon2 {
    /// Shows everything except the content of `K` and `A`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Argon2")
            .field("variant", &self.variant)
            .field("version", &self.version)
            .field("salt", &self.salt)
            .field("memory", &self.memory)
            .field("iterations", &self.iterations)
            .field("parallelism", &self.parallelism)
            .field("has_secret_key", &self.secret_key.is_some())
            .field("has_associated_data", &self.associated_data.is_some())
            .finish()
    }
}

impl KdfParams {
    /// The salt.
    #[must_use]
    pub fn salt(&self) -> &[u8] {
        match self {
            KdfParams::Aes(params) => &params.salt,
            KdfParams::Argon2(params) => &params.salt,
        }
    }

    /// A copy. The salt and the optional values can have hundreds of MiB.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(crate) fn copy(&self) -> Result<Self> {
        let optional = |data: &Option<Vec<u8>>| data.as_deref().map(copy_of).transpose();
        Ok(match self {
            KdfParams::Aes(params) => KdfParams::Aes(params.clone()),
            KdfParams::Argon2(params) => KdfParams::Argon2(Argon2 {
                salt: copy_of(&params.salt)?,
                secret_key: optional(&params.secret_key)?,
                associated_data: optional(&params.associated_data)?,
                ..*params
            }),
        })
    }

    /// The same key derivation with a new random salt.
    ///
    /// # Errors
    ///
    /// [`Error::NoRandomNumbers`] if the operating system gives none, and
    /// [`Error::OutOfMemory`].
    pub fn with_new_salt(&self) -> Result<Self> {
        let salt = random_bytes::<SALT_LEN>()?;
        let mut params = self.copy()?;
        match &mut params {
            KdfParams::Aes(params) => params.salt = salt,
            KdfParams::Argon2(params) => params.salt = salt.to_vec(),
        }
        Ok(params)
    }

    /// Whether nothing but the salt is different.
    pub(crate) fn is_same_apart_from_salt(&self, other: &Self) -> bool {
        let mut other = other.clone();
        match (self, &mut other) {
            (KdfParams::Aes(own), KdfParams::Aes(other)) => other.salt = own.salt,
            (KdfParams::Argon2(own), KdfParams::Argon2(other)) => {
                other.salt.clone_from(&own.salt);
            }
            (KdfParams::Aes(_), KdfParams::Argon2(_))
            | (KdfParams::Argon2(_), KdfParams::Aes(_)) => return false,
        }
        *self == other
    }

    /// Checks that every value lies in the range that the specification of
    /// the format gives and that this program can compute the key. This says
    /// nothing about the cost, see [`crate::kdbx::Limits`].
    ///
    /// # Errors
    ///
    /// [`Error::KdfParameter`] with the parameter.
    pub fn validate(&self) -> Result<()> {
        match self {
            KdfParams::Aes(_) => Ok(()),
            KdfParams::Argon2(params) => params.validate(),
        }
    }
}

impl Argon2 {
    fn validate(&self) -> Result<()> {
        let check = |ok: bool, parameter, problem| {
            if ok {
                Ok(())
            } else {
                Err(Error::KdfParameter { parameter, problem })
            }
        };
        let range = ParameterProblem::OutOfRange;
        let lanes = u64::from(self.parallelism);
        check(
            (8..=0x3FFF_FFFF).contains(&self.salt.len()),
            KdfParameter::Salt,
            range,
        )?;
        check(
            (1..=u64::from(u32::MAX)).contains(&self.iterations),
            KdfParameter::Iterations,
            range,
        )?;
        check(
            (1..=0x00FF_FFFF).contains(&self.parallelism),
            KdfParameter::Parallelism,
            range,
        )?;
        check(
            (8192..=0x7FFF_FFFF).contains(&self.memory),
            KdfParameter::Memory,
            range,
        )?;
        // The format gives memory and lanes as independent ranges, so less
        // than eight blocks of 1 KiB for every lane is allowed. The library
        // refuses it, as RFC 9106 (section 3.1) does, and the key cannot be
        // computed. Sensible settings never come near it: with 1 MiB it takes
        // more than 128 lanes.
        check(
            self.memory / 1024 >= lanes * 8,
            KdfParameter::Memory,
            ParameterProblem::NotSupported,
        )?;
        // The library takes no more associated data than this. To cut it off
        // would give another key without a word.
        check(
            self.associated_data
                .as_ref()
                .is_none_or(|data| data.len() <= argon2_kdf::MAX_ASSOCIATED_DATA),
            KdfParameter::AssociatedData,
            ParameterProblem::NotSupported,
        )
    }
}

/// Derives the transformed key from the composite key.
///
/// The parameters are used as they are. Whoever takes them from a file checks
/// them against the limits first; [`crate::kdbx::LockedFile`] does so.
///
/// AES-KDF shows its progress and looks at regular intervals whether it was
/// cancelled. **Argon2 can do neither while it runs**: the library has no
/// place to hook into, so it reports [`Progress::Running`] once, and a
/// cancellation takes effect before it starts or after it has ended. In that
/// case the result is thrown away. A caller that wants to react at once runs
/// the derivation on a thread of its own and stops waiting for it.
///
/// Argon2 shares the work of the lanes among at most as many threads as the
/// machine has cores, whatever number of lanes the file asks for.
///
/// # Errors
///
/// * [`Error::Cancelled`] if the caller has cancelled,
/// * [`Error::KdfParameter`] if a parameter is outside its range,
/// * [`Error::OutOfMemory`] if the memory or the threads for Argon2 are not
///   available.
pub fn derive_key(
    params: &KdfParams,
    composite: &SecretKey<32>,
    control: &dyn Control,
) -> Result<SecretKey<32>> {
    params.validate()?;
    if control.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let key = match params {
        KdfParams::Aes(params) => aes_kdf::derive(params, composite, control)?,
        KdfParams::Argon2(params) => {
            control.progress(Progress::Running);
            argon2_kdf::derive(params, composite)?
        }
    };
    if control.is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argon2() -> Argon2 {
        Argon2 {
            variant: Argon2Variant::Id,
            version: Argon2Version::V13,
            salt: vec![2; 32],
            memory: 8192,
            iterations: 1,
            parallelism: 1,
            secret_key: None,
            associated_data: None,
        }
    }

    fn problem(params: Argon2) -> Option<(KdfParameter, ParameterProblem)> {
        match KdfParams::Argon2(params).validate() {
            Ok(()) => None,
            Err(Error::KdfParameter { parameter, problem }) => Some((parameter, problem)),
            Err(other) => panic!("{other}"),
        }
    }

    #[test]
    fn ranges_of_argon2() {
        use KdfParameter::{AssociatedData, Iterations, Memory, Parallelism, Salt};
        use ParameterProblem::{NotSupported, OutOfRange};
        assert_eq!(problem(argon2()), None);
        let changed = |change: fn(&mut Argon2)| {
            let mut params = argon2();
            change(&mut params);
            problem(params)
        };
        assert_eq!(changed(|p| p.salt = vec![1; 7]), Some((Salt, OutOfRange)));
        assert_eq!(changed(|p| p.salt = vec![1; 8]), None);
        assert_eq!(
            changed(|p| p.iterations = 0),
            Some((Iterations, OutOfRange))
        );
        assert_eq!(changed(|p| p.iterations = u32::MAX.into()), None);
        // One more than 32 bits: cutting the value would make it 1.
        assert_eq!(
            changed(|p| p.iterations = (1 << 32) + 1),
            Some((Iterations, OutOfRange))
        );
        assert_eq!(
            changed(|p| p.parallelism = 0),
            Some((Parallelism, OutOfRange))
        );
        assert_eq!(
            changed(|p| p.parallelism = 1 << 24),
            Some((Parallelism, OutOfRange))
        );
        assert_eq!(changed(|p| p.memory = 8191), Some((Memory, OutOfRange)));
        assert_eq!(changed(|p| p.memory = 0x7FFF_FFFF), None);
        assert_eq!(
            changed(|p| p.memory = 0x8000_0000),
            Some((Memory, OutOfRange))
        );
        assert_eq!(
            changed(|p| p.memory = (1 << 42) + (1 << 20)),
            Some((Memory, OutOfRange))
        );
        assert_eq!(changed(|p| p.memory = u64::MAX), Some((Memory, OutOfRange)));
        assert_eq!(changed(|p| p.associated_data = Some(vec![1; 32])), None);
        assert_eq!(
            changed(|p| p.associated_data = Some(vec![1; 33])),
            Some((AssociatedData, NotSupported))
        );
    }

    /// The format allows these values, but the library cannot compute them.
    /// The user is not told that the file breaks the format.
    #[test]
    fn too_little_memory_for_the_lanes_is_not_supported() {
        let with = |memory, parallelism| {
            problem(Argon2 {
                memory,
                parallelism,
                ..argon2()
            })
        };
        let not_supported = Some((KdfParameter::Memory, ParameterProblem::NotSupported));
        assert_eq!(with(8192, 1), None);
        assert_eq!(with(8192, 2), not_supported);
        assert_eq!(with(16_383, 2), not_supported);
        assert_eq!(with(16_384, 2), None);
        assert_eq!(with(1 << 20, 128), None);
        assert_eq!(with(1 << 20, 129), not_supported);
        assert_eq!(with(0x7FFF_FFFF, 0x00FF_FFFF), not_supported);
    }

    #[test]
    fn a_new_salt_changes_nothing_else() {
        for params in [
            KdfParams::Argon2(argon2()),
            KdfParams::Aes(AesKdf {
                salt: [1; 32],
                rounds: 5,
            }),
        ] {
            let mut renewed = params.with_new_salt().unwrap();
            assert_ne!(renewed.salt(), params.salt());
            assert_eq!(renewed.salt().len(), 32);
            match (&mut renewed, &params) {
                (KdfParams::Aes(a), KdfParams::Aes(b)) => a.salt = b.salt,
                (KdfParams::Argon2(a), KdfParams::Argon2(b)) => a.salt.clone_from(&b.salt),
                _ => panic!("another key derivation"),
            }
            assert_eq!(renewed, params);
        }
    }

    #[test]
    fn debug_output_hides_the_secret_key() {
        let params = Argon2 {
            secret_key: Some(vec![211; 4]),
            associated_data: Some(vec![212; 4]),
            ..argon2()
        };
        let shown = format!("{:?}", KdfParams::Argon2(params));
        assert!(!shown.contains("211") && !shown.contains("212"), "{shown}");
        assert!(shown.contains("has_secret_key: true"), "{shown}");
    }
}
