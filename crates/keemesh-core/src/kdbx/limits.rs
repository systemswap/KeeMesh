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
    /// Largest memory for the content after it has been read, in bytes. The
    /// value is compared with an estimate. An empty element takes a few bytes
    /// in the document and hundreds in memory, so the size of the payload
    /// alone does not bound it.
    pub content: u64,
    /// Memory for Argon2 in bytes.
    pub argon2_memory: Threshold,
    /// Iterations of Argon2.
    pub argon2_iterations: Threshold,
    /// The whole work of Argon2: memory in bytes times iterations. It decides
    /// about the time. Memory and iterations can each stay below their own
    /// threshold while the derivation takes minutes, and Argon2 cannot be
    /// stopped once it runs.
    pub argon2_work: Threshold,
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
        content: GIB,
        argon2_memory: Threshold {
            confirm_from: GIB,
            // The largest value the specification allows.
            maximum: 0x7FFF_FFFF,
        },
        argon2_iterations: Threshold {
            confirm_from: 100,
            maximum: 0xFFFF_FFFF,
        },
        argon2_work: Threshold {
            confirm_from: 32 * GIB,
            // Memory and iterations have a maximum of their own.
            maximum: u64::MAX,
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
        content: 256 * MIB,
        argon2_memory: Threshold {
            confirm_from: 256 * MIB,
            maximum: GIB,
        },
        argon2_work: Threshold {
            confirm_from: 8 * GIB,
            maximum: u64::MAX,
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
                    CostKind::Argon2Work,
                    // A product that does not fit is beyond every threshold.
                    params.memory.saturating_mul(params.iterations),
                    self.argon2_work,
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

/// Most elements of a document inside each other. The parser keeps the names
/// of all open elements, so without a limit a document of nothing but start
/// tags would take several times its size in memory.
pub(crate) const MAX_ELEMENT_DEPTH: u64 = 1024;

/// Longest name of an element in bytes. No program needs a hundredth of it.
const MAX_NAME: usize = 1 << 16;

/// Fails if a tag with a name that is too long begins here.
///
/// The parser copies every name, and it ends the program if there is no memory
/// for the copy. That must not depend on the file, so this is asked before
/// the parser goes on.
pub(crate) fn check_tag_name(document: &[u8]) -> Result<()> {
    let Some(tag) = document.strip_prefix(b"<") else {
        return Ok(());
    };
    // Not in comments and the like: they are not copied and can be long.
    if matches!(tag.first(), Some(b'!' | b'?')) {
        return Ok(());
    }
    let tag = tag.strip_prefix(b"/").unwrap_or(tag);
    let mut name = tag.iter().take(MAX_NAME.saturating_add(1));
    let len = name.position(|byte| matches!(byte, b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n'));
    if len.is_none() && tag.len() > MAX_NAME {
        return Err(Error::LimitExceeded {
            limit: LimitKind::NameLength,
            value: MAX_NAME.saturating_add(1) as u64,
            maximum: MAX_NAME as u64,
        });
    }
    Ok(())
}

/// Fails if `value` is larger than `maximum`.
pub(crate) fn check(limit: LimitKind, value: u64, maximum: u64) -> Result<()> {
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
    /// Memory for the content after it has been read, in bytes.
    Content,
    /// Number of groups inside each other.
    GroupDepth,
    /// Number of elements of the document inside each other.
    ElementDepth,
    /// Length of the name of an element of the document in bytes. The value
    /// that is reported is the first one that is too large.
    NameLength,
}

/// The costs of the key derivations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CostKind {
    /// Memory for Argon2 in bytes.
    Argon2Memory,
    /// Iterations of Argon2.
    Argon2Iterations,
    /// Memory in bytes times iterations of Argon2.
    Argon2Work,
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
        use CostKind::{
            AesKdfRounds, Argon2Iterations, Argon2Memory, Argon2Parallelism, Argon2Work,
        };
        for (limits, memory) in [(Limits::DESKTOP, 1024 * MIB), (Limits::MOBILE, 256 * MIB)] {
            assert_eq!(asks(&limits, &aes(99_999_999)), []);
            assert_eq!(
                asks(&limits, &aes(100_000_000)),
                [(AesKdfRounds, 100_000_000)]
            );
            assert_eq!(asks(&limits, &argon2(memory - 1, 31, 64)), []);
            assert_eq!(asks(&limits, &argon2(MIB, 99, 64)), []);
            assert_eq!(
                asks(&limits, &argon2(memory, 1, 1)),
                [(Argon2Memory, memory)]
            );
            assert_eq!(
                asks(&limits, &argon2(MIB, 100, 65)),
                [(Argon2Iterations, 100), (Argon2Parallelism, 65)]
            );
            // Memory and iterations are both below their own thresholds. Each
            // factor is raised by the smallest step over the border.
            let work = 32 * memory;
            let half = memory / 2;
            assert_eq!(asks(&limits, &argon2(half - 1, 64, 1)), []);
            assert_eq!(asks(&limits, &argon2(half, 63, 1)), []);
            assert_eq!(asks(&limits, &argon2(half, 64, 1)), [(Argon2Work, work)]);
            assert_eq!(
                asks(&limits, &argon2(half, 65, 1)),
                [(Argon2Work, work + half)]
            );
        }
        assert_eq!(Limits::DESKTOP.argon2_work.confirm_from, 32 << 30);
        assert_eq!(Limits::MOBILE.argon2_work.confirm_from, 8 << 30);
    }

    /// Values from a file are checked against their ranges only later. A
    /// product that does not fit into 64 bits must not look small.
    #[test]
    fn a_product_that_does_not_fit_counts_as_the_largest() {
        let limits = Limits {
            argon2_memory: Threshold {
                confirm_from: u64::MAX,
                maximum: u64::MAX,
            },
            argon2_iterations: Threshold {
                confirm_from: u64::MAX,
                maximum: u64::MAX,
            },
            ..Limits::DESKTOP
        };
        for (memory, iterations) in [(1 << 32, 1 << 32), (u64::MAX - 1, 2), (3, u64::MAX / 2)] {
            assert_eq!(
                asks(&limits, &argon2(memory, iterations, 1)),
                [(CostKind::Argon2Work, u64::MAX)]
            );
        }
    }

    #[test]
    fn refuses_beyond_the_hard_limits_even_if_confirmed() {
        let everything = Confirmed::values(
            [
                CostKind::Argon2Memory,
                CostKind::Argon2Iterations,
                CostKind::Argon2Work,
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
        use CostKind::{
            AesKdfRounds, Argon2Iterations, Argon2Memory, Argon2Parallelism, Argon2Work,
        };
        for (more, asked) in [
            (argon2(GIB + 2 * MIB, 199, 1), vec![Argon2Memory]),
            (argon2(GIB, 201, 1), vec![Argon2Iterations, Argon2Work]),
            (argon2(GIB, 200, 65), vec![Argon2Parallelism]),
            (aes(100_000_000), vec![AesKdfRounds]),
        ] {
            let Err(Error::ConfirmationNeeded(open)) = limits.check_kdf(&more, &confirmed) else {
                panic!("no question");
            };
            let open: Vec<CostKind> = open.iter().map(|cost| cost.kind).collect();
            assert_eq!(open, asked);
        }
    }

    /// Whoever agrees to the work alone has agreed to exactly this value.
    #[test]
    fn the_work_can_be_confirmed() {
        for limits in [Limits::DESKTOP, Limits::MOBILE] {
            let half = limits.argon2_memory.confirm_from / 2;
            let shown = argon2(half, 64, 1);
            let Err(Error::ConfirmationNeeded(costs)) =
                limits.check_kdf(&shown, &Confirmed::nothing())
            else {
                panic!("no question");
            };
            let [cost] = costs[..] else {
                panic!("{costs:?}")
            };
            assert_eq!(cost.confirm_from, limits.argon2_work.confirm_from);
            let confirmed = Confirmed::values(costs);
            assert_eq!(limits.check_kdf(&shown, &confirmed), Ok(()));
            assert_eq!(
                asks(&limits, &argon2(half, 65, 1)),
                [(CostKind::Argon2Work, half * 65)]
            );
            assert!(limits.check_kdf(&argon2(half, 65, 1), &confirmed).is_err());
        }
    }
}
