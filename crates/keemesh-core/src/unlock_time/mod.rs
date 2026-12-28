//! How long the key derivation takes on this device, and which cost fits a
//! desired time (KDBX-17).
//!
//! Every guess of an attacker costs one key derivation, and so does every
//! unlock. The time is the same thing seen from both sides, which is why the
//! user chooses a time and not a number of iterations. It holds for the
//! device on which it was measured; a phone takes longer for the same file.
//!
//! What is measured is the derivation alone. Reading, unpacking and checking
//! the file come on top. Other work on the device makes the derivation look
//! slower than it is. A short disturbance is recognised. If the device is
//! busy all the time, the cost that is found is too low for it.

use std::{
    ops::RangeInclusive,
    time::{Duration, Instant},
};

use crate::{
    crypto::{Control, KdfParams, Progress, derive_key},
    error::Result,
    kdbx::{Confirmed, Limits},
    secret::SecretKey,
};

/// The shortest time that can be asked for.
pub const SHORTEST: Duration = Duration::from_millis(100);

/// The longest time that can be asked for.
pub const LONGEST: Duration = Duration::from_secs(5);

/// Fewest rounds of AES-KDF that are chosen. Every device does them in far
/// less than the shortest time, so this is the first attempt.
const FEWEST_ROUNDS: u64 = 1 << 16;

/// How many times the cost may grow from one attempt to the next. A short
/// attempt says little about a long one, and Argon2 cannot be stopped if the
/// guess was far too high.
const GROWTH: u64 = 8;

/// Most different costs that are tried. A steady device needs up to seven.
const ATTEMPTS: usize = 10;

/// The search ends if the time differs by no more than this part of the
/// desired one.
const NEAR: u32 = 10;

/// What counts as reached if the search ends without coming that near.
const NEAR_ENOUGH: u32 = 5;

/// Tells the time. It is handed in so that the calculation does not depend
/// on a real one.
pub trait Clock {
    /// The time since any fixed moment. It never goes back.
    fn now(&self) -> Duration;
}

/// The clock of the operating system.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock(Instant);

impl SystemClock {
    /// A clock that starts now.
    #[must_use]
    pub fn new() -> Self {
        Self(Instant::now())
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// How the time that was found relates to the one that was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fit {
    /// The time is what was asked for, give or take a tenth. It can differ by
    /// a fifth if the device is a little uneven, and by more if a single
    /// iteration takes so long that no other number comes closer.
    Reached,
    /// Shorter than asked for: this is the highest cost for which the user
    /// does not have to be asked (KDBX-07). With Argon2, more memory would
    /// make it take longer.
    AtLimit,
    /// Longer than asked for, although this is the lowest cost. With Argon2,
    /// less memory would make it faster.
    AtMinimum,
    /// The measurements contradict each other, because the device is busy.
    /// This is the one that came closest.
    Unsteady,
}

/// The result of [`tune`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tuned {
    /// The key derivation with the new number of iterations or rounds.
    /// Everything else, the salt too, is as before.
    pub params: KdfParams,
    /// What a derivation with these parameters has taken.
    pub measured: Duration,
    /// Whether that is what was asked for.
    pub fit: Fit,
}

/// Measures one key derivation.
///
/// No key of a database is needed: the time does not depend on it.
///
/// The control handle works as in [`derive_key`]: AES-KDF stops at once when
/// it is cancelled, Argon2 only after it has ended.
///
/// # Errors
///
/// * [`crate::Error::LimitExceeded`] and [`crate::Error::ConfirmationNeeded`]
///   as in [`Limits::check_kdf`], before anything is computed,
/// * the errors of [`derive_key`].
pub fn measure(
    params: &KdfParams,
    limits: &Limits,
    confirmed: &Confirmed,
    clock: &dyn Clock,
    control: &dyn Control,
) -> Result<Duration> {
    params.validate()?;
    limits.check_kdf(params, confirmed)?;
    let key = SecretKey::zeroed();
    let start = clock.now();
    derive_key(params, &key, control)?;
    Ok(clock.now().saturating_sub(start))
}

/// Looks for the number of iterations (Argon2) or rounds (AES-KDF) with which
/// a key derivation takes the desired time on this device.
///
/// Algorithm, memory, lanes and salt stay as they are. A wish outside of
/// [`SHORTEST`] to [`LONGEST`] is taken as the nearer of the two. The cost
/// stays so low that the user is not asked about it when the file is opened,
/// unless `confirmed` allows more. All limits are the ones of this device: a
/// phone may still ask before it opens the file.
///
/// It takes several derivations, together a few times as long as the desired
/// time. They tell the control handle no progress, since their number is not
/// known before. It is asked whether to cancel as in [`measure`].
///
/// The settings of a database need a new salt and a new key afterwards, see
/// [`crate::kdbx::Settings::renew_key`].
///
/// # Errors
///
/// The errors of [`measure`]. The limits are compared with the lowest cost,
/// so this happens if the memory or the lanes are too many.
pub fn tune(
    params: &KdfParams,
    wish: Duration,
    limits: &Limits,
    confirmed: &Confirmed,
    clock: &dyn Clock,
    control: &dyn Control,
) -> Result<Tuned> {
    let costs = costs(params, limits, confirmed)?;
    let wish = wish.clamp(SHORTEST, LONGEST);
    let quiet = Quiet(control);
    let (cost, measured, fit) = search(&costs, wish, |cost| {
        measure(&with_cost(params, cost), limits, confirmed, clock, &quiet)
    })?;
    Ok(Tuned {
        params: with_cost(params, cost),
        measured,
        fit,
    })
}

/// Passes on a cancellation, but no progress.
struct Quiet<'a>(&'a dyn Control);

impl Control for Quiet<'_> {
    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }

    fn progress(&self, _: Progress) {}
}

fn with_cost(params: &KdfParams, cost: u64) -> KdfParams {
    let mut params = params.clone();
    match &mut params {
        KdfParams::Aes(params) => params.rounds = cost,
        KdfParams::Argon2(params) => params.iterations = cost,
    }
    params
}

/// The lowest and the highest cost that are possible with these parameters
/// without a further question to the user.
fn costs(
    params: &KdfParams,
    limits: &Limits,
    confirmed: &Confirmed,
) -> Result<RangeInclusive<u64>> {
    let check = |cost| {
        let params = with_cost(params, cost);
        params.validate()?;
        limits.check_kdf(&params, confirmed)
    };
    let lowest = match params {
        KdfParams::Aes(_) => FEWEST_ROUNDS,
        KdfParams::Argon2(_) => 1,
    };
    check(lowest)?;
    // Whatever is too much stays too much with a higher cost, so the border
    // is found by halving.
    let (mut allowed, mut refused) = (lowest, u64::MAX);
    while refused - allowed > 1 {
        let middle = allowed.midpoint(refused);
        if check(middle).is_ok() {
            allowed = middle;
        } else {
            refused = middle;
        }
    }
    Ok(lowest..=allowed)
}

/// Looks for the cost with the desired time. `run` measures one derivation.
///
/// The time grows in proportion to the cost, apart from a part that is always
/// the same. The next attempt is therefore the last one multiplied with what
/// is missing, and every attempt comes closer.
fn search(
    costs: &RangeInclusive<u64>,
    wish: Duration,
    mut run: impl FnMut(u64) -> Result<Duration>,
) -> Result<(u64, Duration, Fit)> {
    let (lowest, highest) = (*costs.start(), *costs.end());
    let mut cost = lowest;
    let mut time = run(cost)?;
    let mut best = (cost, time);
    let mut tried = vec![best];
    while tried.len() < ATTEMPTS && time.abs_diff(wish) > wish / NEAR {
        cost = next(cost, time, wish).clamp(lowest, highest);
        if tried.iter().any(|(before, _)| *before == cost) {
            break;
        }
        time = run(cost)?;
        // Something else has used the device meanwhile. To believe it would
        // lead to a cost that is far too low, and nobody would notice.
        if tried
            .iter()
            .any(|before| contradicts(*before, (cost, time)))
        {
            time = time.min(run(cost)?);
        }
        tried.push((cost, time));
        // Of two that are equally far away, the later one is the higher one
        // if the clock is too coarse to see a difference.
        if time.abs_diff(wish) <= best.1.abs_diff(wish) {
            best = (cost, time);
        }
    }
    let (cost, time) = best;
    let off = time.abs_diff(wish);
    let fit = if off <= wish / NEAR {
        Fit::Reached
    } else if cost == highest && time < wish {
        Fit::AtLimit
    } else if cost == lowest && time > wish {
        Fit::AtMinimum
    } else if off <= wish / NEAR_ENOUGH
        // Less than what one iteration takes.
        || off.as_nanos().saturating_mul(cost.into()) <= time.as_nanos()
    {
        Fit::Reached
    } else {
        Fit::Unsteady
    };
    Ok((cost, time, fit))
}

/// The cost for the next attempt if `cost` takes `time`. It is always another
/// one, in the direction of the desired time.
fn next(cost: u64, time: Duration, wish: Duration) -> u64 {
    // A coarse clock may not have moved at all.
    let nanos = time.as_nanos().max(1);
    // A cost has 64 bits and the desired time 33, so this fits.
    let scaled = u128::from(cost).saturating_mul(wish.as_nanos());
    let rounded = scaled.saturating_add(nanos / 2) / nanos;
    let rounded = u64::try_from(rounded).unwrap_or(u64::MAX);
    // The part of the time that is always the same makes the step too small.
    // With few iterations it could be rounded to none.
    if time < wish {
        rounded.clamp(cost.saturating_add(1), cost.saturating_mul(GROWTH))
    } else {
        rounded.min(cost.saturating_sub(1))
    }
}

/// Whether the later attempt took more than twice as long as the earlier one
/// allows. A higher cost can only take longer in proportion, or less.
fn contradicts(earlier: (u64, Duration), later: (u64, Duration)) -> bool {
    let ((low, short), (high, long)) = (earlier, later);
    let nanos = |cost: u64, time: Duration| u128::from(cost).saturating_mul(time.as_nanos());
    low < high && nanos(low, long) > nanos(high, short).saturating_mul(2)
}

#[cfg(test)]
mod tests;
