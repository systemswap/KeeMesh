//! Requests to a server: the way there, signing in, and what is certain
//! afterwards.

use std::{pin::pin, time::Duration};

use hyper::{
    Method, StatusCode,
    body::Bytes,
    header::{
        ACCEPT_ENCODING, AUTHORIZATION, CACHE_CONTROL, CONNECTION, HOST, HeaderMap, HeaderName,
        HeaderValue, USER_AGENT,
    },
};
use tokio::time::timeout;

use super::{
    Route,
    address::Address,
    exchange::{Answer, Request},
    login::{self, Login},
    multistatus,
    outcome::of_question,
    pipe::Pipe,
};
use crate::{
    address::Resource,
    connection::{Meter, Watch, dial},
    setup::Patience,
    target::{Control, Result, TargetError},
    tls::Encryption,
    ways::{Failure, Ways},
};

/// So long something may take that was handed over for sending until it has reached
/// the system.
const FOR_THE_REST: Duration = Duration::from_millis(100);

/// So long a connection stays open whose request has stopped. The first half should
/// arrive even if the connection is slow.
const BEFORE_THE_END: Duration = Duration::from_secs(1);

pub(super) const DEPTH: HeaderName = HeaderName::from_static("depth");
const DESTINATION: HeaderName = HeaderName::from_static("destination");

/// A server with everything that is needed to ask it something.
pub(super) struct Server {
    ways: Ways<Way>,
    login: Option<Login>,
    /// The way to sign in, if it is the same for every request.
    method: Option<login::Method>,
    /// Whether the server has refused the login. It is not asked again then
    /// (NET-24).
    is_refused: bool,
    /// Whether the password may go out in a readable form without encryption
    /// (NET-11).
    pub(super) allows_readable_password: bool,
    pub(super) patience: Patience,
}

struct Way {
    route: Route,
    /// Prepared when it is needed: it takes some time to read the certificates
    /// of the authorities.
    encryption: Option<Encryption>,
}

/// A request before it is known through which address it goes.
#[derive(Debug, Clone)]
pub(super) struct Draft<'a> {
    pub(super) method: Method,
    pub(super) resource: Resource<'a>,
    /// The new name for a file.
    pub(super) destination: Option<Resource<'a>>,
    pub(super) headers: Vec<(HeaderName, HeaderValue)>,
    pub(super) content: Bytes,
    /// See [`Request::stops_after`].
    pub(super) stops_after: Option<usize>,
}

/// How much is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Depth {
    /// Only for the file or folder itself.
    Itself,
    /// For what is in the folder as well.
    WithContent,
}

impl<'a> Draft<'a> {
    pub(super) fn new(method: Method, resource: Resource<'a>) -> Self {
        Self {
            method,
            resource,
            destination: None,
            headers: Vec::new(),
            content: Bytes::new(),
            stops_after: None,
        }
    }

    pub(super) fn with(mut self, name: HeaderName, value: &'static str) -> Self {
        self.headers.push((name, HeaderValue::from_static(value)));
        self
    }

    /// The question for the properties of a file or folder.
    ///
    /// # Errors
    ///
    /// None in practice: the name of the method is right.
    pub(super) fn properties(resource: Resource<'a>, depth: Depth) -> Result<Self> {
        let method = Method::from_bytes(b"PROPFIND").map_err(|_| TargetError::Refused)?;
        let mut draft = Self::new(method, resource)
            .with(
                DEPTH,
                match depth {
                    Depth::Itself => "0",
                    Depth::WithContent => "1",
                },
            )
            .with(
                hyper::header::CONTENT_TYPE,
                "application/xml; charset=utf-8",
            );
        draft.content = Bytes::from_static(multistatus::QUESTION);
        Ok(draft)
    }

    /// The whole request for one address.
    ///
    /// # Errors
    ///
    /// [`TargetError::Refused`] if a name is not one of a file in the folder.
    fn finish(self, address: &Address) -> Result<Request> {
        let header = |text: String| HeaderValue::try_from(text).map_err(|_| TargetError::Refused);
        let mut headers = HeaderMap::new();
        headers.insert(HOST, header(address.authority())?);
        headers.insert(USER_AGENT, HeaderValue::from_static("KeeMesh"));
        // Every request has a connection of its own.
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
        // Not an old answer from somewhere in between.
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        if let Some(destination) = self.destination {
            let url = address.url(destination).ok_or(TargetError::Refused)?;
            headers.insert(DESTINATION, header(url)?);
        }
        headers.extend(self.headers);
        Ok(Request {
            method: self.method,
            path: address.path(self.resource).ok_or(TargetError::Refused)?,
            headers,
            content: self.content,
            stops_after: self.stops_after,
        })
    }
}

impl Server {
    /// `routes` are all addresses, the preferred one first.
    pub(super) fn new(routes: Vec<Route>, login: Option<Login>) -> Self {
        let ways = routes.into_iter().map(|route| Way {
            route,
            encryption: None,
        });
        Self {
            ways: Ways::new(ways.collect()),
            login,
            method: None,
            is_refused: false,
            allows_readable_password: false,
            patience: Patience::default(),
        }
    }

    /// The addresses that can still be used.
    pub(super) fn routes(&self) -> impl Iterator<Item = &Route> {
        self.ways.open().iter().map(|way| &way.route)
    }

    /// The address through which the server has answered.
    ///
    /// # Errors
    ///
    /// [`TargetError::NotReachable`] if it has not answered yet.
    pub(super) fn address(&self) -> Result<&Address> {
        self.ways.chosen().map(|way| &way.route.address)
    }

    /// Goes to another folder of the same server. `find` gives the address there for
    /// each address of now. What is known about the login stays.
    ///
    /// # Errors
    ///
    /// [`TargetError::Refused`] if `find` has none.
    pub(super) fn go(&mut self, mut find: impl FnMut(usize) -> Option<Address>) -> Result<()> {
        for (number, way) in self.ways.all_mut().iter_mut().enumerate() {
            way.route.address = find(number).ok_or(TargetError::Refused)?;
        }
        Ok(())
    }

    /// Asks something that changes nothing. The content of the answer is still
    /// to be read, with [`Server::read`].
    ///
    /// # Errors
    ///
    /// The errors of the connection and of the login.
    pub(super) async fn ask(&mut self, draft: Draft<'_>, control: &dyn Control) -> Result<Answer> {
        self.prepare_login(control).await?;
        let answer = self
            .exchange(draft, true, &Meter::default(), control)
            .await?;
        self.check(&answer)?;
        Ok(answer)
    }

    /// Reads the content of an answer.
    ///
    /// # Errors
    ///
    /// Those of [`Answer::read`], and [`TargetError::Cancelled`].
    pub(super) async fn read(
        &self,
        answer: Answer,
        limit: u64,
        control: &dyn Control,
    ) -> Result<Vec<u8>> {
        let meter = &answer.meter().clone();
        let watch = Watch { control, meter };
        watch.over(self.patience.silence, answer.read(limit)).await
    }

    /// Sends a request that changes something, and returns the status of the
    /// answer.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Unknown`] if a part of the request may have been sent and
    ///   no answer came, whatever the reason (SYNC-29b),
    /// * the errors of the connection and of the login. Nothing was sent then, or
    ///   the server has refused it.
    pub(super) async fn change(
        &mut self,
        draft: Draft<'_>,
        control: &dyn Control,
    ) -> Result<StatusCode> {
        self.prepare_login(control).await?;
        let meter = Meter::default();
        let answer = self.exchange(draft, true, &meter, control).await;
        let answer = answer.map_err(|error| {
            if meter.has_begun() {
                TargetError::Unknown
            } else {
                error
            }
        })?;
        let status = answer.status;
        let checked = self.check(&answer);
        if meter.is_handed_over() {
            answer.leave();
        } else if status.is_success() {
            // A server cannot have done what it has not been told yet.
            return Err(TargetError::Unknown);
        }
        checked?;
        Ok(status)
    }

    /// Sends a request that [stops in its middle](Draft::stops_after), and then ends
    /// the connection, as if the network was lost. What the server makes of that is
    /// to be looked at afterwards: the answer says nothing, if there is one.
    ///
    /// # Errors
    ///
    /// The errors of the connection and of the login, if nothing was sent, and a
    /// refused login.
    pub(super) async fn break_off(
        &mut self,
        draft: Draft<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        self.prepare_login(control).await?;
        let meter = Meter::default();
        let answer = {
            let mut exchange = pin!(self.exchange(draft, true, &meter, control));
            loop {
                let is_over = meter.is_handed_over();
                match timeout(FOR_THE_REST, exchange.as_mut()).await {
                    Ok(answer) => break Some(answer),
                    Err(_) if is_over => {
                        // What the system has accepted goes on its way while
                        // nothing happens here.
                        control.pause(BEFORE_THE_END);
                        break None;
                    }
                    Err(_) => {}
                }
            }
        };
        match answer {
            Some(Ok(answer)) => self.check(&answer),
            Some(Err(error)) if !meter.has_begun() => Err(error),
            _ => Ok(()),
        }
    }

    /// Finds out how to sign in, unless that is known. For that, a request goes
    /// out that contains neither the login nor anything of the real request.
    ///
    /// The real one then always says who sends it. Otherwise a server that also
    /// lets strangers in could show them other files than the user.
    async fn prepare_login(&mut self, control: &dyn Control) -> Result<()> {
        if self.is_refused {
            return Err(TargetError::SignInRefused);
        }
        // Basic is the same every time. For Digest every request needs a new text
        // of the server: many accept one only once.
        if self.login.is_none() || matches!(self.method, Some(login::Method::Basic)) {
            return Ok(());
        }
        let method = self.method_of_login(control).await?;
        let is_readable = self.is_readable(&method)?;
        // Also if it was enough for the server at the setup to prove that the
        // password is known. Whoever is on the way could ask for more.
        if is_readable && !self.allows_readable_password {
            return Err(TargetError::Unprotected);
        }
        self.method = Some(method);
        Ok(())
    }

    /// Whether everybody on the way can read the password with this method.
    fn is_readable(&self, method: &login::Method) -> Result<bool> {
        let is_plain = matches!(method, login::Method::Basic);
        Ok(is_plain && !self.address()?.is_encrypted())
    }

    /// Asks how the server wants to be told who is there, and says whether
    /// everybody on the way could read the password then.
    ///
    /// # Errors
    ///
    /// The errors of the connection, and [`TargetError::Refused`] if there is no
    /// way that both sides know.
    pub(super) async fn wants_readable_password(&mut self, control: &dyn Control) -> Result<bool> {
        let method = self.method_of_login(control).await?;
        self.is_readable(&method)
    }

    async fn method_of_login(&mut self, control: &dyn Control) -> Result<login::Method> {
        let question = Draft::properties(Resource::Folder, Depth::Itself)?;
        let answer = self
            .exchange(question, false, &Meter::default(), control)
            .await?;
        let is_encrypted = self.address()?.is_encrypted();
        let method = match answer.status.as_u16() {
            401 => {
                let method = login::Method::choose(&answer.headers, is_encrypted);
                method.ok_or(TargetError::Refused)?
            }
            423 | 429 => return Err(answer.busy()),
            408 => return Err(of_question(answer.status)),
            // It lets strangers in, or it does not say that a login would help.
            207 | 400..=499 => login::Method::Basic,
            // No WebDAV server says anything else, but the login page of a
            // wireless network does. It gets no password.
            _ => return Err(of_question(answer.status)),
        };
        answer.leave();
        Ok(method)
    }

    /// Finds the answers that mean the same for every request. After a refused
    /// login nothing is sent any more (NET-24).
    fn check(&mut self, answer: &Answer) -> Result<()> {
        match answer.status.as_u16() {
            401 => {
                self.is_refused = true;
                Err(TargetError::SignInRefused)
            }
            423 | 429 => Err(answer.busy()),
            _ => Ok(()),
        }
    }

    /// Sends one request through a new connection and waits for the head of the
    /// answer.
    async fn exchange(
        &mut self,
        draft: Draft<'_>,
        signs_in: bool,
        meter: &Meter,
        control: &dyn Control,
    ) -> Result<Answer> {
        let watch = Watch { control, meter };
        let pipe = self.connect(&watch).await?;
        let mut request = draft.finish(self.address()?)?;
        if signs_in
            && let Some(login) = &self.login
            && let Some(method) = &self.method
        {
            let value = method.authorization(login, request.method.as_str(), &request.path)?;
            request.headers.insert(AUTHORIZATION, value);
        }
        let answer = Answer::to(request, pipe, meter);
        watch.over(self.patience.silence, answer).await
    }

    /// Connects through the first address that works (NET-03).
    ///
    /// An address can lead to another device when the user is in another
    /// network. Then its certificate is wrong, and the next address is tried. It
    /// is encrypted as well: a target never has addresses of both kinds.
    async fn connect(&mut self, watch: &Watch<'_>) -> Result<Pipe> {
        let mut failure = Failure::new();
        for (number, connect) in self.ways.attempts(self.patience.connect) {
            if failure.is_final(number) {
                continue;
            }
            let patience = Patience {
                connect,
                ..self.patience
            };
            match self.ways.get(number)?.connect(watch, patience).await {
                Ok(pipe) => {
                    self.ways.choose(number);
                    return Ok(pipe);
                }
                Err(error) => failure.add(number, error)?,
            }
        }
        Err(failure.gravest())
    }
}

impl Way {
    async fn connect(&mut self, watch: &Watch<'_>, patience: Patience) -> Result<Pipe> {
        let address = &self.route.address;
        if address.is_encrypted() && self.encryption.is_none() {
            self.encryption = Some(Encryption::new(self.route.trust)?);
        }
        let dial = dial(address.host(), address.port(), watch.meter);
        let line = watch.over(patience.connect, dial).await?;
        // The server has as long for its certificate as for every other answer: a
        // small one can need seconds for the computation.
        let pipe = Pipe::new(line, address, self.encryption.as_ref());
        watch.over(patience.silence, pipe).await
    }
}
