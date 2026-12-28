//! The single requests for files, and what is taken from their answers.
//!
//! All of them are the plain ones of the protocol. The ready-made actions of the
//! library repeat a request in some cases, open links instead of files, and
//! replace characters in names.

use smb2::{
    msg::{
        close::CloseRequest,
        create::{CreateRequest, CreateResponse, ImpersonationLevel, ShareAccess},
        flush::FlushRequest,
        query_directory::{FileInformationClass, QueryDirectoryFlags, QueryDirectoryRequest},
        query_info::{InfoType, QueryInfoRequest, QueryInfoResponse},
        read::ReadRequest,
        set_info::SetInfoRequest,
        write::{WriteRequest, WriteResponse},
    },
    pack::{ReadCursor, Unpack},
    types::{
        Command, FileId, OplockLevel,
        flags::{FileAccessMask, FileAttributes},
        status::NtStatus,
    },
};

use super::{
    outcome::of_status,
    purpose::Purpose,
    session::{Answer, Session},
};
use crate::target::{Control, Result, TargetError};

/// Options for opening ([MS-SMB2], section 2.2.13).
mod options {
    pub(super) const IS_FOLDER: u32 = 0x0000_0001;
    pub(super) const IS_NO_FOLDER: u32 = 0x0000_0040;
}

/// Kinds of information about a file ([MS-FSCC], section 2.4).
mod kinds {
    pub(super) const NUMBER: u8 = 6;
    pub(super) const NAME: u8 = 10;
    pub(super) const DELETION: u8 = 13;
    pub(super) const SIZE: u8 = 20;
}

/// Where the content begins in an answer to a read, counted from the start of the
/// message, and how long the message is before the part that this module sees.
const HEADER: usize = 64;

/// A file or folder that is open at the server.
///
/// It has to be closed. If that does not work, the session is given up, because
/// others would be kept from the file for as long as it lasts.
#[must_use]
pub(super) struct Opened {
    id: FileId,
    pub(super) size: u64,
    /// The time of the last write, as the server writes it.
    pub(super) modified: u64,
    /// The time of the last change of any kind.
    pub(super) changed: u64,
}

impl Session {
    /// Opens a file or folder.
    ///
    /// # Errors
    ///
    /// * what [`of_status`] makes of a refusal,
    /// * [`TargetError::Unknown`] if a file may have been created,
    /// * the errors of the connection.
    pub(super) async fn open(
        &mut self,
        path: &str,
        purpose: Purpose,
        control: &dyn Control,
    ) -> Result<Opened> {
        let is_folder = matches!(purpose, Purpose::Folder | Purpose::List);
        let request = CreateRequest {
            requested_oplock_level: OplockLevel::None,
            impersonation_level: ImpersonationLevel::Impersonation,
            desired_access: FileAccessMask::new(purpose.access()),
            file_attributes: if is_folder { 0 } else { FileAttributes::NORMAL },
            share_access: ShareAccess(purpose.sharing()),
            create_disposition: purpose.disposition(),
            create_options: if is_folder {
                options::IS_FOLDER
            } else {
                options::IS_NO_FOLDER
            },
            name: path.to_owned(),
            create_contexts: Vec::new(),
        };
        let answer = if purpose.changes() {
            self.change(Command::Create, &request, 0, control).await?
        } else {
            self.ask(Command::Create, &request, 0, control).await?
        };
        demand_success(&answer)?;
        let Ok(opened) = CreateResponse::unpack(&mut ReadCursor::new(&answer.content)) else {
            // A file is open now, and nobody knows its number.
            self.give_up();
            return Err(if purpose.changes() {
                TargetError::Unknown
            } else {
                TargetError::Refused
            });
        };
        Ok(Opened {
            id: opened.file_id,
            size: opened.end_of_file,
            modified: opened.last_write_time.0,
            changed: opened.change_time.0,
        })
    }

    /// Closes a file or folder.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Refused`] if the server refuses that,
    /// * the errors of the connection.
    pub(super) async fn close(&mut self, file: &Opened, control: &dyn Control) -> Result<()> {
        let request = CloseRequest {
            flags: 0,
            file_id: file.id,
        };
        let answer = self.ask(Command::Close, &request, 0, control).await?;
        if answer.status != NtStatus::SUCCESS {
            self.give_up();
            return Err(TargetError::Refused);
        }
        Ok(())
    }

    /// The number of a file. `None` if the server has none: a file without a
    /// number has a zero or only ones ([MS-FSCC], section 2.4.26).
    ///
    /// # Errors
    ///
    /// The errors of the connection.
    pub(super) async fn number(
        &mut self,
        file: &Opened,
        control: &dyn Control,
    ) -> Result<Option<u64>> {
        let request = QueryInfoRequest {
            info_type: InfoType::File,
            file_info_class: kinds::NUMBER,
            output_buffer_length: 8,
            additional_information: 0,
            flags: 0,
            file_id: file.id,
            input_buffer: Vec::new(),
        };
        let answer = self.ask(Command::QueryInfo, &request, 0, control).await?;
        if answer.status != NtStatus::SUCCESS {
            return Ok(None);
        }
        let content = QueryInfoResponse::unpack(&mut ReadCursor::new(&answer.content));
        let content = content.map_err(|_| TargetError::Refused)?.output_buffer;
        let number = content.first_chunk().ok_or(TargetError::Refused)?;
        let number = u64::from_le_bytes(*number);
        Ok((number != 0 && number != u64::MAX).then_some(number))
    }

    /// Reads a piece of a file. It is shorter than `length` if the server likes,
    /// and empty at the end of the file.
    ///
    /// # Errors
    ///
    /// * what [`of_status`] makes of a refusal,
    /// * [`TargetError::Refused`] if there is more than was asked for,
    /// * the errors of the connection.
    pub(super) async fn read(
        &mut self,
        file: &Opened,
        offset: u64,
        length: usize,
        control: &dyn Control,
    ) -> Result<smb2::Bytes> {
        let request = ReadRequest {
            // The content is to begin right after the fixed part of the answer.
            padding: 0x50,
            flags: 0,
            length: u32::try_from(length).map_err(|_| TargetError::Refused)?,
            offset,
            file_id: file.id,
            minimum_count: 0,
            channel: 0,
            remaining_bytes: 0,
            read_channel_info: Vec::new(),
        };
        let answer = self.ask(Command::Read, &request, length, control).await?;
        if answer.status == NtStatus::END_OF_FILE {
            return Ok(smb2::Bytes::new());
        }
        demand_success(&answer)?;
        let content = content_of_read(&answer.content).ok_or(TargetError::Refused)?;
        if content.len() > length {
            return Err(TargetError::Refused);
        }
        Ok(answer.content.slice_ref(content))
    }

    /// Writes a piece of a file and returns how much of it was written.
    ///
    /// # Errors
    ///
    /// * what [`of_status`] makes of a refusal,
    /// * [`TargetError::Unknown`] without a clear answer,
    /// * the errors of the connection.
    pub(super) async fn write(
        &mut self,
        file: &Opened,
        offset: u64,
        piece: &[u8],
        control: &dyn Control,
    ) -> Result<usize> {
        let mut data = Vec::new();
        data.try_reserve_exact(piece.len())
            .map_err(|_| TargetError::Refused)?;
        data.extend_from_slice(piece);
        let request = WriteRequest {
            data_offset: 0x70,
            offset,
            file_id: file.id,
            channel: 0,
            remaining_bytes: 0,
            write_channel_info_offset: 0,
            write_channel_info_length: 0,
            flags: 0,
            data,
        };
        let answer = self
            .change(Command::Write, &request, piece.len(), control)
            .await?;
        demand_change(&answer)?;
        let written = WriteResponse::unpack(&mut ReadCursor::new(&answer.content));
        let written = written.map_err(|_| TargetError::Unknown)?.count;
        let written = usize::try_from(written).ok();
        written
            .filter(|written| (1..=piece.len()).contains(written))
            .ok_or(TargetError::Unknown)
    }

    /// Makes the server put on its disk what was written. Without this, a power
    /// failure there could leave an empty file with the right name.
    ///
    /// # Errors
    ///
    /// As [`Session::write`].
    pub(super) async fn flush(&mut self, file: &Opened, control: &dyn Control) -> Result<()> {
        let request = FlushRequest { file_id: file.id };
        let answer = self.change(Command::Flush, &request, 0, control).await?;
        demand_change(&answer)
    }

    /// Gives a file another name, in one step.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Changed`] if there is a file with this name and it is not
    ///   to be replaced,
    /// * as [`Session::write`].
    pub(super) async fn set_name(
        &mut self,
        file: &Opened,
        path: &str,
        replaces: bool,
        control: &dyn Control,
    ) -> Result<()> {
        let name: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = u32::try_from(name.len()).map_err(|_| TargetError::Refused)?;
        // [MS-FSCC], section 2.4.43.2: seven bytes without a meaning, and the
        // folder is always the share.
        let mut information = vec![u8::from(replaces)];
        information.extend_from_slice(&[0; 7 + 8]);
        information.extend_from_slice(&length.to_le_bytes());
        information.extend_from_slice(&name);
        self.set(file, kinds::NAME, information, control).await
    }

    /// Marks a file for deletion. It is gone when it is closed.
    ///
    /// # Errors
    ///
    /// As [`Session::write`].
    pub(super) async fn mark_deleted(
        &mut self,
        file: &Opened,
        control: &dyn Control,
    ) -> Result<()> {
        self.set(file, kinds::DELETION, vec![1], control).await
    }

    /// Cuts a file off, or makes it longer.
    ///
    /// # Errors
    ///
    /// As [`Session::write`].
    pub(super) async fn set_size(
        &mut self,
        file: &Opened,
        size: u64,
        control: &dyn Control,
    ) -> Result<()> {
        let size = size.to_le_bytes().to_vec();
        self.set(file, kinds::SIZE, size, control).await
    }

    async fn set(
        &mut self,
        file: &Opened,
        kind: u8,
        information: Vec<u8>,
        control: &dyn Control,
    ) -> Result<()> {
        let request = SetInfoRequest {
            info_type: InfoType::File,
            file_info_class: kind,
            additional_information: 0,
            file_id: file.id,
            buffer: information,
        };
        let answer = self.change(Command::SetInfo, &request, 0, control).await?;
        demand_change(&answer)
    }

    /// The next part of what is in a folder, or `None` if there is no more. It
    /// still has to be [read](super::directory::Items::read).
    ///
    /// # Errors
    ///
    /// * what [`of_status`] makes of a refusal,
    /// * the errors of the connection.
    pub(super) async fn next_part(
        &mut self,
        folder: &Opened,
        control: &dyn Control,
    ) -> Result<Option<Vec<u8>>> {
        let length = self.most_to_list();
        let request = QueryDirectoryRequest {
            file_information_class: FileInformationClass::FileDirectoryInformation,
            flags: QueryDirectoryFlags(0),
            file_index: 0,
            file_id: folder.id,
            output_buffer_length: u32::try_from(length).map_err(|_| TargetError::Refused)?,
            file_name: "*".to_owned(),
        };
        let answer = self
            .ask(Command::QueryDirectory, &request, length, control)
            .await?;
        if matches!(
            answer.status,
            NtStatus::NO_MORE_FILES | NtStatus::NO_SUCH_FILE
        ) {
            return Ok(None);
        }
        demand_success(&answer)?;
        let part = smb2::msg::query_directory::QueryDirectoryResponse::unpack(
            &mut ReadCursor::new(&answer.content),
        );
        Ok(Some(part.map_err(|_| TargetError::Refused)?.output_buffer))
    }
}

fn demand_success(answer: &Answer) -> Result<()> {
    if answer.status == NtStatus::SUCCESS {
        return Ok(());
    }
    Err(of_status(answer.status))
}

/// Something between success and a refusal leaves open whether anything has
/// changed.
fn demand_change(answer: &Answer) -> Result<()> {
    if answer.status == NtStatus::SUCCESS || answer.status.is_error() {
        return demand_success(answer);
    }
    Err(TargetError::Unknown)
}

/// The content in an answer to a read ([MS-SMB2], section 2.2.20). It is where
/// the answer says, and this need not be right after the fixed part.
fn content_of_read(answer: &[u8]) -> Option<&[u8]> {
    let &[17, 0, start, _, a, b, c, d, ..] = answer else {
        return None;
    };
    let length = usize::try_from(u32::from_le_bytes([a, b, c, d])).ok()?;
    if length == 0 {
        return Some(&[]);
    }
    let start = usize::from(start).checked_sub(HEADER)?;
    // The fixed part is no content.
    if start < 16 {
        return None;
    }
    answer.get(start..)?.get(..length)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(start: u8, length: u32, behind: &[u8]) -> Vec<u8> {
        let mut answer = vec![17, 0, start, 0];
        answer.extend_from_slice(&length.to_le_bytes());
        answer.extend_from_slice(&[0; 8]);
        answer.extend_from_slice(behind);
        answer
    }

    #[test]
    fn the_content_is_where_the_answer_says() {
        for (start, length, expected) in [
            (80, 3, Some("abc")),
            (82, 2, Some("cd")),
            (80, 5, Some("abcde")),
            (80, 0, Some("")),
            (0, 0, Some("")),
            (80, 6, None),
            (85, 1, None),
            (255, 1, None),
            (80, u32::MAX, None),
            // In front of the content, or in front of all of it.
            (79, 1, None),
            (64, 1, None),
            (0, 1, None),
        ] {
            let answer = answer(start, length, b"abcde");
            let found = content_of_read(&answer);
            assert_eq!(found, expected.map(str::as_bytes), "{start} {length}");
        }
        assert_eq!(content_of_read(&answer(80, 0, b"")[..7]), None);
        assert_eq!(content_of_read(&[16; 20]), None);
    }
}
