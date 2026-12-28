//! Setups for one-time codes with values of many MiB.

use keemesh_core::totp::{SetupProblem, stored};

use crate::{
    Work, assert_says, code,
    doc::{read_plain, with_entry},
    leave_only,
};

/// Reads the setups in an entry with these fields and says what is wrong
/// with the first one. Only `left` bytes are free for that.
fn read(left: usize, fields: &[(&str, &str)]) -> Work {
    let fields = fields
        .iter()
        .map(|(name, value)| format!("<String><Key>{name}</Key><Value>{value}</Value></String>"));
    let database = read_plain(&with_entry(&fields.collect::<String>()));
    Box::new(move || {
        let _taken = leave_only(left);
        match stored(&database.root.entries[0].current) {
            Ok(stored) => format!("{:?}", stored[0].setup.as_ref().err()),
            Err(error) => code::<()>(Err(error)).into(),
        }
    })
}

/// It is read once, and not copied again for each thing that is done with it.
#[test]
fn a_method_that_fits_only_once() {
    let prepare = || {
        let method = "a".repeat(34 << 20);
        let address = format!("otpauth://totp/?secret=JBSWY3DP&amp;algorithm={method}");
        read(42 << 20, &[("otp", &address)])
    };
    let test = "one_time_codes::a_method_that_fits_only_once";
    let expected = format!("{:?}", Some(SetupProblem::Algorithm));
    assert_says(test, prepare, &expected);
}

#[test]
fn a_number_that_is_not_copied() {
    let prepare = || {
        let settings = format!("30;{}", "6".repeat(34 << 20));
        read(
            1 << 20,
            &[("TOTP Seed", "JBSWY3DP"), ("TOTP Settings", &settings)],
        )
    };
    let test = "one_time_codes::a_number_that_is_not_copied";
    let expected = format!("{:?}", Some(SetupProblem::Digits));
    assert_says(test, prepare, &expected);
}
