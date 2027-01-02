//! Everything that can go wrong in one call, and what is so after it.

use std::time::Duration;

use keemesh_sync::target::TargetError;

/// How much of a file arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    Nothing,
    /// It ends in the header.
    Beginning,
    Half,
    AllButOneByte,
}

impl Part {
    pub(crate) fn of(self, content: &[u8]) -> Vec<u8> {
        let size = match self {
            Self::Nothing => 0,
            Self::Beginning => 20,
            Self::Half => content.len() / 2,
            Self::AllButOneByte => content.len().saturating_sub(1),
        };
        content[..size.min(content.len())].to_vec()
    }
}

/// What goes wrong in one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Wrong {
    /// Nothing. Only what follows is different.
    Nothing,
    /// It fails with this error, and nothing has happened.
    Fails(TargetErrorKind),
    /// It is done, and the answer is lost.
    NoAnswer,
    /// The answer is lost, and it is done before the call that comes so much later. With
    /// 0 it is done at the very end.
    Late(u64),
    /// A part of the content arrives.
    Part(Part),
    /// A part of the content arrives, and the rest some calls later.
    Slowly(Part, u64),
    /// The place says that all is well, and it is done some calls later.
    WellButLate(u64),
    /// The place says that all is well, and nothing was done.
    Lie,
    /// The place says that there is no room, and has kept a part.
    FullInTheMiddle(Part),
    /// The answer to a question is the one from before the last change.
    Old,
    /// A part of the content, and the place says that it is all.
    Short(Part),
    /// Something else, such as the page for signing in to a network.
    Page,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TargetErrorKind {
    NotReachable,
    Busy,
    NotAllowed,
    Full,
}

/// What is so after that call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Then {
    /// Everything works again.
    Good,
    /// The place cannot be reached any more.
    Dead,
    /// The program ends.
    Crash,
    /// The user locks the database, and the sync does not count any more.
    Locked,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Fault {
    /// The number of the call in this sync.
    pub(crate) at: usize,
    pub(crate) wrong: Wrong,
    pub(crate) then: Then,
}

/// Everything that can go wrong, also nothing: then only what follows is different.
pub(crate) fn wrongs() -> Vec<Wrong> {
    const ERRORS: [TargetErrorKind; 4] = [
        TargetErrorKind::NotReachable,
        TargetErrorKind::Busy,
        TargetErrorKind::NotAllowed,
        TargetErrorKind::Full,
    ];
    const PARTS: [Part; 4] = [
        Part::Nothing,
        Part::Beginning,
        Part::Half,
        Part::AllButOneByte,
    ];
    let mut all = vec![
        Wrong::Nothing,
        Wrong::NoAnswer,
        Wrong::Late(0),
        Wrong::Late(1),
        Wrong::Late(2),
        Wrong::Late(4),
        Wrong::WellButLate(0),
        Wrong::WellButLate(1),
        Wrong::WellButLate(3),
        Wrong::Lie,
        Wrong::Old,
        Wrong::Page,
    ];
    all.extend(ERRORS.map(Wrong::Fails));
    for part in PARTS {
        all.extend([
            Wrong::Part(part),
            Wrong::Slowly(part, 1),
            Wrong::Slowly(part, 2),
            Wrong::Slowly(part, 5),
            Wrong::FullInTheMiddle(part),
            Wrong::Short(part),
        ]);
    }
    all
}

impl TargetErrorKind {
    pub(crate) fn error(self) -> TargetError {
        match self {
            Self::NotReachable => TargetError::NotReachable,
            Self::Busy => TargetError::Busy(Duration::ZERO),
            Self::NotAllowed => TargetError::NotAllowed,
            Self::Full => TargetError::Full,
        }
    }
}

/// Whether another fault in the same call has the same effect.
pub(crate) fn is_double(what: &str, fault: Fault) -> bool {
    use Wrong as W;
    let is_write = what.starts_with("write");
    let is_question = !is_write && !what.starts_with("rename") && !what.starts_with("delete");
    match fault.wrong {
        W::Nothing => fault.then == Then::Good,
        W::Old | W::Page => !is_question || (fault.wrong == W::Page && what != "load"),
        W::Short(_) => what != "load",
        W::NoAnswer | W::Late(_) | W::WellButLate(_) | W::Lie => is_question,
        W::Part(part) | W::Slowly(part, _) | W::FullInTheMiddle(part) => {
            is_question || (!is_write && part != Part::Nothing)
        }
        W::Fails(_) => false,
    }
}

/// What a question ends with if it gets no answer.
pub(crate) fn of_question(wrong: Wrong) -> Option<TargetError> {
    match wrong {
        Wrong::Fails(error) => Some(error.error()),
        Wrong::NoAnswer
        | Wrong::Late(_)
        | Wrong::Part(_)
        | Wrong::Slowly(..)
        | Wrong::FullInTheMiddle(_) => Some(TargetError::NotReachable),
        _ => None,
    }
}
