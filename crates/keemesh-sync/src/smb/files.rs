//! What is done with files, made of single requests.

use super::{
    address::Address, clock::moment, directory::Items, purpose::Purpose, requests::Opened,
    session::Session,
};
use crate::{
    address::Resource,
    target::{Attributes, Control, Existing, Listing, Look, Result, TargetError},
};

/// The files at an address, for one call.
pub(super) struct Files<'a> {
    pub(super) session: &'a mut Session,
    pub(super) address: &'a Address,
    pub(super) control: &'a dyn Control,
}

impl Files<'_> {
    pub(super) async fn look(&mut self, resource: Resource<'_>) -> Result<Option<Look>> {
        let path = self.path(resource)?;
        let now = self.control.uptime();
        let file = match self.open(&path, Purpose::Look).await {
            Err(TargetError::Missing) => {
                // Not every server says which part of the path is missing.
                self.demand_folder().await?;
                return Ok(None);
            }
            file => file?,
        };
        let number = self.session.number(&file, self.control).await;
        let closed = self.close(&file).await;
        // The first error is the reason of the second one.
        let number = number?;
        closed?;
        Ok(Some(Look {
            attributes: Attributes {
                size: Some(file.size),
                modified: moment(file.modified),
                changed: moment(file.changed),
                id: number.map(u128::from),
                version: None,
            },
            clock: self.session.clock().and_then(|clock| clock.at(now)),
        }))
    }

    async fn demand_folder(&mut self) -> Result<()> {
        let path = self.path(Resource::Folder)?;
        let folder = self.open(&path, Purpose::Folder).await;
        let folder = folder.map_err(|error| match error {
            TargetError::Missing => TargetError::NoFolder,
            error => error,
        })?;
        self.close(&folder).await
    }

    pub(super) async fn load(&mut self, resource: Resource<'_>, limit: u64) -> Result<Vec<u8>> {
        let path = self.path(resource)?;
        let file = self.open(&path, Purpose::Read).await?;
        let content = self.read(&file, limit).await;
        // What was read is right, even if the connection ends now.
        let _ = self.close(&file).await;
        content
    }

    async fn read(&mut self, file: &Opened, limit: u64) -> Result<Vec<u8>> {
        if file.size > limit {
            return Err(TargetError::TooLarge);
        }
        let size = usize::try_from(file.size).map_err(|_| TargetError::TooLarge)?;
        let mut content = Vec::new();
        content
            .try_reserve_exact(size)
            .map_err(|_| TargetError::TooLarge)?;
        // Never more than was announced: nobody can write the file now.
        while let Some(missing) = size.checked_sub(content.len()).filter(|it| *it > 0) {
            let length = missing.min(self.session.most_to_read());
            let offset = u64::try_from(content.len()).map_err(|_| TargetError::TooLarge)?;
            let piece = self
                .session
                .read(file, offset, length, self.control)
                .await?;
            if piece.is_empty() {
                return Err(TargetError::NotReachable);
            }
            content.extend_from_slice(&piece);
        }
        Ok(content)
    }

    /// Writes a new file. If there is one with this name already, nothing happens.
    pub(super) async fn create(&mut self, resource: Resource<'_>, content: &[u8]) -> Result<()> {
        let path = self.path(resource)?;
        let file = self.open(&path, Purpose::Create).await;
        let file = file.map_err(|error| match error {
            TargetError::Missing => TargetError::NoFolder,
            error => error,
        })?;
        if let Err(error) = self.fill(&file, content).await {
            return Err(self.take_back(&file, error).await);
        }
        self.close(&file).await.map_err(|_| TargetError::Unknown)
    }

    /// Deletes a new file that could not be written completely. The error is the
    /// one from before if the target is certainly the same again.
    async fn take_back(&mut self, file: &Opened, error: TargetError) -> TargetError {
        let is_gone = self.session.mark_deleted(file, self.control).await.is_ok()
            && self.close(file).await.is_ok();
        if is_gone { error } else { TargetError::Unknown }
    }

    /// Writes into the file that is there, or into a new one. Whoever reads it
    /// before this is over gets a mixture (SYNC-26b).
    pub(super) async fn overwrite(&mut self, resource: Resource<'_>, content: &[u8]) -> Result<()> {
        let path = self.path(resource)?;
        let file = self.open(&path, Purpose::Overwrite).await;
        let file = file.map_err(|error| match error {
            TargetError::Missing => TargetError::NoFolder,
            error => error,
        })?;
        let written = self.replace_content(&file, content).await;
        let closed = self.close(&file).await;
        // The file is no longer the old one, or nobody knows.
        written.and(closed).map_err(|_| TargetError::Unknown)
    }

    async fn replace_content(&mut self, file: &Opened, content: &[u8]) -> Result<()> {
        let size = u64::try_from(content.len()).map_err(|_| TargetError::Refused)?;
        self.write(file, content).await?;
        if file.size > size {
            self.session.set_size(file, size, self.control).await?;
        }
        self.session.flush(file, self.control).await
    }

    async fn fill(&mut self, file: &Opened, content: &[u8]) -> Result<()> {
        self.write(file, content).await?;
        self.session.flush(file, self.control).await
    }

    async fn write(&mut self, file: &Opened, content: &[u8]) -> Result<()> {
        let mut rest = content;
        let mut offset = 0;
        while !rest.is_empty() {
            let length = rest.len().min(self.session.most_to_write());
            let piece = rest.get(..length).unwrap_or(rest);
            let written = self.session.write(file, offset, piece, self.control);
            let written = written.await?;
            rest = rest.get(written..).unwrap_or_default();
            let written = u64::try_from(written).map_err(|_| TargetError::Unknown)?;
            offset = offset.checked_add(written).ok_or(TargetError::Unknown)?;
        }
        Ok(())
    }

    pub(super) async fn rename(
        &mut self,
        from: Resource<'_>,
        to: Resource<'_>,
        existing: Existing,
    ) -> Result<()> {
        let (from, to) = (self.path(from)?, self.path(to)?);
        let replaces = existing == Existing::Replace;
        let file = self.open(&from, Purpose::Rename).await?;
        let renamed = self.session.set_name(&file, &to, replaces, self.control);
        let renamed = renamed.await;
        // The answer to the request itself counts, whatever happens now.
        let _ = self.close(&file).await;
        renamed.map_err(|error| match error {
            // This server cannot do it. Another attempt would not help.
            TargetError::Changed if replaces => TargetError::Refused,
            error => error,
        })
    }

    pub(super) async fn delete(&mut self, resource: Resource<'_>) -> Result<()> {
        let path = self.path(resource)?;
        let file = self.open(&path, Purpose::Delete).await?;
        if let Err(error) = self.session.mark_deleted(&file, self.control).await {
            let _ = self.close(&file).await;
            return Err(error);
        }
        // Only now it is deleted.
        self.close(&file).await.map_err(|_| TargetError::Unknown)
    }

    /// What is in the folder of the database.
    pub(super) async fn list(&mut self) -> Result<Listing> {
        let path = self.path(Resource::Folder)?;
        self.list_at(&path).await
    }

    /// What is in the folder with this path in the share.
    pub(super) async fn list_at(&mut self, path: &str) -> Result<Listing> {
        let now = self.control.uptime();
        let folder = self.open(path, Purpose::List).await;
        let folder = folder.map_err(|error| match error {
            TargetError::Missing => TargetError::NoFolder,
            error => error,
        })?;
        let items = self.items(&folder).await;
        let _ = self.close(&folder).await;
        Ok(Listing {
            items: items?.items,
            clock: self.session.clock().and_then(|clock| clock.at(now)),
        })
    }

    async fn items(&mut self, folder: &Opened) -> Result<Items> {
        let mut items = Items::default();
        while let Some(part) = self.session.next_part(folder, self.control).await? {
            items.read(&part)?;
        }
        Ok(items)
    }

    fn path(&self, resource: Resource<'_>) -> Result<String> {
        self.address.path(resource).ok_or(TargetError::Refused)
    }

    async fn open(&mut self, path: &str, purpose: Purpose) -> Result<Opened> {
        self.session.open(path, purpose, self.control).await
    }

    async fn close(&mut self, file: &Opened) -> Result<()> {
        self.session.close(file, self.control).await
    }
}
