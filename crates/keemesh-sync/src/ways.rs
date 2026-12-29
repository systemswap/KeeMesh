//! The choice between several addresses of one and the same server (NET-03).

use std::{ops::Range, time::Duration};

use crate::target::{Result, TargetError};

/// So long each of several ways may take at first until there is a connection.
///
/// The usual reason for silence is that the user is in another network, and then
/// another way answers at once.
pub(crate) const FIRST_TRY: Duration = Duration::from_secs(3);

/// The ways to a server, the preferred one first.
///
/// They are tried in this order until one works. From then on it is the only one:
/// two requests of one sync must not end up at different servers.
pub(crate) struct Ways<T> {
    all: Vec<T>,
    chosen: Option<usize>,
}

impl<T> Ways<T> {
    pub(crate) fn new(all: Vec<T>) -> Self {
        Self { all, chosen: None }
    }

    /// The numbers of the ways that can still be used, in the order in which they
    /// are to be tried, and the time that each may take until there is a
    /// connection.
    ///
    /// With several ways, each gets only [a short time](FIRST_TRY) first. If no
    /// one answers, they are tried again with the time `longest`: the server may
    /// have to wake up.
    pub(crate) fn attempts(&self, longest: Duration) -> Vec<(usize, Duration)> {
        let numbers = self.numbers();
        let is_short = numbers.len() > 1 && FIRST_TRY < longest;
        let first = if is_short { numbers.clone() } else { 0..0 };
        let first = first.map(|number| (number, FIRST_TRY));
        first
            .chain(numbers.map(|number| (number, longest)))
            .collect()
    }

    fn numbers(&self) -> Range<usize> {
        match self.chosen {
            Some(chosen) => chosen..chosen.saturating_add(1),
            None => 0..self.all.len(),
        }
    }

    /// The ways that can still be used.
    pub(crate) fn open(&self) -> &[T] {
        self.all.get(self.numbers()).unwrap_or_default()
    }

    /// All ways, to change where they lead to at the server.
    pub(crate) fn all_mut(&mut self) -> &mut [T] {
        &mut self.all
    }

    /// The way with this number.
    ///
    /// # Errors
    ///
    /// [`TargetError::NotReachable`] if there is none.
    pub(crate) fn get(&mut self, number: usize) -> Result<&mut T> {
        self.all.get_mut(number).ok_or(TargetError::NotReachable)
    }

    /// Notes that this way works.
    pub(crate) fn choose(&mut self, number: usize) {
        self.chosen = Some(number);
    }

    /// The way that works.
    ///
    /// # Errors
    ///
    /// [`TargetError::NotReachable`] as long as none was chosen.
    pub(crate) fn chosen(&self) -> Result<&T> {
        let chosen = self.chosen.and_then(|chosen| self.all.get(chosen));
        chosen.ok_or(TargetError::NotReachable)
    }
}

/// What has gone wrong on the ways that were tried.
pub(crate) struct Failure {
    gravest: TargetError,
    /// The numbers of the ways on which there was an answer, but the wrong one.
    answered: Vec<usize>,
}

impl Failure {
    pub(crate) fn new() -> Self {
        Self {
            gravest: TargetError::NotReachable,
            answered: Vec::new(),
        }
    }

    /// Notes the error of the way with this number.
    ///
    /// # Errors
    ///
    /// [`TargetError::Cancelled`] if it is this one: no other way is tried then.
    pub(crate) fn add(&mut self, number: usize, error: TargetError) -> Result<()> {
        if error == TargetError::Cancelled {
            return Err(error);
        }
        if weight(error) > weight(self.gravest) {
            self.gravest = error;
        }
        if error != TargetError::NotReachable {
            self.answered.push(number);
        }
        Ok(())
    }

    /// Whether more time would change nothing for the way with this number.
    pub(crate) fn is_final(&self, number: usize) -> bool {
        self.answered.contains(&number)
    }

    /// The error that the user should know about if no way works.
    pub(crate) fn gravest(self) -> TargetError {
        self.gravest
    }
}

/// That somebody answers who has not the right certificate, or who cannot
/// protect the connection, is the most important thing to know (NET-14, NET-20).
fn weight(error: TargetError) -> u8 {
    match error {
        TargetError::Certificate | TargetError::Unprotected => 2,
        TargetError::NotReachable => 0,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_the_choice_there_is_only_one_way() {
        let mut ways = Ways::new(vec!["a", "b", "c"]);
        assert_eq!(ways.numbers(), 0..3);
        assert_eq!(ways.open(), ["a", "b", "c"]);
        assert_eq!(ways.chosen(), Err(TargetError::NotReachable));
        ways.choose(1);
        assert_eq!(ways.numbers(), 1..2);
        assert_eq!(ways.open(), ["b"]);
        assert_eq!(ways.chosen(), Ok(&"b"));
        assert_eq!(ways.get(1), Ok(&mut "b"));
        assert_eq!(ways.get(3), Err(TargetError::NotReachable));
        assert_eq!(Ways::<u8>::new(vec![]).numbers(), 0..0);
    }

    #[test]
    fn a_way_that_is_silent_does_not_hold_up_the_others() {
        let seconds = Duration::from_secs;
        let mut ways = Ways::new(vec!["a", "b"]);
        let (short, long) = (seconds(3), seconds(25));
        let expected = [(0, short), (1, short), (0, long), (1, long)];
        assert_eq!(ways.attempts(long), expected);
        // Nothing gets longer than allowed.
        for longest in [seconds(1), short] {
            assert_eq!(ways.attempts(longest), [(0, longest), (1, longest)]);
        }
        ways.choose(1);
        assert_eq!(ways.attempts(long), [(1, long)]);
        assert_eq!(Ways::new(vec!["a"]).attempts(long), [(0, long)]);
    }

    #[test]
    fn what_the_user_has_to_know_is_not_forgotten() {
        use TargetError::{Certificate, NotReachable, Refused, Unprotected};
        for (errors, expected) in [
            (&[][..], NotReachable),
            (&[NotReachable, NotReachable], NotReachable),
            (&[NotReachable, Certificate], Certificate),
            (&[Certificate, NotReachable], Certificate),
            (&[Certificate, Refused], Certificate),
            (&[NotReachable, Unprotected], Unprotected),
            (&[Unprotected, NotReachable], Unprotected),
            (&[Refused, Unprotected], Unprotected),
            (&[NotReachable, Refused], Refused),
        ] {
            let mut failure = Failure::new();
            for (number, error) in errors.iter().enumerate() {
                failure.add(number, *error).unwrap();
                assert_eq!(failure.is_final(number), *error != NotReachable);
            }
            assert_eq!(failure.gravest(), expected, "{errors:?}");
        }
    }

    #[test]
    fn after_a_cancellation_nothing_else_is_tried() {
        let mut failure = Failure::new();
        let result = failure.add(0, TargetError::Cancelled);
        assert_eq!(result, Err(TargetError::Cancelled));
    }
}
