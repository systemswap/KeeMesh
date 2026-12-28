//! The parameters of the key derivation as they stand in the header.

use super::dictionary::{VariantDictionary, VariantValue};
use crate::{
    crypto::{AesKdf, Argon2, Argon2Variant, Argon2Version, KdfParams},
    error::{Error, KdfParameter, ParameterProblem, Result},
    memory::copy_of,
};

const AES_KDF: [u8; 16] = *b"\xC9\xD9\xF3\x9A\x62\x8A\x44\x60\xBF\x74\x0D\x08\xC1\x8A\x4F\xEA";
/// A second identifier for AES-KDF that some programs know. The specification
/// does not mention it. Files with it are read like those with the first one
/// and written with the first one, which every program understands.
const AES_KDF_ALIAS: [u8; 16] =
    *b"\x7C\x02\xBB\x82\x79\xA7\x4A\xC0\x92\x7D\x11\x4A\x00\x64\x82\x38";
const ARGON2D: [u8; 16] = *b"\xEF\x63\x6D\xDF\x8C\x29\x44\x4B\x91\xF7\xA9\xA4\x03\xE3\x0A\x0C";
const ARGON2ID: [u8; 16] = *b"\x9E\x29\x8B\x19\x56\xDB\x47\x73\xB2\x3D\xFC\x3E\xC6\xF0\xA1\xE6";

const IDENTIFIER: &str = "$UUID";
const SALT: &str = "S";
const ROUNDS: &str = "R";
const VERSION: &str = "V";
const ITERATIONS: &str = "I";
const MEMORY: &str = "M";
const PARALLELISM: &str = "P";
const SECRET_KEY: &str = "K";
const ASSOCIATED_DATA: &str = "A";

fn wrong<T>(parameter: KdfParameter, problem: ParameterProblem) -> Result<T> {
    Err(Error::KdfParameter { parameter, problem })
}

/// Interprets the dictionary and checks the ranges of the specification.
///
/// A parameter that is missing, occurs twice, has another type or is not
/// known is an error of its own. None of them is ignored: each could change
/// the derived key.
pub(super) fn parse(dictionary: &VariantDictionary) -> Result<KdfParams> {
    let mut fields = Fields::sort(dictionary)?;
    let identifier = fields.bytes(IDENTIFIER, KdfParameter::Identifier)?;
    let Ok(identifier) = <[u8; 16]>::try_from(identifier) else {
        return wrong(KdfParameter::Identifier, ParameterProblem::WrongType);
    };
    let params = match identifier {
        AES_KDF | AES_KDF_ALIAS => {
            let salt = fields.bytes(SALT, KdfParameter::Salt)?;
            let Ok(salt) = salt.try_into() else {
                return wrong(KdfParameter::Salt, ParameterProblem::OutOfRange);
            };
            KdfParams::Aes(AesKdf {
                salt,
                rounds: fields.u64(ROUNDS, KdfParameter::Rounds)?,
            })
        }
        ARGON2D => KdfParams::Argon2(fields.argon2(Argon2Variant::D)?),
        ARGON2ID => KdfParams::Argon2(fields.argon2(Argon2Variant::Id)?),
        other => return Err(Error::UnknownKdf(other)),
    };
    if !fields.0.is_empty() {
        return wrong(KdfParameter::Unknown, ParameterProblem::NotSupported);
    }
    params.validate()?;
    Ok(params)
}

/// The items that have not been taken yet.
struct Fields<'a>(Vec<(&'a str, &'a VariantValue)>);

impl<'a> Fields<'a> {
    fn sort(dictionary: &'a VariantDictionary) -> Result<Self> {
        let mut items: Vec<(&str, &VariantValue)> = dictionary.iter().collect();
        items.sort_by_key(|(name, _)| *name);
        for pair in items.windows(2) {
            if let [(a, _), (b, _)] = pair
                && a == b
            {
                return wrong(named(a), ParameterProblem::Duplicate);
            }
        }
        Ok(Self(items))
    }

    fn take(&mut self, name: &str) -> Option<&'a VariantValue> {
        let index = self.0.iter().position(|(other, _)| *other == name)?;
        Some(self.0.swap_remove(index).1)
    }

    fn need(&mut self, name: &str, parameter: KdfParameter) -> Result<&'a VariantValue> {
        match self.take(name) {
            Some(value) => Ok(value),
            None => wrong(parameter, ParameterProblem::Missing),
        }
    }

    fn bytes(&mut self, name: &str, parameter: KdfParameter) -> Result<&'a [u8]> {
        match self.need(name, parameter)? {
            VariantValue::Bytes(bytes) => Ok(bytes),
            _ => wrong(parameter, ParameterProblem::WrongType),
        }
    }

    fn optional_bytes(&mut self, name: &str, parameter: KdfParameter) -> Result<Option<Vec<u8>>> {
        match self.take(name) {
            None => Ok(None),
            Some(VariantValue::Bytes(bytes)) => copy_of(bytes).map(Some),
            Some(_) => wrong(parameter, ParameterProblem::WrongType),
        }
    }

    fn u32(&mut self, name: &str, parameter: KdfParameter) -> Result<u32> {
        match self.need(name, parameter)? {
            VariantValue::UInt32(value) => Ok(*value),
            _ => wrong(parameter, ParameterProblem::WrongType),
        }
    }

    fn u64(&mut self, name: &str, parameter: KdfParameter) -> Result<u64> {
        match self.need(name, parameter)? {
            VariantValue::UInt64(value) => Ok(*value),
            _ => wrong(parameter, ParameterProblem::WrongType),
        }
    }

    fn argon2(&mut self, variant: Argon2Variant) -> Result<Argon2> {
        let version = self.u32(VERSION, KdfParameter::Version)?;
        let Some(version) = Argon2Version::from_number(version) else {
            return wrong(KdfParameter::Version, ParameterProblem::OutOfRange);
        };
        Ok(Argon2 {
            variant,
            version,
            salt: copy_of(self.bytes(SALT, KdfParameter::Salt)?)?,
            memory: self.u64(MEMORY, KdfParameter::Memory)?,
            iterations: self.u64(ITERATIONS, KdfParameter::Iterations)?,
            parallelism: self.u32(PARALLELISM, KdfParameter::Parallelism)?,
            secret_key: self.optional_bytes(SECRET_KEY, KdfParameter::SecretKey)?,
            associated_data: self.optional_bytes(ASSOCIATED_DATA, KdfParameter::AssociatedData)?,
        })
    }
}

fn named(name: &str) -> KdfParameter {
    match name {
        IDENTIFIER => KdfParameter::Identifier,
        SALT => KdfParameter::Salt,
        ROUNDS => KdfParameter::Rounds,
        VERSION => KdfParameter::Version,
        ITERATIONS => KdfParameter::Iterations,
        MEMORY => KdfParameter::Memory,
        PARALLELISM => KdfParameter::Parallelism,
        SECRET_KEY => KdfParameter::SecretKey,
        ASSOCIATED_DATA => KdfParameter::AssociatedData,
        _ => KdfParameter::Unknown,
    }
}

/// The dictionary for the header.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(super) fn write(params: &KdfParams) -> Result<VariantDictionary> {
    let mut out = VariantDictionary::new();
    match params {
        KdfParams::Aes(params) => {
            out.set(IDENTIFIER, VariantValue::Bytes(AES_KDF.to_vec()));
            out.set(ROUNDS, VariantValue::UInt64(params.rounds));
            out.set(SALT, VariantValue::Bytes(params.salt.to_vec()));
        }
        KdfParams::Argon2(params) => {
            let identifier = match params.variant {
                Argon2Variant::D => ARGON2D,
                Argon2Variant::Id => ARGON2ID,
            };
            out.set(IDENTIFIER, VariantValue::Bytes(identifier.to_vec()));
            out.set(VERSION, VariantValue::UInt32(params.version.number()));
            out.set(SALT, VariantValue::Bytes(copy_of(&params.salt)?));
            out.set(ITERATIONS, VariantValue::UInt64(params.iterations));
            out.set(MEMORY, VariantValue::UInt64(params.memory));
            out.set(PARALLELISM, VariantValue::UInt32(params.parallelism));
            if let Some(key) = &params.secret_key {
                out.set(SECRET_KEY, VariantValue::Bytes(copy_of(key)?));
            }
            if let Some(data) = &params.associated_data {
                out.set(ASSOCIATED_DATA, VariantValue::Bytes(copy_of(data)?));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use VariantValue::{Bytes, UInt32, UInt64};

    fn argon2() -> VariantDictionary {
        let mut out = VariantDictionary::new();
        out.set("$UUID", Bytes(ARGON2ID.to_vec()));
        out.set("I", UInt64(2));
        out.set("M", UInt64(1 << 20));
        out.set("P", UInt32(2));
        out.set("S", Bytes(vec![7; 32]));
        out.set("V", UInt32(0x13));
        out
    }

    fn aes() -> VariantDictionary {
        let mut out = VariantDictionary::new();
        out.set("$UUID", Bytes(AES_KDF.to_vec()));
        out.set("R", UInt64(6000));
        out.set("S", Bytes(vec![7; 32]));
        out
    }

    fn without(from: &VariantDictionary, name: &str) -> VariantDictionary {
        let mut out = VariantDictionary::new();
        for (other, value) in from.iter().filter(|(other, _)| *other != name) {
            out.set(other, value.clone());
        }
        out
    }

    fn with(from: &VariantDictionary, name: &str, value: VariantValue) -> VariantDictionary {
        let mut out = from.clone();
        out.set(name, value);
        out
    }

    #[test]
    fn parameters_come_back() {
        let full = with(
            &with(&argon2(), "K", Bytes(vec![1, 2, 3])),
            "A",
            Bytes(vec![4]),
        );
        for dictionary in [argon2(), aes(), full] {
            let params = parse(&dictionary).unwrap();
            let written = write(&params).unwrap();
            assert_eq!(parse(&written).unwrap(), params);
            for (name, value) in dictionary.iter() {
                assert_eq!(written.get(name), Some(value), "{name}");
            }
            assert_eq!(written.iter().count(), dictionary.iter().count());
        }
    }

    #[test]
    fn both_identifiers_of_aes_kdf_are_read() {
        let other = with(&aes(), "$UUID", Bytes(AES_KDF_ALIAS.to_vec()));
        assert_eq!(parse(&other), parse(&aes()));
        let written = write(&parse(&other).unwrap()).unwrap();
        assert_eq!(written.get("$UUID"), Some(&Bytes(AES_KDF.to_vec())));
    }

    #[test]
    fn missing_and_mistyped_parameters() {
        for good in [argon2(), aes()] {
            for (name, _) in good.iter() {
                let parameter = named(name);
                assert_eq!(
                    parse(&without(&good, name)),
                    wrong(parameter, ParameterProblem::Missing)
                );
                let text = VariantValue::String("1".into());
                assert_eq!(
                    parse(&with(&good, name, text)),
                    wrong(parameter, ParameterProblem::WrongType)
                );
            }
        }
        let signed = with(&argon2(), "I", VariantValue::Int64(2));
        assert_eq!(
            parse(&signed),
            wrong(KdfParameter::Iterations, ParameterProblem::WrongType)
        );
        for name in ["K", "A"] {
            assert_eq!(
                parse(&with(&argon2(), name, UInt32(1))),
                wrong(named(name), ParameterProblem::WrongType)
            );
        }
        let short = with(&aes(), "$UUID", Bytes(vec![1; 15]));
        assert_eq!(
            parse(&short),
            wrong(KdfParameter::Identifier, ParameterProblem::WrongType)
        );
    }

    #[test]
    fn unknown_things_are_never_ignored() {
        let unknown = wrong(KdfParameter::Unknown, ParameterProblem::NotSupported);
        assert_eq!(parse(&with(&argon2(), "X", UInt32(1))), unknown);
        assert_eq!(parse(&with(&aes(), "X", UInt32(1))), unknown);
        // A parameter of the other key derivation is as unknown here.
        assert_eq!(parse(&with(&aes(), "M", UInt64(8192))), unknown);
        let other = with(&aes(), "$UUID", Bytes(vec![9; 16]));
        assert_eq!(parse(&other), Err(Error::UnknownKdf([9; 16])));
    }

    #[test]
    fn duplicates_are_refused() {
        // `set` cannot make one, a file can.
        let mut data = argon2().write().unwrap().unwrap();
        data.pop();
        data.extend([0x04, 1, 0, 0, 0, b'P', 4, 0, 0, 0, 1, 0, 0, 0, 0]);
        let twice = VariantDictionary::parse(&data).unwrap();
        assert_eq!(
            parse(&twice),
            wrong(KdfParameter::Parallelism, ParameterProblem::Duplicate)
        );
    }

    #[test]
    fn values_outside_the_specification() {
        use KdfParameter::{Iterations, Memory, Parallelism, Salt, Version};
        let range = ParameterProblem::OutOfRange;
        for (name, value, parameter) in [
            ("S", Bytes(vec![1; 7]), Salt),
            ("I", UInt64(0), Iterations),
            ("I", UInt64(1 << 32), Iterations),
            ("M", UInt64(8191), Memory),
            ("M", UInt64(1 << 31), Memory),
            ("P", UInt32(0), Parallelism),
            ("P", UInt32(1 << 24), Parallelism),
            ("V", UInt32(0), Version),
            ("V", UInt32(0x11), Version),
            ("V", UInt32(0x14), Version),
        ] {
            assert_eq!(
                parse(&with(&argon2(), name, value.clone())),
                wrong(parameter, range),
                "{name} {value:?}"
            );
        }
        for len in [0, 31, 33] {
            assert_eq!(
                parse(&with(&aes(), "S", Bytes(vec![1; len]))),
                wrong(Salt, range)
            );
        }
    }
}
