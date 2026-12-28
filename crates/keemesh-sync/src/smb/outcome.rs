//! What the answers of a server and the errors of the library mean.

use smb2::{Error, types::status::NtStatus};

use crate::target::TargetError;

/// Numbers of [MS-ERREF], section 2.3.1, that the library has no name for.
mod more {
    use super::NtStatus;

    pub(super) const NO_MEDIA_IN_DEVICE: NtStatus = NtStatus(0xC000_0013);
    pub(super) const OBJECT_PATH_INVALID: NtStatus = NtStatus(0xC000_0039);
    pub(super) const OBJECT_PATH_SYNTAX_BAD: NtStatus = NtStatus(0xC000_003B);
    pub(super) const QUOTA_EXCEEDED: NtStatus = NtStatus(0xC000_0044);
    pub(super) const NO_LOGON_SERVERS: NtStatus = NtStatus(0xC000_005E);
    pub(super) const PRIVILEGE_NOT_HELD: NtStatus = NtStatus(0xC000_0061);
    pub(super) const MEDIA_WRITE_PROTECTED: NtStatus = NtStatus(0xC000_00A2);
    pub(super) const DEVICE_NOT_READY: NtStatus = NtStatus(0xC000_00A3);
    pub(super) const NETWORK_ACCESS_DENIED: NtStatus = NtStatus(0xC000_00CA);
    pub(super) const UNRECOGNIZED_VOLUME: NtStatus = NtStatus(0xC000_014F);
    pub(super) const CONNECTION_DISCONNECTED: NtStatus = NtStatus(0xC000_020C);
    pub(super) const CONNECTION_RESET: NtStatus = NtStatus(0xC000_020D);
    pub(super) const DISK_QUOTA_EXCEEDED: NtStatus = NtStatus(0xC000_0802);
}

/// What it means that a server refuses a request. It has changed nothing then.
pub(super) fn of_status(status: NtStatus) -> TargetError {
    match status {
        _ if is_gone(status) => TargetError::NotReachable,
        NtStatus::OBJECT_NAME_NOT_FOUND | NtStatus::NO_SUCH_FILE => TargetError::Missing,
        // The last ones say that the drive is not there on which the share lies.
        // That must not look like a file that somebody has deleted.
        NtStatus::OBJECT_PATH_NOT_FOUND
        | NtStatus::BAD_NETWORK_NAME
        | NtStatus::NOT_A_DIRECTORY
        | more::OBJECT_PATH_INVALID
        | more::OBJECT_PATH_SYNTAX_BAD
        | NtStatus::NO_SUCH_DEVICE
        | more::NO_MEDIA_IN_DEVICE
        | more::DEVICE_NOT_READY
        | more::UNRECOGNIZED_VOLUME => TargetError::NoFolder,
        NtStatus::ACCESS_DENIED
        | NtStatus::CANNOT_DELETE
        | more::PRIVILEGE_NOT_HELD
        | more::MEDIA_WRITE_PROTECTED
        | more::NETWORK_ACCESS_DENIED => TargetError::NotAllowed,
        NtStatus::DISK_FULL | more::QUOTA_EXCEEDED | more::DISK_QUOTA_EXCEEDED => TargetError::Full,
        NtStatus::OBJECT_NAME_COLLISION => TargetError::Changed,
        // Also a file that somebody has open, and a link to another place that the
        // server wants us to follow (NET-20a).
        _ => TargetError::Refused,
    }
}

/// Whether the server says that the session is over.
pub(super) fn is_gone(status: NtStatus) -> bool {
    matches!(
        status,
        NtStatus::USER_SESSION_DELETED
            | NtStatus::NETWORK_NAME_DELETED
            | NtStatus::NETWORK_SESSION_EXPIRED
            | more::CONNECTION_DISCONNECTED
            | more::CONNECTION_RESET
    )
}

/// What an error of the library means after a request.
pub(super) fn of_error(error: &Error) -> TargetError {
    match error {
        Error::Protocol { status, .. } => of_status(*status),
        // The library asks the server at the end of the login to confirm what was
        // agreed on at the beginning. If that is not right, somebody in between
        // has weakened the connection.
        Error::NegotiateValidationFailed { .. }
        | Error::EncryptionRequired
        | Error::EncryptionUnavailable { .. } => TargetError::Unprotected,
        // It lets somebody in, but not this user.
        Error::GuestSessionRefused { .. } => TargetError::SignInRefused,
        Error::InvalidData { .. } | Error::Auth { .. } | Error::SignatureInvalid { .. } => {
            TargetError::Refused
        }
        // Referrals to other servers are not followed (NET-20a).
        Error::ShareRedirected { .. }
        | Error::DfsReferralRequired { .. }
        | Error::DfsNoReachableTarget { .. }
        | Error::DfsTargetUnreachable { .. }
        | Error::DfsTargetNotAllowed { .. }
        | Error::DfsTooManyReferrals { .. } => TargetError::Refused,
        _ => TargetError::NotReachable,
    }
}

/// What an error of the library means during the login.
///
/// Every refusal counts as one of the name or the password, unless it certainly
/// has another reason. What is taken for a refused login is not tried again
/// without the user, and that is the safe side (NET-24).
pub(super) fn of_login(error: &Error) -> TargetError {
    match error {
        Error::Protocol { status, .. } => match *status {
            status if is_gone(status) => TargetError::NotReachable,
            NtStatus::INSUFFICIENT_RESOURCES
            | NtStatus::INSUFF_SERVER_RESOURCES
            | NtStatus::REQUEST_NOT_ACCEPTED
            | more::NO_LOGON_SERVERS => TargetError::Refused,
            _ => TargetError::SignInRefused,
        },
        error => of_error(error),
    }
}

#[cfg(test)]
mod tests {
    use smb2::types::Command;

    use super::*;

    fn refusal(status: NtStatus) -> Error {
        Error::Protocol {
            status,
            command: Command::SessionSetup,
        }
    }

    #[test]
    fn what_a_refusal_means() {
        use TargetError::{Changed, Full, Missing, NoFolder, NotAllowed, NotReachable, Refused};
        for (number, expected) in [
            (0xC000_0034, Missing),
            (0xC000_000F, Missing),
            (0xC000_003A, NoFolder),
            (0xC000_00CC, NoFolder),
            (0xC000_0103, NoFolder),
            (0xC000_000E, NoFolder),
            (0xC000_00A3, NoFolder),
            (0xC000_0022, NotAllowed),
            (0xC000_0121, NotAllowed),
            (0xC000_00A2, NotAllowed),
            (0xC000_007F, Full),
            (0xC000_0044, Full),
            (0xC000_0802, Full),
            (0xC000_0035, Changed),
            (0xC000_0203, NotReachable),
            (0xC000_00C9, NotReachable),
            (0xC000_035C, NotReachable),
            // Somebody has it open, or it is being deleted.
            (0xC000_0043, Refused),
            (0xC000_0056, Refused),
            (0xC000_0054, Refused),
            // A link, a referral.
            (0x8000_002D, Refused),
            (0xC000_0257, Refused),
            (0xC000_0001, Refused),
            (0xC000_FFFF, Refused),
        ] {
            assert_eq!(of_status(NtStatus(number)), expected, "{number:08X}");
            assert_eq!(of_error(&refusal(NtStatus(number))), expected);
        }
    }

    /// In every doubt nobody tries again (NET-24).
    #[test]
    fn what_a_refused_login_means() {
        for (number, expected) in [
            // Wrong name or password, disabled, locked out, expired, no login at
            // this time or from this device, no login of this kind.
            (0xC000_006D, TargetError::SignInRefused),
            (0xC000_006A, TargetError::SignInRefused),
            (0xC000_0064, TargetError::SignInRefused),
            (0xC000_0072, TargetError::SignInRefused),
            (0xC000_0234, TargetError::SignInRefused),
            (0xC000_0071, TargetError::SignInRefused),
            (0xC000_006F, TargetError::SignInRefused),
            (0xC000_0070, TargetError::SignInRefused),
            (0xC000_0022, TargetError::SignInRefused),
            (0xC000_00BB, TargetError::SignInRefused),
            (0xC000_000D, TargetError::SignInRefused),
            (0xC000_FFFF, TargetError::SignInRefused),
            // The server is busy, or its own server for users does not answer.
            (0xC000_009A, TargetError::Refused),
            (0xC000_0205, TargetError::Refused),
            (0xC000_00D0, TargetError::Refused),
            (0xC000_005E, TargetError::Refused),
            (0xC000_0203, TargetError::NotReachable),
        ] {
            assert_eq!(of_login(&refusal(NtStatus(number))), expected);
        }
        let guest = Error::GuestSessionRefused {
            username: "somebody".to_owned(),
            anonymous: false,
        };
        assert_eq!(of_login(&guest), TargetError::SignInRefused);
        assert_eq!(of_login(&Error::Disconnected), TargetError::NotReachable);
        assert_eq!(
            of_login(&Error::EncryptionRequired),
            TargetError::Unprotected
        );
    }
}
