use std::collections::BTreeSet;

use super::*;
use crate::model::EntryVersion;
use crate::model::{Field, Unknown, Uuid, field_name};

const KEY: &str = "JBSWY3DPEHPK3PXP";

fn bytes(data: &[u8]) -> SecretBytes {
    SecretBytes::copy_of(data).unwrap()
}

fn setup(secret: &[u8], algorithm: Algorithm, form: CodeForm, period: u32) -> Setup {
    Setup::new(bytes(secret), algorithm, form, period).unwrap()
}

fn key(form: CodeForm, period: u32) -> Setup {
    let setup = Setup::from_key(KEY).unwrap();
    setup.with_codes(Algorithm::Sha1, form, period).unwrap()
}

fn code_at(setup: &Setup, seconds: i64) -> String {
    let codes = setup.codes(Time::from_unix(seconds).unwrap()).unwrap();
    codes.current.expose().to_owned()
}

/// An entry with these fields. Those with a key are marked as protected.
fn entry(fields: &[(&str, &str)]) -> EntryVersion {
    let mut version = EntryVersion::with_uuid(Uuid::ZERO);
    for (name, value) in fields {
        version.set_field(name, (*value).into(), is_secret_field(name));
    }
    version
}

fn content(version: &EntryVersion) -> Vec<(&str, &str)> {
    let fields = version.fields.iter();
    let fields = fields.map(|field| (field.name.expose(), field.value.expose()));
    fields.collect()
}

fn only(version: &EntryVersion) -> Setup {
    let mut stored = stored(version).unwrap();
    assert_eq!(stored.len(), 1);
    stored.remove(0).setup.unwrap()
}

fn problems(version: &EntryVersion) -> Vec<(Storage, SetupProblem)> {
    let stored = stored(version).unwrap().into_iter();
    stored
        .filter_map(|stored| Some((stored.storage, stored.setup.err()?)))
        .collect()
}

/// RFC 4226, appendix D, with the six digits of the table and with all ten of
/// the number behind them.
#[test]
fn vectors_of_rfc_4226() {
    let secret = b"12345678901234567890";
    let six = setup(secret, Algorithm::Sha1, CodeForm::Digits(6), 30);
    let ten = setup(secret, Algorithm::Sha1, CodeForm::Digits(10), 30);
    let codes = [
        ("755224", "1284755224"),
        ("287082", "1094287082"),
        ("359152", "0137359152"),
        ("969429", "1726969429"),
        ("338314", "1640338314"),
        ("254676", "0868254676"),
        ("287922", "1918287922"),
        ("162583", "0082162583"),
        ("399871", "0673399871"),
        ("520489", "0645520489"),
    ];
    for (counter, (short, long)) in (0..).zip(codes) {
        assert_eq!(six.code(counter).unwrap().expose(), short);
        assert_eq!(ten.code(counter).unwrap().expose(), long);
    }
}

/// RFC 6238, appendix B. The keys are those of the reference implementation:
/// as long as the result of the hash function.
#[test]
fn vectors_of_rfc_6238() {
    let digits = b"1234567890".repeat(7);
    let sha1 = setup(&digits[..20], Algorithm::Sha1, CodeForm::Digits(8), 30);
    let sha256 = setup(&digits[..32], Algorithm::Sha256, CodeForm::Digits(8), 30);
    let sha512 = setup(&digits[..64], Algorithm::Sha512, CodeForm::Digits(8), 30);
    for (time, codes) in [
        (59, ["94287082", "46119246", "90693936"]),
        (1_111_111_109, ["07081804", "68084774", "25091201"]),
        (1_111_111_111, ["14050471", "67062674", "99943326"]),
        (1_234_567_890, ["89005924", "91819424", "93441116"]),
        (2_000_000_000, ["69279037", "90698825", "38618901"]),
        (20_000_000_000, ["65353130", "77737706", "47863826"]),
    ] {
        let read = [&sha1, &sha256, &sha512].map(|setup| code_at(setup, time));
        assert_eq!(read, codes, "{time}");
    }
}

#[test]
fn the_next_code_follows_the_current_one() {
    for (form, period) in [
        (CodeForm::Digits(6), 30),
        (CodeForm::Digits(8), 1),
        (CodeForm::Steam, 30),
        (CodeForm::Digits(1), 86_400),
    ] {
        let setup = key(form, period);
        for start in [-86_401, -1, 0, 29, 30, 59, 1_700_000_000] {
            let time = |seconds: i64| Time::from_unix(seconds).unwrap();
            let codes = setup.codes(time(start)).unwrap();
            assert!((1..=period).contains(&codes.seconds_left));
            let left = i64::from(codes.seconds_left);
            let last = setup.codes(time(start + left - 1)).unwrap();
            assert_eq!(last.current, codes.current);
            assert_eq!(last.seconds_left, 1);
            let next = setup.codes(time(start + left)).unwrap();
            assert_eq!(next.current, codes.next);
            assert_eq!(next.seconds_left, period);
        }
    }
    let codes = key(CodeForm::Digits(6), 30);
    let codes = codes.codes(Time::from_unix(59).unwrap()).unwrap();
    assert_eq!(codes.seconds_left, 1);
}

#[test]
fn a_wrong_clock_never_ends_the_program() {
    for period in [1, 7, 86_400] {
        let setup = key(CodeForm::Digits(6), period);
        for seconds in [i64::MIN, i64::MIN + 1, -1, 0, i64::MAX - 1, i64::MAX] {
            let codes = setup.codes(Time::from_seconds(seconds)).unwrap();
            assert_eq!(codes.current.expose().len(), 6);
            assert!((1..=period).contains(&codes.seconds_left));
        }
    }
}

/// The characters stand for the number behind the code to the base 26,
/// beginning with the lowest place.
#[test]
fn codes_of_steam() {
    const CHARACTERS: &str = "23456789BCDFGHJKMNPQRTVWXY";
    let secret = b"12345678901234567890";
    let steam = setup(secret, Algorithm::Sha1, CodeForm::Steam, 30);
    // Ten digits are the whole number.
    let number = setup(secret, Algorithm::Sha1, CodeForm::Digits(10), 30);
    let number = |counter| number.code(counter).unwrap().expose().parse::<usize>();
    // See the vectors of RFC 4226.
    assert_eq!(number(0), Ok(1_284_755_224));
    assert_eq!(number(7), Ok(82_162_583));
    let mut seen = BTreeSet::new();
    for counter in 0..40 {
        let mut number = number(counter).unwrap();
        let code = steam.code(counter).unwrap();
        assert_eq!(code.expose().len(), 5);
        for character in code.expose().chars() {
            assert_eq!(CHARACTERS.find(character), Some(number % 26));
            number /= 26;
            seen.insert(character);
        }
    }
    assert_eq!(seen.len(), CHARACTERS.len(), "a character was never tried");
}

#[test]
fn values_out_of_range_are_refused() {
    let with = |secret: &[u8], algorithm, form, period| {
        Setup::new(bytes(secret), algorithm, form, period).err()
    };
    let six = CodeForm::Digits(6);
    for (result, problem) in [
        (with(b"", Algorithm::Sha1, six, 30), SetupProblem::NoSecret),
        (
            with(b"x", Algorithm::Sha1, CodeForm::Digits(0), 30),
            SetupProblem::Digits,
        ),
        (
            with(b"x", Algorithm::Sha1, CodeForm::Digits(11), 30),
            SetupProblem::Digits,
        ),
        (with(b"x", Algorithm::Sha1, six, 0), SetupProblem::Period),
        (
            with(b"x", Algorithm::Sha1, six, 86_401),
            SetupProblem::Period,
        ),
        (
            with(b"x", Algorithm::Sha512, CodeForm::Steam, 30),
            SetupProblem::Algorithm,
        ),
    ] {
        assert_eq!(result, Some(Error::OneTimeCode(problem)));
    }
    assert_eq!(Setup::from_key(" "), unusable(SetupProblem::NoSecret));
    assert_eq!(Setup::from_key("0"), unusable(SetupProblem::Secret));
}

#[test]
fn nothing_secret_is_in_the_debug_output() {
    let text = format!("otpauth://totp/Shop:anna?secret={KEY}&image=picture");
    let version = entry(&[("otp", &text)]);
    let setup = only(&version);
    let codes = setup.codes(Time::from_unix(0).unwrap()).unwrap();
    let output = format!("{setup:?} {:?} {codes:?}", stored(&version).unwrap());
    let code = codes.current.expose();
    for secret in [KEY, "Hello", "72, 101", "Shop", "anna", "picture", code] {
        assert!(!output.contains(secret), "{secret} in {output}");
    }
}

#[test]
fn the_fields_of_the_original_are_read_with_its_rules() {
    for (name, value) in [
        ("TimeOtp-Secret", "Hello!"),
        ("TimeOtp-Secret-Hex", "48656C6C6f21"),
        ("TimeOtp-Secret-Base32", "JBSWY3DPEE======"),
        ("TimeOtp-Secret-Base64", "SGVsbG8h"),
    ] {
        let setup = only(&entry(&[(name, value)]));
        assert_eq!(setup.secret().expose(), b"Hello!");
        assert_eq!(setup.form(), CodeForm::Digits(6));
        assert_eq!(setup.period(), 30);
        assert_eq!(setup.algorithm(), Algorithm::Sha1);
    }
    let with = |name: &str, value: &str| entry(&[("TimeOtp-Secret-Base32", KEY), (name, value)]);
    for (text, digits) in [
        ("8", 8),
        (" 7", 7),
        ("+7", 7),
        ("007", 7),
        ("1", 1),
        ("0", 6),
        ("", 6),
        ("six", 6),
        ("-1", 6),
        ("99999999999", 6),
    ] {
        let setup = only(&with("TimeOtp-Length", text));
        assert_eq!(setup.form(), CodeForm::Digits(digits), "{text}");
    }
    for (text, period) in [("60", 60), ("0", 30), ("x", 30), ("86400", 86_400)] {
        assert_eq!(
            only(&with("TimeOtp-Period", text)).period(),
            period,
            "{text}"
        );
    }
    for (text, algorithm) in [
        ("HMAC-SHA-1", Algorithm::Sha1),
        ("HMAC-SHA-256", Algorithm::Sha256),
        ("HMAC-SHA-512", Algorithm::Sha512),
    ] {
        assert_eq!(
            only(&with("TimeOtp-Algorithm", text)).algorithm(),
            algorithm
        );
    }
    for (name, text, problem) in [
        ("TimeOtp-Length", "9", SetupProblem::Digits),
        ("TimeOtp-Length", "262", SetupProblem::Digits),
        ("TimeOtp-Period", "86401", SetupProblem::Period),
        ("TimeOtp-Algorithm", "SHA256", SetupProblem::Algorithm),
        ("TimeOtp-Algorithm", "hmac-sha-256", SetupProblem::Algorithm),
    ] {
        assert_eq!(
            problems(&with(name, text)),
            [(Storage::Original, problem)],
            "{text}"
        );
    }
    let alone = entry(&[("TimeOtp-Period", "60")]);
    assert_eq!(
        problems(&alone),
        [(Storage::Original, SetupProblem::NoSecret)]
    );
}

#[test]
fn the_older_pair_is_read() {
    let pair = |settings: &str| entry(&[("TOTP Seed", KEY), ("TOTP Settings", settings)]);
    for (settings, form, period) in [
        ("", CodeForm::Digits(6), 30),
        ("30;6", CodeForm::Digits(6), 30),
        ("60;8", CodeForm::Digits(8), 60),
        ("30;S", CodeForm::Steam, 30),
        ("30;6;http://time.example.org", CodeForm::Digits(6), 30),
        ("45", CodeForm::Digits(6), 45),
    ] {
        let setup = only(&pair(settings));
        assert_eq!((setup.form(), setup.period()), (form, period), "{settings}");
    }
    assert_eq!(only(&entry(&[("TOTP Seed", KEY)])).period(), 30);
    for (settings, problem) in [
        ("x;6", SetupProblem::Period),
        ("0;6", SetupProblem::Period),
        ("30;x", SetupProblem::Digits),
        ("30;11", SetupProblem::Digits),
    ] {
        assert_eq!(
            problems(&pair(settings)),
            [(Storage::SeedAndSettings, problem)],
            "{settings}"
        );
    }
    let alone = entry(&[("TOTP Settings", "30;6")]);
    assert_eq!(
        problems(&alone),
        [(Storage::SeedAndSettings, SetupProblem::NoSecret)]
    );
}

#[test]
fn several_setups_are_returned_in_order_and_compared() {
    assert!(
        stored(&entry(&[("Title", "x"), ("TimeOtp-Period", "")]))
            .unwrap()
            .is_empty()
    );
    assert!(agree(&[]));

    let address = format!("otpauth://totp/x?secret={KEY}");
    let all = |seed: &str, length: &str| {
        let version = entry(&[
            ("TOTP Seed", seed),
            ("otp", &address),
            ("TimeOtp-Secret-Base32", KEY),
            ("TimeOtp-Length", length),
        ]);
        stored(&version).unwrap()
    };
    let same = all(KEY, "6");
    let order: Vec<Storage> = same.iter().map(|stored| stored.storage).collect();
    let expected = [
        Storage::Original,
        Storage::Address,
        Storage::SeedAndSettings,
    ];
    assert_eq!(order, expected);
    assert!(agree(&same));
    assert!(!agree(&all(KEY, "8")));
    assert!(!agree(&all("AAAAAAAA", "6")));
    // One of them cannot be used.
    assert!(!agree(&all("1", "6")));
    assert!(!agree(&all(KEY, "9")));

    // Two keys in the fields of the original.
    let two = entry(&[("TimeOtp-Secret-Base32", KEY), ("TimeOtp-Secret", "Hello!")]);
    let two = stored(&two).unwrap();
    assert_eq!(two.len(), 2);
    assert_eq!(two[0].setup.as_ref().unwrap().secret().expose(), b"Hello!");
    assert!(!agree(&two));

    let broken = entry(&[("otp", "x")]);
    assert_eq!(
        problems(&broken),
        [(Storage::Address, SetupProblem::NotAnAddress)]
    );
    assert!(agree(&stored(&broken).unwrap()));
}

#[test]
fn a_new_setup_is_written_in_both_forms() {
    let mut version = entry(&[("Title", "My Shop"), ("UserName", "anna@example.org")]);
    store(&mut version, &key(CodeForm::Digits(6), 30)).unwrap();
    assert_eq!(
        content(&version)[2..],
        [
            ("TimeOtp-Secret-Base32", KEY),
            (
                "otp",
                "otpauth://totp/My%20Shop:anna%40example.org\
                 ?secret=JBSWY3DPEHPK3PXP&period=30&digits=6&issuer=My%20Shop"
            ),
        ]
    );
    assert!(version.fields[2..].iter().all(|field| field.protected));
    assert!(agree(&stored(&version).unwrap()));

    let mut version = entry(&[("Title", "My Shop")]);
    let setup = setup(b"Hello!", Algorithm::Sha256, CodeForm::Digits(8), 60);
    let setup = setup.with_name("Shop".into(), "anna".into());
    store(&mut version, &setup).unwrap();
    assert_eq!(
        content(&version)[1..],
        [
            ("TimeOtp-Secret-Base32", "JBSWY3DPEE"),
            ("TimeOtp-Length", "8"),
            ("TimeOtp-Period", "60"),
            ("TimeOtp-Algorithm", "HMAC-SHA-256"),
            (
                "otp",
                "otpauth://totp/Shop:anna\
                 ?secret=JBSWY3DPEE&period=60&digits=8&issuer=Shop&algorithm=SHA256"
            ),
        ]
    );
    let protected: Vec<bool> = version.fields.iter().map(|field| field.protected).collect();
    assert_eq!(protected, [false, true, false, false, false, true]);
}

#[test]
fn what_the_original_cannot_express_is_written_as_an_address_only() {
    for form in [CodeForm::Steam, CodeForm::Digits(9), CodeForm::Digits(10)] {
        let mut version = entry(&[]);
        store(&mut version, &key(form, 30)).unwrap();
        assert_eq!(version.fields.len(), 1);
        assert_eq!(version.fields[0].name.expose(), "otp");
        assert_eq!(only(&version).form(), form);

        // The fields of the original would show wrong codes.
        let mut version = entry(&[
            ("TimeOtp-Secret-Hex", "00"),
            ("TimeOtp-Length", "8"),
            ("TimeOtp-Period", "60"),
            ("TimeOtp-Algorithm", "HMAC-SHA-1"),
            ("Notes", "stay"),
        ]);
        store(&mut version, &key(form, 30)).unwrap();
        let names: Vec<&str> = content(&version).iter().map(|field| field.0).collect();
        assert_eq!(names, ["Notes", "otp"]);
        assert_eq!(only(&version).form(), form);
    }

    // The older pair knows only SHA-1, but it knows Steam and ten digits.
    let pair = entry(&[("TOTP Seed", "AAAA"), ("TOTP Settings", "60;6;more;x")]);
    let mut version = pair.clone();
    store(&mut version, &key(CodeForm::Steam, 30)).unwrap();
    assert_eq!(
        content(&version),
        [("TOTP Seed", KEY), ("TOTP Settings", "30;S;more;x")]
    );
    let mut version = pair.clone();
    store(&mut version, &key(CodeForm::Steam, 60)).unwrap();
    assert_eq!(version.fields.len(), 1);
    assert_eq!(only(&version).period(), 60);
    let mut version = pair.clone();
    let sha256 = setup(b"Hello!", Algorithm::Sha256, CodeForm::Digits(6), 30);
    store(&mut version, &sha256).unwrap();
    assert_eq!(version.fields.len(), 1);
    assert!(only(&version).gives_same_codes_as(&sha256));
}

#[test]
fn a_change_writes_every_form_that_is_there_and_no_other() {
    let address = "otpauth://totp/Old:name?secret=AAAA&image=x";
    let forms: [&[(&str, &str)]; 3] = [
        &[("TimeOtp-Secret-Base32", "AAAA"), ("TimeOtp-Length", "7")],
        &[("otp", address)],
        &[("TOTP Seed", "AAAA"), ("TOTP Settings", "60;7")],
    ];
    let new = key(CodeForm::Digits(8), 45);
    for selection in 1..8usize {
        let used = (0..3).filter(|form| selection & (1 << form) != 0);
        let fields: Vec<(&str, &str)> =
            used.clone().flat_map(|form| forms[form]).copied().collect();
        let mut version = entry(&fields);
        store(&mut version, &new).unwrap();
        let after = stored(&version).unwrap();
        assert_eq!(after.len(), used.count());
        for stored in &after {
            assert!(stored.setup.as_ref().unwrap().gives_same_codes_as(&new));
        }
        assert!(agree(&after));
        assert!(
            version
                .fields
                .iter()
                .all(|f| f.protected == is_secret_field(f.name.expose()))
        );
        if selection & 2 != 0 {
            assert_eq!(
                version.text("otp"),
                "otpauth://totp/Old:name\
                 ?secret=JBSWY3DPEHPK3PXP&period=45&digits=8&issuer=Old&image=x"
            );
        }
    }
}

#[test]
fn the_key_keeps_the_spelling_it_has() {
    let new = setup(b"new", Algorithm::Sha1, CodeForm::Digits(6), 30);
    for (name, before, after) in [
        ("TimeOtp-Secret", "old", "new"),
        ("TimeOtp-Secret-Hex", "00", "6E6577"),
        ("TimeOtp-Secret-Base32", "AAAA", "NZSXO"),
        ("TimeOtp-Secret-Base64", "AAAA", "bmV3"),
    ] {
        let mut version = entry(&[(name, before)]);
        store(&mut version, &new).unwrap();
        assert_eq!(content(&version), [(name, after)]);
    }
    // A key that is no text, or none that a file can contain.
    for secret in [&b"\xFF\xFE"[..], b"a\0b", b"a\r\n", "\u{FFFE}".as_bytes()] {
        let mut version = entry(&[("TimeOtp-Secret", "old")]);
        let new = setup(secret, Algorithm::Sha1, CodeForm::Digits(6), 30);
        store(&mut version, &new).unwrap();
        assert_eq!(content(&version)[0].0, "TimeOtp-Secret-Base32");
        assert_eq!(version.fields.len(), 1);
        assert_eq!(only(&version), new);
    }
    // Of several keys only one stays, or the old one would still be found.
    let mut version = entry(&[
        ("TimeOtp-Secret-Base32", "AAAA"),
        ("TimeOtp-Secret-Hex", "01"),
        ("TimeOtp-Secret-Base64", "AAAA"),
    ]);
    store(&mut version, &new).unwrap();
    assert_eq!(content(&version), [("TimeOtp-Secret-Hex", "6E6577")]);
}

#[test]
fn a_list_of_values_stays_one() {
    let mut version = entry(&[("Title", "Shop"), ("otp", "key=AAAA&size=6&note=1")]);
    store(&mut version, &key(CodeForm::Digits(8), 30)).unwrap();
    assert_eq!(
        version.text("otp"),
        "key=JBSWY3DPEHPK3PXP&step=30&size=8&otpHashMode=Sha1&note=1"
    );
    store(&mut version, &key(CodeForm::Steam, 30)).unwrap();
    assert_eq!(
        version.text("otp"),
        "otpauth://totp/Shop:?secret=JBSWY3DPEHPK3PXP&period=30&digits=5&issuer=Shop&encoder=steam"
    );
}

#[test]
fn an_unusable_address_is_replaced() {
    let mut version = entry(&[("Title", "Shop"), ("UserName", "anna"), ("otp", "broken")]);
    let setup = key(CodeForm::Digits(6), 30);
    store(&mut version, &setup).unwrap();
    let after = only(&version);
    assert!(after.gives_same_codes_as(&setup));
    assert_eq!(after.issuer().expose(), "Shop");
    assert_eq!(after.account().expose(), "anna");
}

#[test]
fn fields_with_a_key_become_protected() {
    let mut version = entry(&[]);
    // As another program may have left them: not marked, and twice.
    for name in ["TimeOtp-Secret-Base32", "otp", "TOTP Seed", "otp"] {
        version.fields.push(Field {
            name: name.into(),
            value: if name == "otp" {
                "x".into()
            } else {
                "AAAA".into()
            },
            protected: false,
            unknown: Unknown::default(),
        });
    }
    store(&mut version, &key(CodeForm::Digits(6), 30)).unwrap();
    assert_eq!(version.fields.len(), 4);
    for field in &version.fields {
        assert_eq!(field.protected, field.name.expose() != "TOTP Settings");
    }
}

#[test]
fn nothing_of_a_setup_stays_after_removing() {
    let kept = [
        ("Title", "x"),
        ("HmacOtp-Secret-Base32", "AAAA"),
        ("HmacOtp-Counter", "1"),
        ("otp-note", "own field"),
        ("OTP", "own field"),
    ];
    let mut version = entry(&kept);
    for name in [
        "TimeOtp-Secret",
        "TimeOtp-Secret-Hex",
        "TimeOtp-Secret-Base32",
        "TimeOtp-Secret-Base64",
        "TimeOtp-Length",
        "TimeOtp-Period",
        "TimeOtp-Algorithm",
        "otp",
        "TOTP Seed",
        "TOTP Settings",
    ] {
        version.set_field(name, "1".into(), true);
    }
    remove(&mut version);
    assert_eq!(content(&version), kept);
    assert!(stored(&version).unwrap().is_empty());
}

/// The key in the field may be the only one there is.
#[test]
fn removing_keeps_an_address_for_codes_with_a_counter() {
    for (address, is_kept) in [
        ("otpauth://hotp/a?secret=AAAA&counter=1", true),
        (" OTPAuth://HOTP/a?secret=AAAA&counter=1\n", true),
        ("otpauth://hotp", true),
        ("otpauth://hotp/a?secret=not+a+key", true),
        ("key=AAAA&type=Hotp&counter=1", true),
        ("otpauth://totp/hotp?secret=AAAA", false),
        ("otpauth://totp/a?secret=AAAA&type=hotp", false),
        ("otpauth://hotp2/a?secret=AAAA", false),
        ("https://hotp/a?secret=AAAA", false),
        ("key=AAAA&type=totp", false),
        ("key=AAAA", false),
        ("hotp", false),
        ("", false),
    ] {
        let mut version = entry(&[("Title", "x"), ("TOTP Seed", "AAAA"), ("otp", address)]);
        remove(&mut version);
        let expected = [("Title", "x"), ("otp", address)];
        assert_eq!(content(&version), expected[..1 + usize::from(is_kept)]);
    }
}

/// It is not overwritten by a setup of another kind, not even if there is no
/// other place for that.
#[test]
fn storing_keeps_an_address_for_codes_with_a_counter() {
    const COUNTER: (&str, &str) = ("otp", "otpauth://hotp/a?secret=AAAA&counter=1");
    let digits = |digits| key(CodeForm::Digits(digits), 30);
    let original = ("TimeOtp-Secret-Base32", KEY);
    let pair = ("TOTP Seed", KEY);
    for (before, setup, expected) in [
        (&[COUNTER][..], digits(6), Some(vec![COUNTER, original])),
        (
            &[COUNTER, ("TimeOtp-Secret-Base32", "AAAA")],
            digits(6),
            Some(vec![COUNTER, original]),
        ),
        (
            &[COUNTER, ("TOTP Seed", "AAAA")],
            digits(6),
            Some(vec![COUNTER, pair, ("TOTP Settings", "30;6")]),
        ),
        (
            &[COUNTER, ("TOTP Seed", "AAAA")],
            key(CodeForm::Steam, 30),
            Some(vec![COUNTER, pair, ("TOTP Settings", "30;S")]),
        ),
        (&[COUNTER], key(CodeForm::Steam, 30), None),
        (&[COUNTER], digits(9), None),
        (
            &[COUNTER, ("TimeOtp-Secret-Base32", "AAAA")],
            digits(9),
            None,
        ),
    ] {
        let mut version = entry(before);
        let result = store(&mut version, &setup);
        match expected {
            Some(expected) => {
                result.unwrap();
                assert_eq!(content(&version), expected);
            }
            None => {
                let problem = Error::OneTimeCode(SetupProblem::CounterBased);
                assert_eq!(result.unwrap_err(), problem);
                assert_eq!(content(&version), before);
            }
        }
    }
}

#[test]
fn fields_with_a_key_are_known() {
    for name in [
        "otp",
        "TOTP Seed",
        "TimeOtp-Secret",
        "TimeOtp-Secret-Hex",
        "HmacOtp-Secret-Base32",
    ] {
        assert!(is_secret_field(name), "{name}");
    }
    for name in [
        "TOTP Settings",
        "TimeOtp-Period",
        "HmacOtp-Counter",
        "Otp",
        field_name::PASSWORD,
    ] {
        assert!(!is_secret_field(name), "{name}");
    }
}

/// The codes choose the text that the user sees.
#[test]
fn problems_have_their_codes() {
    for (problem, code) in [
        (SetupProblem::NotAnAddress, "not-an-address"),
        (SetupProblem::CounterBased, "counter-based"),
        (SetupProblem::UnknownType, "unknown-type"),
        (SetupProblem::NoSecret, "no-secret"),
        (SetupProblem::Secret, "secret"),
        (SetupProblem::Algorithm, "algorithm"),
        (SetupProblem::Digits, "digits"),
        (SetupProblem::Period, "period"),
        (SetupProblem::Form, "form"),
    ] {
        let error = Error::OneTimeCode(problem);
        assert_eq!(error.code(), format!("one-time-code-{code}"));
    }
}
