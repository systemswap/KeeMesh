//! The setup of a one-time code while it is edited (KDBX-15).

use keemesh_core::{
    Error, Result,
    model::{EntryVersion, Time},
    totp::{self, Algorithm, CodeForm, Codes, DEFAULT_PERIOD, Setup},
};

/// What has been entered for the one-time code.
#[derive(Debug)]
pub(crate) struct CodeDraft {
    original: Option<Setup>,
    /// The key or an address `otpauth://…`.
    text: String,
    algorithm: Algorithm,
    form: CodeForm,
    period: u32,
    is_changed: bool,
    /// What the input means, `None` if nothing was entered.
    outcome: Option<core::result::Result<Setup, &'static str>>,
}

impl CodeDraft {
    pub(super) fn of(version: &EntryVersion) -> Result<Self> {
        let mut stored = totp::stored(version)?.into_iter();
        let original = stored.find_map(|stored| stored.setup.ok());
        let mut draft = Self {
            original: None,
            text: String::new(),
            algorithm: Algorithm::default(),
            form: CodeForm::default(),
            period: DEFAULT_PERIOD,
            is_changed: false,
            outcome: None,
        };
        if let Some(setup) = original {
            draft.show(&setup)?;
            draft.original = Some(setup.clone());
            draft.outcome = Some(Ok(setup));
        }
        Ok(draft)
    }

    /// Whether the entry had a code that can be used.
    pub(super) fn is_present(&self) -> bool {
        self.original.is_some()
    }

    fn show(&mut self, setup: &Setup) -> Result<()> {
        setup.secret_as_text()?.expose().clone_into(&mut self.text);
        self.algorithm = setup.algorithm();
        self.form = setup.form();
        self.period = setup.period();
        Ok(())
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    pub(crate) fn form(&self) -> CodeForm {
        self.form
    }

    pub(crate) fn period(&self) -> u32 {
        self.period
    }

    pub(crate) fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// The setup that saving would write.
    pub(crate) fn setup(&self) -> Option<&Setup> {
        self.outcome.as_ref()?.as_ref().ok()
    }

    pub(crate) fn codes(&self, now: Time) -> Option<Codes> {
        self.setup()?.codes(now).ok()
    }

    /// The code of the error if what was entered cannot be used.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        self.outcome.as_ref()?.as_ref().err().copied()
    }

    /// Takes the key or an address. An address brings its settings with it.
    pub(crate) fn set_text(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.is_changed = true;
        self.read();
        if is_address(&self.text)
            && let Some(Ok(setup)) = &self.outcome
        {
            self.algorithm = setup.algorithm();
            self.form = setup.form();
            self.period = setup.period();
        }
    }

    pub(crate) fn set_settings(&mut self, algorithm: Algorithm, form: CodeForm, period: u32) {
        (self.algorithm, self.form, self.period) = (algorithm, form, period);
        self.is_changed = true;
        // The settings count from now on, not those of the address.
        if is_address(&self.text)
            && let Some(Ok(setup)) = self.outcome.take()
        {
            let changed = setup.with_codes(algorithm, form, period);
            self.outcome = Some(changed.map_err(|error| error.code()));
        } else {
            self.read();
        }
    }

    /// Goes back to what the entry had.
    pub(super) fn keep_original(&mut self) {
        self.is_changed = false;
        self.outcome = self.original.clone().map(Ok);
    }

    fn read(&mut self) {
        let text = self.text.trim();
        self.outcome = if text.is_empty() {
            None
        } else if is_address(text) {
            Some(Setup::from_address(text).map_err(|error| error.code()))
        } else {
            let setup = Setup::from_key(text)
                .and_then(|setup| setup.with_codes(self.algorithm, self.form, self.period));
            // The names of the service and the account do not depend on the key.
            let setup = setup.map(|setup| match &self.original {
                Some(original) => {
                    setup.with_name(original.issuer().clone(), original.account().clone())
                }
                None => setup,
            });
            Some(setup.map_err(|error: Error| error.code()))
        };
    }

    /// Writes the setup into a version, or removes it if the key was emptied.
    pub(super) fn apply(&self, version: &mut EntryVersion) -> Result<()> {
        if !self.is_changed {
            return Ok(());
        }
        match &self.outcome {
            Some(Ok(setup)) => totp::store(version, setup),
            None => {
                totp::remove(version);
                Ok(())
            }
            // The caller has looked for problems before.
            Some(Err(_)) => Ok(()),
        }
    }
}

fn is_address(text: &str) -> bool {
    let start = text.trim_start().get(..8);
    start.is_some_and(|start| start.eq_ignore_ascii_case("otpauth:"))
}
