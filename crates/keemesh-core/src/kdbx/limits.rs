//! Limits against manipulated files (KDBX-07).
//!
//! The values in the outer header are not authenticated before the key is
//! known, and the key is not known before the key derivation they describe
//! has run. Without limits, a file from anybody could make the program use
//! any amount of memory and time.

use crate::{
    crypto::KdfParams,
    error::{Error, Result},
};

/// A cost of the key derivation from which on the user is asked, and one that
/// is never accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Threshold {
    /// From this value on the user has to agree.
    pub confirm_from: u64,
    /// The largest value that is accepted at all.
    pub maximum: u64,
}

/// The limits for opening and saving files.
///
/// The ranges that the specification of the format gives for the parameters
/// of the key derivation apply in addition and cannot be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest file in bytes.
    pub file_size: u64,
    /// Largest unpacked payload in bytes.
    pub payload: u64,
    /// Memory for Argon2 in bytes.
    pub argon2_memory: Threshold,
    /// Iterations of Argon2.
    pub argon2_iterations: Threshold,
    /// Lanes of Argon2.
    pub argon2_parallelism: Threshold,
    /// Rounds of AES-KDF.
    pub aes_kdf_rounds: Threshold,
}

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

impl Limits {
    /// The limits for desktop computers.
    pub const DESKTOP: Limits = Limits {
        file_size: 256 * MIB,
        payload: 512 * MIB,
        argon2_memory: Threshold {
            confirm_from: GIB,
            // The largest value the specification allows.
            maximum: 0x7FFF_FFFF,
        },
        argon2_iterations: Threshold {
            confirm_from: 100,
            maximum: 0xFFFF_FFFF,
        },
        argon2_parallelism: Threshold {
            confirm_from: 65,
            maximum: 1024,
        },
        aes_kdf_rounds: Threshold {
            confirm_from: 100_000_000,
            // The specification gives no range.
            maximum: u64::MAX,
        },
    };

    /// The limits for phones and tablets.
    pub const MOBILE: Limits = Limits {
        file_size: 64 * MIB,
        payload: 128 * MIB,
        argon2_memory: Threshold {
            confirm_from: 256 * MIB,
            maximum: GIB,
        },
        ..Limits::DESKTOP
    };

    /// Checks the cost of a key derivation.
    ///
    /// # Errors
    ///
    /// * [`Error::LimitExceeded`] if a value is never accepted,
    /// * [`Error::ConfirmationNeeded`] with every value the user has to agree
    ///   to and that `confirmed` does not cover.
    pub fn check_kdf(&self, params: &KdfParams, confirmed: &Confirmed) -> Result<()> {
        let costs = match params {
            KdfParams::Aes(params) => {
                vec![(CostKind::AesKdfRounds, params.rounds, self.aes_kdf_rounds)]
            }
            KdfParams::Argon2(params) => vec![
                (CostKind::Argon2Memory, params.memory, self.argon2_memory),
                (
                    CostKind::Argon2Iterations,
                    params.iterations,
                    self.argon2_iterations,
                ),
                (
                    CostKind::Argon2Parallelism,
                    u64::from(params.parallelism),
                    self.argon2_parallelism,
                ),
            ],
        };
        for (kind, value, threshold) in &costs {
            check(LimitKind::Kdf(*kind), *value, threshold.maximum)?;
        }
        let open: Vec<Cost> = costs
            .into_iter()
            .filter(|(_, value, threshold)| *value >= threshold.confirm_from)
            .map(|(kind, value, threshold)| Cost {
                kind,
                value,
                confirm_from: threshold.confirm_from,
            })
            .filter(|cost| !confirmed.covers(cost))
            .collect();
        if open.is_empty() {
            Ok(())
        } else {
            Err(Error::ConfirmationNeeded(open))
        }
    }
}

/// Fails if `value` is larger than `maximum`.
pub(super) fn check(limit: LimitKind, value: u64, maximum: u64) -> Result<()> {
    if value <= maximum {
        Ok(())
    } else {
        Err(Error::LimitExceeded {
            limit,
            value,
            maximum,
        })
    }
}

/// What a limit is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LimitKind {
    /// Size of the file in bytes.
    FileSize,
    /// Size of the unpacked payload in bytes.
    Payload,
    /// Size of a single field or attachment in bytes. The format stores it as
    /// a signed number of 32 bits.
    FieldSize,
    /// Number of fields in a header or of items in a variant dictionary.
    HeaderItems,
    /// A cost of the key derivation.
    Kdf(CostKind),
}

/// The costs of the key derivations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CostKind {
    /// Memory for Argon2 in bytes.
    Argon2Memory,
    /// Iterations of Argon2.
    Argon2Iterations,
    /// Lanes of Argon2.
    Argon2Parallelism,
    /// Rounds of AES-KDF.
    AesKdfRounds,
}

/// A cost that the user has to agree to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost {
    /// What the value is about.
    pub kind: CostKind,
    /// The value in the file.
    pub value: u64,
    /// From this value on the user is asked.
    pub confirm_from: u64,
}

/// The costs the user has agreed to.
///
/// An answer holds for the value that was shown and for smaller ones. If the
/// file is replaced by one that asks for more, the user is asked again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Confirmed(Vec<Cost>);

impl Confirmed {
    /// The user has not agreed to anything.
    #[must_use]
    pub const fn nothing() -> Self {
        Self(Vec::new())
    }

    /// The user has agreed to these values, taken from
    /// [`Error::ConfirmationNeeded`].
    #[must_use]
    pub fn values(costs: Vec<Cost>) -> Self {
        Self(costs)
    }

    fn covers(&self, cost: &Cost) -> bool {
        self.0
            .iter()
            .any(|agreed| agreed.kind == cost.kind && cost.value <= agreed.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{AesKdf, Argon2, Argon2Variant, Argon2Version};

    fn aes(rounds: u64) -> KdfParams {
        KdfParams::Aes(AesKdf {
            salt: [0; 32],
            rounds,
        })
    }

    fn argon2(memory: u64, iterations: u64, parallelism: u32) -> KdfParams {
        KdfParams::Argon2(Argon2 {
            variant: Argon2Variant::Id,
            version: Argon2Version::V13,
            salt: vec![0; 32],
            memory,
            iterations,
            parallelism,
            secret_key: None,
            associated_data: None,
        })
    }

    fn asks(limits: &Limits, params: &KdfParams) -> Vec<(CostKind, u64)> {
        match limits.check_kdf(params, &Confirmed::nothing()) {
            Ok(()) => Vec::new(),
            Err(Error::ConfirmationNeeded(costs)) => {
                costs.iter().map(|cost| (cost.kind, cost.value)).collect()
            }
            Err(other) => panic!("{other}"),
        }
    }

    #[test]
    fn asks_exactly_from_the_thresholds_on() {
        use CostKind::{AesKdfRounds, Argon2Iterations, Argon2Memory, Argon2Parallelism};
        for (limits, memory) in [(Limits::DESKTOP, 1024 * MIB), (Limits::MOBILE, 256 * MIB)] {
            assert_eq!(asks(&limits, &aes(99_999_999)), []);
            assert_eq!(
                asks(&limits, &aes(100_000_000)),
                [(AesKdfRounds, 100_000_000)]
            );
            assert_eq!(asks(&limits, &argon2(memory - 1, 99, 64)), []);
            assert_eq!(
                asks(&limits, &argon2(memory, 1, 1)),
                [(Argon2Memory, memory)]
            );
            assert_eq!(
                asks(&limits, &argon2(MIB, 100, 65)),
                [(Argon2Iterations, 100), (Argon2Parallelism, 65)]
            );
        }
    }

    #[test]
    fn refuses_beyond_the_hard_limits_even_if_confirmed() {
        let everything = Confirmed::values(
            [
                CostKind::Argon2Memory,
                CostKind::Argon2Iterations,
                CostKind::Argon2Parallelism,
                CostKind::AesKdfRounds,
            ]
            .map(|kind| Cost {
                kind,
                value: u64::MAX,
                confirm_from: 0,
            })
            .to_vec(),
        );
        for (limits, maximum) in [(Limits::DESKTOP, (1 << 31) - 1), (Limits::MOBILE, GIB)] {
            let fits = argon2(maximum, u32::MAX.into(), 1024);
            assert_eq!(limits.check_kdf(&fits, &everything), Ok(()));
            assert_eq!(limits.check_kdf(&aes(u64::MAX), &everything), Ok(()));
            let result = limits.check_kdf(&argon2(maximum + 1, 1, 1), &everything);
            assert_eq!(
                result,
                Err(Error::LimitExceeded {
                    limit: LimitKind::Kdf(CostKind::Argon2Memory),
                    value: maximum + 1,
                    maximum,
                })
            );
            let result = limits.check_kdf(&argon2(16 * MIB, 1, 1025), &everything);
            assert_eq!(
                result,
                Err(Error::LimitExceeded {
                    limit: LimitKind::Kdf(CostKind::Argon2Parallelism),
                    value: 1025,
                    maximum: 1024,
                })
            );
        }
    }

    #[test]
    fn an_answer_holds_for_the_value_and_smaller_ones() {
        let limits = Limits::DESKTOP;
        let shown = argon2(GIB + MIB, 200, 1);
        let Err(Error::ConfirmationNeeded(costs)) = limits.check_kdf(&shown, &Confirmed::nothing())
        else {
            panic!("no question");
        };
        let confirmed = Confirmed::values(costs);
        assert_eq!(limits.check_kdf(&shown, &confirmed), Ok(()));
        assert_eq!(limits.check_kdf(&argon2(GIB, 150, 1), &confirmed), Ok(()));
        for more in [
            argon2(GIB + 2 * MIB, 200, 1),
            argon2(GIB, 201, 1),
            argon2(GIB, 200, 65),
            aes(100_000_000),
        ] {
            assert!(matches!(
                limits.check_kdf(&more, &confirmed),
                Err(Error::ConfirmationNeeded(open)) if open.len() == 1
            ));
        }
    }
}
