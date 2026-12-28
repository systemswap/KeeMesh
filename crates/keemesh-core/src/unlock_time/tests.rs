use std::cell::{Cell, RefCell};

use super::*;
use crate::{
    Error,
    crypto::{AesKdf, Argon2, Argon2Variant, Argon2Version, NoControl},
    kdbx::{CostKind, LimitKind, Threshold},
};

const MIB: u64 = 1 << 20;
const NOTHING: Confirmed = Confirmed::nothing();

fn argon2(memory: u64, iterations: u64) -> KdfParams {
    KdfParams::Argon2(Argon2 {
        variant: Argon2Variant::D,
        version: Argon2Version::V10,
        salt: vec![5; 16],
        memory,
        iterations,
        parallelism: 3,
        secret_key: Some(vec![1]),
        associated_data: Some(vec![2]),
    })
}

fn aes(rounds: u64) -> KdfParams {
    KdfParams::Aes(AesKdf {
        salt: [7; 32],
        rounds,
    })
}

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

/// A device on which a derivation takes a fixed time and one that grows with
/// the cost, both in microseconds.
struct Device {
    fixed: u64,
    each: u64,
    runs: Vec<u64>,
}

impl Device {
    fn new(fixed: u64, each: u64) -> Self {
        let runs = Vec::new();
        Self { fixed, each, runs }
    }

    fn time(&self, cost: u64) -> Duration {
        Duration::from_micros(self.fixed + self.each * cost)
    }

    fn search(&mut self, costs: RangeInclusive<u64>, wish: Duration) -> (u64, Duration, Fit) {
        search(&costs, wish, |cost| {
            self.runs.push(cost);
            Ok(self.time(cost))
        })
        .unwrap()
    }
}

#[test]
fn finds_the_number_of_iterations() {
    // 40 ms per iteration and 5 ms for the memory.
    for (wish, expected) in [(100, 2), (500, 12), (1000, 25), (3000, 75)] {
        let mut device = Device::new(5000, 40_000);
        let (cost, measured, fit) = device.search(1..=99, ms(wish));
        assert!(cost.abs_diff(expected) <= expected / 10, "{wish}: {cost}");
        assert_eq!((measured, fit), (device.time(cost), Fit::Reached));
    }
}

/// On every device and for every wish: the best number is found or the reason
/// is given why the wish cannot be reached, with few attempts and in a time
/// that a user waits for.
#[test]
fn steady_devices_of_every_speed() {
    for each in [1, 7, 90, 1100, 9000, 30_000, 170_000, 800_000, 6_000_000] {
        for fixed in [0, each / 3, each * 2] {
            for wish in [100, 130, 370, 1000, 2700, 5000].map(ms) {
                let mut device = Device::new(fixed, each);
                let (cost, measured, fit) = device.search(1..=99, wish);
                let name = format!("{fixed} + {each}, {wish:?}: {cost}, {measured:?}, {fit:?}");
                assert_eq!(measured, device.time(cost), "{name}");
                let off = measured.abs_diff(wish);
                match fit {
                    Fit::Reached => {
                        let is_near = off <= wish / 10;
                        let is_nearest = [cost - 1, cost + 1]
                            .iter()
                            .all(|other| off <= device.time(*other).abs_diff(wish));
                        assert!(is_near || is_nearest, "{name}");
                    }
                    Fit::AtLimit => {
                        assert!(cost == 99 && measured < wish - wish / 10, "{name}");
                    }
                    Fit::AtMinimum => {
                        assert!(cost == 1 && measured > wish + wish / 10, "{name}");
                    }
                    Fit::Unsteady => panic!("{name}"),
                }
                assert!(device.runs.len() <= 7, "{name}: {:?}", device.runs);
                // Never far longer than asked for, as Argon2 cannot be
                // stopped.
                for (place, run) in device.runs.iter().enumerate() {
                    let is_short = device.time(*run) <= wish * 3 / 2 + device.time(1);
                    assert!(place == 0 || is_short, "{name}: {:?}", device.runs);
                }
            }
        }
    }
}

/// A first attempt that seems to take no time at all does not lead to an
/// attempt that takes minutes.
#[test]
fn the_cost_grows_step_by_step() {
    let mut runs = Vec::new();
    let result = search(&(1..=u64::MAX), ms(1000), |cost| {
        runs.push(cost);
        Ok(Duration::ZERO)
    });
    let (cost, _, fit) = result.unwrap();
    assert_eq!(
        runs,
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(|step| 8_u64.pow(step))
    );
    assert_eq!((cost, fit), (8_u64.pow(9), Fit::Unsteady));
}

#[test]
fn a_busy_device() {
    // The third attempt took ten times as long as it should have.
    let mut count = 0;
    let (cost, measured, fit) = search(&(1..=99), ms(1000), |cost| {
        count += 1;
        Ok(ms(cost * if count == 3 { 200 } else { 20 }))
    })
    .unwrap();
    assert_eq!((cost, measured, fit), (50, ms(1000), Fit::Reached));
    assert_eq!(count, 4);
    // A slow start is not believed for long.
    let mut count = 0;
    let (cost, _, fit) = search(&(1..=99), ms(1000), |cost| {
        count += 1;
        Ok(ms(cost * if count < 2 { 200 } else { 20 }))
    })
    .unwrap();
    assert_eq!((cost, fit), (50, Fit::Reached));
    // A little uneven: one number is too short and one too long, but not by
    // much.
    let result = search(&(1..=99), ms(1000), |cost| {
        Ok(ms(match cost {
            1..=8 => cost * 20,
            42 => 850,
            _ => 1180,
        }))
    });
    assert_eq!(result.unwrap(), (42, ms(850), Fit::Reached));
    // Nothing fits together: the closest is given, and it is said that the
    // numbers cannot be trusted.
    let result = search(&(1..=99), ms(1000), |cost| {
        Ok(ms(match cost {
            1 => 400,
            3 => 300,
            _ => 3000,
        }))
    });
    assert_eq!(result.unwrap(), (1, ms(400), Fit::Unsteady));
}

#[test]
fn next_attempts() {
    assert_eq!(next(20, ms(200), ms(1000)), 100);
    assert_eq!(next(10, ms(200), ms(5000)), 80);
    assert_eq!(next(30, ms(200), ms(100)), 15);
    // Always another one, also if it is rounded.
    assert_eq!(next(1, ms(90), ms(130)), 2);
    assert_eq!(next(3, ms(290), ms(270)), 2);
    assert_eq!(next(1, ms(900), ms(100)), 0);
    // Nothing overflows.
    assert_eq!(next(1, Duration::ZERO, ms(100)), 8);
    assert_eq!(next(u64::MAX, Duration::ZERO, LONGEST), u64::MAX);
    assert_eq!(next(u64::MAX, Duration::MAX, LONGEST), 5);
    assert_eq!(next(0, Duration::MAX, SHORTEST), 0);
}

#[test]
fn contradictions() {
    let at = |cost, time| (cost, ms(time));
    // In proportion, with a part that is always the same, twice as long, and
    // more than that.
    assert!(!contradicts(at(2, 100), at(8, 400)));
    assert!(!contradicts(at(2, 100), at(8, 110)));
    assert!(!contradicts(at(2, 100), at(8, 800)));
    assert!(contradicts(at(2, 100), at(8, 801)));
    // An earlier one with a higher cost says nothing.
    assert!(!contradicts(at(8, 100), at(2, 5000)));
    let most = (u64::MAX, Duration::MAX);
    assert!(!contradicts((1, Duration::MAX), most));
}

/// The highest cost is the last one before the question to the user
/// (KDBX-07), whichever of the limits comes first.
#[test]
fn the_cost_stays_below_the_limits() {
    let highest =
        |params: &KdfParams, limits: &Limits| *costs(params, limits, &NOTHING).unwrap().end();
    let (desktop, mobile) = (Limits::DESKTOP, Limits::MOBILE);
    assert_eq!(highest(&argon2(64 * MIB, 2), &desktop), 99);
    assert_eq!(highest(&argon2(64 * MIB, 2), &mobile), 99);
    assert_eq!(highest(&argon2(1000 * MIB, 2), &desktop), 32);
    assert_eq!(highest(&argon2(512 * MIB, 500), &desktop), 63);
    assert_eq!(highest(&argon2(255 * MIB, 2), &mobile), 32);
    assert_eq!(highest(&aes(1), &desktop), 99_999_999);
    for params in [argon2(1000 * MIB, 2), aes(5)] {
        let highest = highest(&params, &desktop);
        let check = |cost| desktop.check_kdf(&with_cost(&params, cost), &NOTHING);
        assert!(check(highest).is_ok());
        assert!(matches!(
            check(highest + 1),
            Err(Error::ConfirmationNeeded(_))
        ));
    }
    // Without a limit, the range of the format is left.
    let never = Threshold {
        confirm_from: u64::MAX,
        maximum: u64::MAX,
    };
    let open = Limits {
        argon2_iterations: never,
        argon2_work: never,
        ..desktop
    };
    assert_eq!(highest(&argon2(24 * 1024, 1), &open), u64::from(u32::MAX));
}

/// What the user has agreed to is not asked again, and memory that the user
/// has not agreed to is not used.
#[test]
fn questions_and_answers() {
    let params = argon2(1024 * MIB, 40);
    let Err(Error::ConfirmationNeeded(needed)) = costs(&params, &Limits::DESKTOP, &NOTHING) else {
        panic!("no question");
    };
    let kinds: Vec<_> = needed.iter().map(|cost| cost.kind).collect();
    assert_eq!(kinds, [CostKind::Argon2Memory]);
    let confirmed = Confirmed::values(needed);
    let range = costs(&params, &Limits::DESKTOP, &confirmed).unwrap();
    assert_eq!(range, 1..=31);

    let clock = SystemClock::new();
    let tuned = tune(
        &params,
        SHORTEST,
        &Limits::DESKTOP,
        &NOTHING,
        &clock,
        &NoControl,
    );
    assert!(matches!(tuned, Err(Error::ConfirmationNeeded(_))));
}

/// Nothing is measured that would not be opened either. The limits are small
/// here, so that this test ends if they are ignored.
#[test]
fn measuring_keeps_to_the_limits() {
    let limits = Limits {
        argon2_iterations: Threshold {
            confirm_from: 3,
            maximum: 5,
        },
        ..Limits::DESKTOP
    };
    let clock = SystemClock::new();
    let measured = |iterations, confirmed: &Confirmed| {
        let params = argon2(24 * 1024, iterations);
        measure(&params, &limits, confirmed, &clock, &NoControl)
    };
    assert!(measured(2, &NOTHING).is_ok());
    let Err(Error::ConfirmationNeeded(needed)) = measured(4, &NOTHING) else {
        panic!("no question");
    };
    let confirmed = Confirmed::values(needed);
    assert!(measured(4, &confirmed).is_ok());
    assert!(matches!(
        measured(5, &confirmed),
        Err(Error::ConfirmationNeeded(_))
    ));
    let limit = LimitKind::Kdf(CostKind::Argon2Iterations);
    assert!(matches!(
        measured(6, &confirmed),
        Err(Error::LimitExceeded { limit: found, .. }) if found == limit
    ));
    assert!(matches!(
        measured(0, &confirmed),
        Err(Error::KdfParameter { .. })
    ));
}

/// A clock that moves on whenever AES-KDF asks whether to go on, which it
/// does every 65536 rounds. So the real derivation runs in a time that is the
/// same on every computer.
struct Steps {
    now: Cell<Duration>,
    each: Duration,
    asked: Cell<usize>,
    cancel_at: usize,
    seen: RefCell<Vec<Progress>>,
}

impl Steps {
    fn new(each: Duration) -> Self {
        Self {
            now: Cell::new(ms(12_345)),
            each,
            asked: Cell::new(0),
            cancel_at: usize::MAX,
            seen: RefCell::default(),
        }
    }
}

impl Clock for Steps {
    fn now(&self) -> Duration {
        self.now.get()
    }
}

impl Control for Steps {
    fn is_cancelled(&self) -> bool {
        self.now.set(self.now.get() + self.each);
        self.asked.set(self.asked.get() + 1);
        self.asked.get() >= self.cancel_at
    }

    fn progress(&self, progress: Progress) {
        self.seen.borrow_mut().push(progress);
    }
}

#[test]
fn measures_with_the_clock_that_is_handed_in() {
    let steps = Steps::new(ms(10));
    // Asked before, after, and once for each of the three parts.
    let time = measure(&aes(150_000), &Limits::DESKTOP, &NOTHING, &steps, &steps).unwrap();
    assert_eq!(time, ms(50));
    let last = Progress::Rounds {
        done: 150_000,
        total: 150_000,
    };
    assert_eq!(steps.seen.borrow().last(), Some(&last));
}

#[test]
fn tunes_only_the_cost() {
    let tuned = |params: &KdfParams, wish, steps: &Steps| {
        tune(params, wish, &Limits::DESKTOP, &NOTHING, steps, steps).unwrap()
    };
    let steps = Steps::new(ms(10));
    let result = tuned(&aes(600_000), ms(500), &steps);
    let KdfParams::Aes(params) = &result.params else {
        panic!("another algorithm");
    };
    assert_eq!(params.salt, [7; 32]);
    // 48 parts and the two questions around them, or one more or less.
    assert!(params.rounds.abs_diff(48 << 16) <= 5 << 16, "{params:?}");
    assert_eq!(result.fit, Fit::Reached);
    assert!(result.measured.abs_diff(ms(500)) <= ms(50));
    // Nobody knows how many attempts follow, so no progress is told.
    assert!(steps.seen.borrow().is_empty());
    let again = measure(&result.params, &Limits::DESKTOP, &NOTHING, &steps, &steps);
    assert_eq!(again.unwrap(), result.measured);

    // Argon2 asks only twice, so on this clock it always takes 20 ms.
    let before = argon2(24 * 1024, 7);
    let result = tuned(&before, ms(500), &steps);
    assert_eq!(result.params, with_cost(&before, 99));
    assert_eq!((result.measured, result.fit), (ms(20), Fit::AtLimit));
    let steps = Steps::new(ms(200));
    let result = tuned(&before, ms(100), &steps);
    assert_eq!(result.params, with_cost(&before, 1));
    assert_eq!((result.measured, result.fit), (ms(400), Fit::AtMinimum));
}

#[test]
fn wishes_outside_of_the_range() {
    let tuned = |wish| {
        let steps = Steps::new(ms(40));
        let params = aes(1);
        tune(&params, wish, &Limits::DESKTOP, &NOTHING, &steps, &steps).unwrap()
    };
    assert_eq!(tuned(Duration::ZERO), tuned(SHORTEST));
    assert_eq!(tuned(Duration::MAX), tuned(LONGEST));
    assert_ne!(tuned(SHORTEST), tuned(LONGEST));
}

#[test]
fn can_be_cancelled_at_every_moment() {
    let needed = {
        let steps = Steps::new(ms(10));
        tune(
            &aes(1),
            SHORTEST,
            &Limits::DESKTOP,
            &NOTHING,
            &steps,
            &steps,
        )
        .unwrap();
        steps.asked.get()
    };
    for cancel_at in 1..=needed {
        let steps = Steps {
            cancel_at,
            ..Steps::new(ms(10))
        };
        let result = tune(
            &aes(1),
            SHORTEST,
            &Limits::DESKTOP,
            &NOTHING,
            &steps,
            &steps,
        );
        assert!(matches!(result, Err(Error::Cancelled)), "{cancel_at}");
        // It stops at once and does not begin another attempt.
        assert_eq!(steps.asked.get(), cancel_at);
    }
    let steps = Steps {
        cancel_at: 1,
        ..Steps::new(ms(10))
    };
    let result = measure(
        &argon2(1000 * MIB, 32),
        &Limits::DESKTOP,
        &NOTHING,
        &steps,
        &steps,
    );
    assert!(matches!(result, Err(Error::Cancelled)));
}

/// With the clock of the computer. How long it takes depends on what else
/// runs, so only that is checked which always holds.
#[test]
fn on_this_computer() {
    let clock = SystemClock::default();
    let earlier = clock.now();
    for params in [aes(600_000), argon2(8 * MIB, 2)] {
        let limits = Limits::DESKTOP;
        let time = measure(&params, &limits, &NOTHING, &clock, &NoControl).unwrap();
        assert!(time > Duration::ZERO && time <= clock.now() - earlier);
        let tuned = tune(&params, SHORTEST, &limits, &NOTHING, &clock, &NoControl).unwrap();
        assert!(tuned.measured > Duration::ZERO);
        assert!(limits.check_kdf(&tuned.params, &NOTHING).is_ok());
    }
}
