//! Questions and changes at the files of a target: what is sent, and what the
//! answers mean.

use hyper::{
    Method,
    body::Bytes,
    header::{CONTENT_TYPE, DATE, HeaderName, HeaderValue, IF_MATCH, IF_NONE_MATCH},
};

use super::{
    WebDav,
    address::Location,
    date,
    multistatus::{self, Item, Properties},
    outcome::{Change, Outcome, of_change, of_question},
    server::{DEPTH, Depth, Draft},
    version,
};
use crate::{
    address::Resource,
    target::{
        Attributes, Condition, Control, Existing, Listed, Listing, Look, Moment, Result,
        TargetError,
    },
};

/// Largest answer to a question for properties (NET-17).
const MAX_PROPERTIES: u64 = 4 * 1024 * 1024;

impl WebDav {
    /// What the server says about a file or folder.
    async fn properties(
        &mut self,
        resource: Resource<'_>,
        depth: Depth,
        control: &dyn Control,
    ) -> Result<(Vec<Item>, Option<Moment>)> {
        let question = Draft::properties(resource, depth)?;
        let answer = self.server.ask(question, control).await?;
        if answer.status.as_u16() != 207 {
            return Err(of_question(answer.status));
        }
        let clock = answer.header(DATE).and_then(date::parse);
        let document = self.server.read(answer, MAX_PROPERTIES, control).await?;
        let items = multistatus::read(&document).ok_or(TargetError::Refused)?;
        Ok((items, clock))
    }

    /// What the server says about one file or folder, and nothing else.
    async fn properties_of(
        &mut self,
        resource: Resource<'_>,
        control: &dyn Control,
    ) -> Result<(Properties, Option<Moment>)> {
        let (items, clock) = self.properties(resource, Depth::Itself, control).await?;
        let item = self.find(items, resource).ok_or(TargetError::Refused)?;
        match item.status {
            None => Ok((item.properties, clock)),
            Some(404 | 410) => Err(TargetError::Missing),
            Some(_) => Err(TargetError::Refused),
        }
    }

    /// The item that is about this file or folder.
    fn find(&self, items: Vec<Item>, resource: Resource<'_>) -> Option<Item> {
        // There was an answer, so there is one that works.
        let address = self.server.address().ok()?;
        let mut items = items.into_iter();
        items.find(|item| address.is_at(resource, &item.address))
    }

    /// Fails with [`TargetError::NoFolder`] if the folder of the database is not
    /// there.
    async fn demand_folder(&mut self, control: &dyn Control) -> Result<()> {
        match self.properties_of(Resource::Folder, control).await {
            Ok((properties, _)) if properties.is_folder => Ok(()),
            Ok(_) => Err(TargetError::Refused),
            Err(TargetError::Missing) => Err(TargetError::NoFolder),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn look_at(
        &mut self,
        resource: Resource<'_>,
        control: &dyn Control,
    ) -> Result<Option<Look>> {
        let (properties, clock) = match self.properties_of(resource, control).await {
            Ok(found) => found,
            Err(TargetError::Missing) => {
                self.demand_folder(control).await?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if properties.is_folder {
            return Err(TargetError::Refused);
        }
        Ok(Some(Look {
            attributes: Attributes {
                size: properties.size,
                modified: properties.modified,
                changed: None,
                id: None,
                version: properties.version,
            },
            clock,
        }))
    }

    pub(super) async fn load_from(
        &mut self,
        resource: Resource<'_>,
        limit: u64,
        control: &dyn Control,
    ) -> Result<Vec<u8>> {
        let question = Draft::new(Method::GET, resource);
        let answer = self.server.ask(question, control).await?;
        if answer.status.as_u16() != 200 {
            return Err(of_question(answer.status));
        }
        self.server.read(answer, limit, control).await
    }

    /// Writes without asking whether the server is known to check the condition.
    pub(super) async fn write_to(
        &mut self,
        resource: Resource<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        let (draft, change) = draft_of_write(resource, content, condition)?;
        self.change(draft, change, control).await
    }

    /// Begins to write, and ends the connection after half of the content, as if the
    /// network was lost. See [`Server::break_off`](super::server::Server::break_off).
    pub(super) async fn write_half(
        &mut self,
        resource: Resource<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        let (mut draft, _) = draft_of_write(resource, content, condition)?;
        draft.stops_after = Some(content.len() / 2);
        self.server.break_off(draft, control).await
    }

    pub(super) async fn rename_to(
        &mut self,
        from: Resource<'_>,
        to: Resource<'_>,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()> {
        const OVERWRITE: HeaderName = HeaderName::from_static("overwrite");
        let keeps_existing = existing == Existing::Keep;
        let method = Method::from_bytes(b"MOVE").map_err(|_| TargetError::Refused)?;
        let mut draft = Draft::new(method, from);
        draft = draft.with(OVERWRITE, if keeps_existing { "F" } else { "T" });
        draft.destination = Some(to);
        self.change(draft, Change::Rename { keeps_existing }, control)
            .await
    }

    pub(super) async fn delete_at(
        &mut self,
        resource: Resource<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        // A folder is deleted with everything in it. With this depth servers
        // refuse that (RFC 4918, section 9.6.1), and for a file it means nothing.
        let draft = Draft::new(Method::DELETE, resource).with(DEPTH, "0");
        self.change(draft, Change::Delete, control).await
    }

    async fn change(
        &mut self,
        draft: Draft<'_>,
        change: Change,
        control: &dyn Control,
    ) -> Result<()> {
        let status = self.server.change(draft, control).await?;
        match of_change(status, change) {
            Outcome::Done => Ok(()),
            Outcome::Failed(error) => Err(error),
            Outcome::NoPlace => {
                self.demand_folder(control).await?;
                Err(TargetError::Refused)
            }
        }
    }

    pub(super) async fn list_folder(&mut self, control: &dyn Control) -> Result<Listing> {
        let answer = self
            .properties(Resource::Folder, Depth::WithContent, control)
            .await;
        let (items, clock) = answer.map_err(|error| match error {
            TargetError::Missing => TargetError::NoFolder,
            error => error,
        })?;
        let address = self.server.address()?;
        let mut is_folder = false;
        let mut listing = Listing {
            items: Vec::new(),
            clock,
        };
        for Item {
            address: place,
            status,
            properties,
        } in items
        {
            match address.locate(&place) {
                Location::Folder => is_folder |= status.is_none() && properties.is_folder,
                Location::Inside(name) if status.is_none() => listing.items.push(Listed {
                    // A name that is no text has another one here, under which
                    // there is no file.
                    name: String::from_utf8(name).unwrap_or_else(|error| {
                        String::from_utf8_lossy(error.as_bytes()).into_owned()
                    }),
                    is_folder: properties.is_folder,
                    size: properties.size,
                    modified: properties.modified,
                }),
                Location::Inside(_) | Location::Elsewhere => {}
            }
        }
        // The folder itself is in its own list (RFC 4918, section 9.1). Without
        // it, this is a list of something else.
        if is_folder {
            Ok(listing)
        } else {
            Err(TargetError::Refused)
        }
    }
}

/// The request to write a file.
///
/// # Errors
///
/// [`TargetError::Refused`] if the version cannot be a condition.
fn draft_of_write<'a>(
    resource: Resource<'a>,
    content: &[u8],
    condition: Condition<'_>,
) -> Result<(Draft<'a>, Change)> {
    let mut draft =
        Draft::new(Method::PUT, resource).with(CONTENT_TYPE, "application/octet-stream");
    let header = match condition {
        Condition::IfMissing => Some((IF_NONE_MATCH, HeaderValue::from_static("*"))),
        Condition::IfVersion(version) if version::is_condition(version) => {
            let value = HeaderValue::from_str(&version.value);
            Some((IF_MATCH, value.map_err(|_| TargetError::Refused)?))
        }
        Condition::IfVersion(_) => return Err(TargetError::Refused),
        Condition::OverwriteUnseen => None,
    };
    let change = Change::Write {
        has_condition: header.is_some(),
    };
    draft.headers.extend(header);
    draft.content = copy_of(content)?;
    Ok((draft, change))
}

fn copy_of(content: &[u8]) -> Result<Bytes> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(content.len())
        .map_err(|_| TargetError::TooLarge)?;
    copy.extend_from_slice(content);
    Ok(copy.into())
}
