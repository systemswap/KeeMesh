//! The composite key of a database (KDBX-18).
//!
//! A database is locked with a list of components: a master password, a key
//! file or both, later also a hardware key. [`CompositeKey`] holds this list
//! for as long as a session is open. It does not hold the master password,
//! only its hash, so the text can be overwritten as soon as the component
//! exists (SEC-45), and files with any salt can still be opened (KDBX-13a).

mod component;
mod key_file;

pub use component::{ComponentKind, Contribution, FileContext, KeyComponent, PasswordKey};
pub use key_file::{KeyFile, MAX_KEY_FILE_SIZE};

use core::fmt;

use crate::{
    crypto::sha256_key,
    error::{Error, Result},
    secret::{SecretBytes, SecretKey},
    stack::leave_no_trace,
};

/// The components that lock a database.
pub struct CompositeKey {
    /// Never empty, in the order in which the format combines them.
    components: Vec<Box<dyn KeyComponent>>,
}

impl CompositeKey {
    /// A key from these components. Their order does not matter: the format
    /// prescribes the order in which they are combined.
    ///
    /// # Errors
    ///
    /// [`Error::NoKey`] if there is no component. Such a key would be the
    /// same for everybody.
    pub fn new(mut components: Vec<Box<dyn KeyComponent>>) -> Result<Self> {
        if components.is_empty() {
            return Err(Error::NoKey);
        }
        // The sort keeps the order of components of the same kind.
        components.sort_by_key(|component| component.kind());
        Ok(Self { components })
    }

    /// The kinds of the components, for messages.
    pub fn kinds(&self) -> impl Iterator<Item = ComponentKind> {
        self.components.iter().map(|component| component.kind())
    }

    /// The composite key for one file, ready for the key derivation: the
    /// SHA-256 of what the components contribute.
    ///
    /// # Errors
    ///
    /// * [`Error::KeyComponentPending`] if a component waits for the user;
    ///   the call can be repeated when the answer is there,
    /// * [`Error::KeyComponentMissing`] if a component is not at hand,
    /// * the error of the component otherwise.
    pub fn combine(&self, file: &FileContext<'_>) -> Result<SecretKey<32>> {
        let mut parts: Vec<SecretBytes> = Vec::new();
        for component in &self.components {
            parts.push(match component.contribute(file)? {
                Contribution::Ready(part) => part,
                Contribution::Pending => {
                    return Err(Error::KeyComponentPending(component.kind()));
                }
                Contribution::Missing => {
                    return Err(Error::KeyComponentMissing(component.kind()));
                }
            });
        }
        let parts: Vec<&[u8]> = parts.iter().map(SecretBytes::expose).collect();
        Ok(sha256_key(&parts))
    }

    /// Whether both open the same files: the master password, the key file and
    /// everything else are the same (PW-11).
    ///
    /// The keys that were derived from them cannot tell, because another salt
    /// gives another one. The components are asked once more for `file`, which
    /// can be any file.
    ///
    /// # Errors
    ///
    /// Those of [`CompositeKey::combine`]. There is none if both are the same
    /// object.
    pub fn is_same(&self, other: &Self, file: &FileContext<'_>) -> Result<bool> {
        if core::ptr::eq(self, other) {
            return Ok(true);
        }
        leave_no_trace(|| Ok(self.combine(file)?.expose() == other.combine(file)?.expose()))
    }
}

impl fmt::Debug for CompositeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CompositeKey")?;
        f.debug_list().entries(self.kinds()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{crypto::sha256, secret::SecretText};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn password(text: &str) -> Box<dyn KeyComponent> {
        Box::new(PasswordKey::new(&SecretText::from(text.to_string())))
    }

    fn key_file(content: &[u8]) -> Box<dyn KeyComponent> {
        Box::new(KeyFile::parse(content).unwrap())
    }

    fn combined(components: Vec<Box<dyn KeyComponent>>) -> Vec<u8> {
        CompositeKey::new(components)
            .unwrap()
            .combine(&FileContext::new(&[9; 32]))
            .unwrap()
            .expose()
            .to_vec()
    }

    #[test]
    fn combines_hash_of_password_and_key_of_key_file() {
        let secret = "Pässword €";
        let hash = sha256(&[secret.as_bytes()]);
        let raw = [5; 32];
        assert_eq!(combined(vec![password(secret)]), sha256(&[&hash]));
        assert_eq!(combined(vec![key_file(&raw)]), sha256(&[&raw]));
        let both = sha256(&[&hash, &raw]);
        assert_eq!(combined(vec![password(secret), key_file(&raw)]), both);
        assert_eq!(combined(vec![key_file(&raw), password(secret)]), both);
        // An empty password is a component, no password is none.
        assert_eq!(
            combined(vec![password(""), key_file(&raw)]),
            sha256(&[&sha256(&[b""]), &raw])
        );
    }

    #[test]
    fn a_key_without_components_is_refused() {
        assert_eq!(CompositeKey::new(Vec::new()).unwrap_err(), Error::NoKey);
    }

    /// Stands for a hardware key: its answer depends on the file, comes later
    /// and only while it is plugged in.
    struct HardwareKey {
        plugged_in: AtomicBool,
        touched: AtomicBool,
    }

    impl KeyComponent for &'static HardwareKey {
        fn kind(&self) -> ComponentKind {
            ComponentKind::Provider
        }

        fn contribute(&self, file: &FileContext<'_>) -> Result<Contribution> {
            Ok(if !self.plugged_in.load(Ordering::Relaxed) {
                Contribution::Missing
            } else if !self.touched.load(Ordering::Relaxed) {
                Contribution::Pending
            } else {
                Contribution::Ready(SecretBytes::copy_of(&sha256(&[b"answer", file.salt()]))?)
            })
        }
    }

    #[test]
    fn a_component_can_depend_on_the_file_wait_and_be_missing() {
        static DEVICE: HardwareKey = HardwareKey {
            plugged_in: AtomicBool::new(false),
            touched: AtomicBool::new(false),
        };
        let key = CompositeKey::new(vec![Box::new(&DEVICE), password("p")]).unwrap();
        let salt = [1; 32];
        let ask = |salt: &[u8]| key.combine(&FileContext::new(salt));
        assert_eq!(
            ask(&salt).unwrap_err(),
            Error::KeyComponentMissing(ComponentKind::Provider)
        );
        DEVICE.plugged_in.store(true, Ordering::Relaxed);
        assert_eq!(
            ask(&salt).unwrap_err(),
            Error::KeyComponentPending(ComponentKind::Provider)
        );
        DEVICE.touched.store(true, Ordering::Relaxed);
        let expected = sha256(&[&sha256(&[b"p"]), &sha256(&[b"answer", &salt])]);
        assert_eq!(ask(&salt).unwrap().expose(), &expected);
        assert_ne!(ask(&[2; 32]).unwrap().expose(), &expected);
    }

    #[test]
    fn keys_from_the_same_components_are_the_same() {
        let key = |components| CompositeKey::new(components).unwrap();
        let file = FileContext::new(&[9; 32]);
        let own = key(vec![password("p"), key_file(b"file")]);
        assert_eq!(own.is_same(&own, &file), Ok(true));
        let again = key(vec![key_file(b"file"), password("p")]);
        assert_eq!(own.is_same(&again, &file), Ok(true));
        for other in [
            vec![password("P"), key_file(b"file")],
            vec![password("p"), key_file(b"another")],
            vec![password("p")],
            vec![key_file(b"file")],
        ] {
            let other = key(other);
            assert_eq!(own.is_same(&other, &file), Ok(false));
            assert_eq!(other.is_same(&own, &file), Ok(false));
        }
    }

    /// "Another one" would be a guess.
    #[test]
    fn a_key_that_is_not_at_hand_cannot_be_compared() {
        static DEVICE: HardwareKey = HardwareKey {
            plugged_in: AtomicBool::new(false),
            touched: AtomicBool::new(false),
        };
        let [one, other] = [(); 2].map(|()| CompositeKey::new(vec![Box::new(&DEVICE)]).unwrap());
        let file = FileContext::new(&[9; 32]);
        let missing = Error::KeyComponentMissing(ComponentKind::Provider);
        assert_eq!(one.is_same(&other, &file), Err(missing));
        assert_eq!(one.is_same(&one, &file), Ok(true));
    }

    #[test]
    fn debug_output_names_only_the_kinds() {
        let key = CompositeKey::new(vec![password("visible"), key_file(b"seen")]).unwrap();
        assert_eq!(format!("{key:?}"), "CompositeKey[Password, KeyFile]");
    }
}
