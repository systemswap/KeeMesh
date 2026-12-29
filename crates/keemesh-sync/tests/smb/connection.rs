//! A connection at the side of the server: agreeing, signing in, and requests.

use smb2::{
    client::Cipher,
    crypto::{
        encryption::{decrypt_message, encrypt_message},
        kdf::{DerivedKeys, PreauthHasher, derive_session_keys, session_key},
        signing::{SigningAlgorithm, algorithm_for_dialect, sign_message, verify_signature},
    },
    msg::{
        header::{ErrorResponse, Header},
        negotiate::{
            CIPHER_AES_128_GCM, HASH_ALGORITHM_SHA512, NegotiateContext, NegotiateRequest,
            NegotiateResponse, SIGNING_AES_CMAC,
        },
        session_setup::{SessionFlags, SessionSetupRequest, SessionSetupResponse},
        transform::TransformHeader,
    },
    pack::{Guid, Pack, ReadCursor, Unpack, WriteCursor},
    types::{
        Command, Dialect, SessionId, TreeId,
        flags::{Capabilities, HeaderFlags, SecurityMode},
        status::NtStatus,
    },
};

use super::{
    disk::status,
    ntlm,
    requests::carry_out,
    server::{Act, Answer, Late, Line, PASSWORD, Seen, Shared, State, Visit},
};

pub(crate) const GUID: Guid = Guid {
    data1: 0x1234_5678,
    data2: 0x9ABC,
    data3: 0xDEF0,
    data4: *b"a server",
};
/// A flag of a session.
const IS_GUEST: u16 = 1;

/// A fault of a client that has only signed a request.
pub(crate) const NOT_ENCRYPTED: &str = "is not encrypted";

pub(crate) struct Connection {
    line: Line,
    shared: Shared,
    /// Everything before the login, for the keys.
    preamble: PreauthHasher,
    session: Option<Session>,
    /// The number of the login that is under way. Others can sign in at the same
    /// time.
    number: u64,
    nonce: u64,
}

struct Session {
    number: u64,
    /// `None` for a guest.
    keys: Option<DerivedKeys>,
    is_encrypted: bool,
}

pub(crate) fn packed(message: &dyn Pack) -> Vec<u8> {
    let mut cursor = WriteCursor::new();
    message.pack(&mut cursor);
    cursor.into_inner()
}

pub(crate) fn unpacked<T: Unpack>(body: &[u8]) -> T {
    T::unpack(&mut ReadCursor::new(body)).unwrap()
}

impl Connection {
    pub(crate) fn new(line: Line, shared: Shared) -> Self {
        Self {
            line,
            shared,
            preamble: PreauthHasher::new(),
            session: None,
            number: 0,
            nonce: 0,
        }
    }

    /// Answers requests until the connection is over.
    pub(crate) fn serve(mut self) {
        while self.answer_next().is_some() {}
        let mut state = self.shared.lock();
        if self.line.is_strange {
            state.connections -= 1;
        }
        if let Some(session) = self.session
            && !state.settings.is_slow_to_notice
        {
            state.end_session(session.number);
        }
        drop(state);
        self.shared.tell();
        // The connection ends here, with `self`.
    }

    fn answer_next(&mut self) -> Option<()> {
        let start = self.line.heard;
        let message = self.line.hear()?;
        {
            let mut state = self.shared.lock();
            if state.keeps_all {
                state.heard.extend_from_slice(&message);
            }
        }
        let message = self.opened(message);
        let mut cursor = ReadCursor::new(&message);
        let header = Header::unpack(&mut cursor).unwrap();
        let body = &message[Header::SIZE..];
        let command = header.command;
        let act = {
            let mut state = self.shared.lock();
            if header.flags.bits() & HeaderFlags::DFS_OPERATIONS != 0 {
                state.faults.push(format!("{command:?} asks for referrals"));
            }
            let needs_share = !matches!(
                command,
                Command::Negotiate | Command::SessionSetup | Command::TreeConnect | Command::Echo
            );
            if needs_share {
                let share = header.tree_id.map_or(0, |tree| tree.0);
                if !state.shares.is_open(share) {
                    let fault = format!("{command:?} is for a share that nobody is in");
                    state.faults.push(fault);
                }
                if command == Command::TreeDisconnect {
                    state.shares.leave(share);
                }
            }
            state.seen.push(Seen {
                command,
                start,
                said: self.line.said,
            });
            state.act(command)
        };
        self.shared.tell();
        let is_login = matches!(command, Command::Negotiate | Command::SessionSetup);
        if is_login {
            self.preamble.update(&message);
        }
        match act {
            Act::Leave => return None,
            Act::Ignore => return Some(()),
            Act::Refuse(status) => {
                if matches!(command, Command::Write | Command::Flush) {
                    self.shared.lock().disk.forgive();
                }
                let answer = refusal(command, status);
                return self.send(&header, answer, |_| {}, true);
            }
            Act::Later => {
                let session = self.session.as_ref().unwrap().number;
                self.shared.lock().late.push(Late {
                    session,
                    command,
                    body: body.to_vec(),
                });
                return Some(());
            }
            Act::DoWith(change) => change(&mut self.shared.lock()),
            Act::DoSlowly => {
                let answer = refusal(command, NtStatus::PENDING.0);
                self.send(&header, answer, |_| {}, true)?;
            }
            _ => {}
        }
        let mut answer = match command {
            Command::Negotiate => self.agree(body),
            Command::SessionSetup => self.sign_in(body),
            _ => {
                let session = self.session.as_ref().unwrap().number;
                carry_out(&mut self.shared.lock(), command, body, session)
            }
        };
        match act {
            Act::DoAndLeave => None,
            Act::Alter(change) => {
                change(&mut answer);
                self.shared.lock().disk.forgive();
                self.send(&header, answer, |_| {}, true)
            }
            Act::Damage(change) => {
                self.send(&header, answer, change, true)?;
                None
            }
            Act::SayAndLeave(bytes) => {
                self.line.say_as_it_is(&bytes)?;
                None
            }
            Act::Say(bytes) => self.line.say_as_it_is(&bytes),
            Act::DoInParts(between) => {
                self.line.between = Some(between);
                self.send(&header, answer, |_| {}, true)
            }
            Act::DoOpenly => self.send(&header, answer, |_| {}, false),
            _ => self.send(&header, answer, |_| {}, true),
        }
    }

    /// Checks that a request is protected, and removes the encryption.
    fn opened(&self, message: Vec<u8>) -> Vec<u8> {
        let settings = self.shared.lock().settings;
        let keys = self.session.as_ref().and_then(|it| it.keys.as_ref());
        let is_encrypted = message.starts_with(&[0xFD]);
        let Some(keys) = keys else {
            assert!(!is_encrypted);
            return message;
        };
        let session = self.session.as_ref().unwrap();
        if is_encrypted {
            let (start, rest) = message.split_at(TransformHeader::SIZE);
            let cipher = cipher(settings.dialect);
            return decrypt_message(start, rest, &keys.encryption_key, cipher).unwrap();
        }
        let header: Header = unpacked(&message);
        let algorithm = signing(settings.dialect);
        let number = header.message_id.0;
        let check = verify_signature(&message, &keys.signing_key, algorithm, number, false);
        let fault = match check {
            Err(_) => "is not signed",
            Ok(()) if session.is_encrypted => NOT_ENCRYPTED,
            Ok(()) => return message,
        };
        let fault = format!("{:?} {fault}", header.command);
        self.shared.lock().faults.push(fault);
        message
    }

    /// Sends an answer. `is_protected` is only for what comes after the login.
    fn send(
        &mut self,
        request: &Header,
        answer: Answer,
        damage: impl FnOnce(&mut Vec<u8>),
        is_protected: bool,
    ) -> Option<()> {
        let settings = self.shared.lock().settings;
        let mut header = Header::new_request(answer.command);
        header.flags.set_response();
        header.credit_charge = request.credit_charge;
        header.status = NtStatus(answer.status);
        header.credits = request.credits.clamp(1, settings.credits);
        header.message_id = request.message_id;
        header.session_id = request.session_id;
        header.tree_id = request.tree_id;
        if answer.status == NtStatus::PENDING.0 {
            header.flags.set_async();
            header.async_id = Some(5);
            header.tree_id = None;
        }
        if answer.command == Command::SessionSetup {
            let number = self.session.as_ref().map(|session| session.number);
            let number = number.unwrap_or(self.number);
            header.session_id = SessionId(number);
        }
        if answer.command == Command::TreeConnect {
            header.tree_id = Some(TreeId(self.shared.lock().shares.last()));
        }
        let mut message = [packed(&header), answer.body].concat();
        let is_agreement = matches!(answer.command, Command::Negotiate)
            || answer.status == NtStatus::MORE_PROCESSING_REQUIRED.0;
        if is_agreement {
            self.preamble.update(&message);
        }
        let keys = self.session.as_ref().and_then(|it| it.keys.as_ref());
        if let Some(keys) = keys.filter(|_| is_protected) {
            let session = self.session.as_ref().unwrap();
            if session.is_encrypted && answer.command != Command::SessionSetup {
                self.nonce += 1;
                let mut nonce = [0; 16];
                nonce[..8].copy_from_slice(&self.nonce.to_le_bytes());
                let cipher = cipher(settings.dialect);
                let key = &keys.decryption_key;
                let parts = encrypt_message(&message, key, cipher, &nonce, session.number);
                let (start, rest) = parts.unwrap();
                message = [start, rest].concat();
            } else {
                header.flags.set_signed();
                message[..Header::SIZE].copy_from_slice(&packed(&header));
                let algorithm = signing(settings.dialect);
                let number = header.message_id.0;
                sign_message(&mut message, &keys.signing_key, algorithm, number, false).unwrap();
            }
        }
        damage(&mut message);
        self.line.say(&message)
    }

    fn agree(&mut self, body: &[u8]) -> Answer {
        let request: NegotiateRequest = unpacked(body);
        let mut state = self.shared.lock();
        let settings = state.settings;
        if !request.dialects.contains(&settings.dialect) {
            state.faults.push("a dialect is not offered".to_owned());
        }
        let is_newest = settings.dialect == Dialect::Smb3_1_1;
        let mut contexts = Vec::new();
        if is_newest {
            contexts.push(NegotiateContext::PreauthIntegrity {
                hash_algorithms: vec![HASH_ALGORITHM_SHA512],
                salt: vec![9; 32],
            });
            contexts.push(NegotiateContext::Signing {
                algorithms: vec![SIGNING_AES_CMAC],
            });
            if settings.encrypts {
                contexts.push(NegotiateContext::Encryption {
                    ciphers: vec![CIPHER_AES_128_GCM],
                });
            }
        }
        let answer = NegotiateResponse {
            security_mode: SecurityMode::new(SecurityMode::SIGNING_ENABLED),
            dialect_revision: settings.dialect,
            server_guid: GUID,
            capabilities: abilities(&state),
            max_transact_size: settings.transact,
            max_read_size: 1024 * 1024,
            max_write_size: 1024 * 1024,
            system_time: if settings.tells_time {
                state.disk.now()
            } else {
                0
            },
            server_start_time: 0,
            security_buffer: vec![],
            negotiate_contexts: contexts,
        };
        success(Command::Negotiate, &answer)
    }

    fn sign_in(&mut self, body: &[u8]) -> Answer {
        let request: SessionSetupRequest = unpacked(body);
        let mut state = self.shared.lock();
        let settings = state.settings;
        let command = Command::SessionSetup;
        if ntlm::is_greeting(&request.security_buffer) {
            state.last_session += 1;
            self.number = state.last_session;
            let answer = SessionSetupResponse {
                session_flags: SessionFlags(0),
                security_buffer: ntlm::challenge(state.disk.now()),
            };
            let status = NtStatus::MORE_PROCESSING_REQUIRED.0;
            let body = packed(&answer);
            return Answer {
                status,
                command,
                body,
            };
        }
        let (user, domain, key) = ntlm::check(&request.security_buffer, PASSWORD);
        let key = key.filter(|_| user == super::server::USER);
        let is_let_in = key.is_some() && settings.refuses_with.is_none();
        state.visits.push(Visit {
            user,
            domain,
            previous: request.previous_session_id,
            is_let_in,
        });
        if !is_let_in {
            state.refused.push(self.line.port);
        }
        if let Some(status) = settings.refuses_with {
            return refusal(command, status);
        }
        if key.is_none() && !settings.lets_guests_in {
            return refusal(command, status::LOGON_FAILURE);
        }
        let number = self.number;
        if is_let_in && request.previous_session_id != 0 {
            state.end_session(request.previous_session_id);
        }
        state.sessions.push(number);
        let is_current = !matches!(settings.dialect, Dialect::Smb2_0_2 | Dialect::Smb2_1);
        let keys = key.map(|key| {
            if is_current {
                let hash = Some(self.preamble.value());
                let cipher = settings.encrypts.then(|| cipher(settings.dialect));
                derive_session_keys(&key, settings.dialect, hash, cipher)
            } else {
                DerivedKeys {
                    signing_key: session_key(&key).to_vec(),
                    encryption_key: vec![],
                    decryption_key: vec![],
                }
            }
        });
        let answer = SessionSetupResponse {
            session_flags: SessionFlags(if keys.is_some() { 0 } else { IS_GUEST }),
            security_buffer: vec![],
        };
        self.session = Some(Session {
            number,
            is_encrypted: settings.encrypts && is_current && keys.is_some(),
            keys,
        });
        success(command, &answer)
    }
}

pub(crate) fn abilities(state: &State) -> Capabilities {
    let settings = state.settings;
    let mut abilities = Capabilities::default();
    if settings.is_large {
        abilities.set(Capabilities::LARGE_MTU);
    }
    if settings.encrypts && matches!(settings.dialect, Dialect::Smb3_0 | Dialect::Smb3_0_2) {
        abilities.set(Capabilities::ENCRYPTION);
    }
    abilities
}

fn cipher(dialect: Dialect) -> Cipher {
    if dialect == Dialect::Smb3_1_1 {
        Cipher::Aes128Gcm
    } else {
        Cipher::Aes128Ccm
    }
}

fn signing(dialect: Dialect) -> SigningAlgorithm {
    algorithm_for_dialect(dialect, Some(SigningAlgorithm::AesCmac))
}

fn success(command: Command, body: &dyn Pack) -> Answer {
    Answer {
        status: status::SUCCESS,
        command,
        body: packed(body),
    }
}

pub(crate) fn refusal(command: Command, status: u32) -> Answer {
    let body = ErrorResponse {
        error_context_count: 0,
        error_data: vec![],
    };
    Answer {
        status,
        command,
        body: packed(&body),
    }
}
