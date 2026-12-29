//! What the server does with a request for files.

use smb2::{
    msg::{
        close::{CloseRequest, CloseResponse},
        create::{CreateAction, CreateRequest, CreateResponse},
        echo::EchoResponse,
        flush::{FlushRequest, FlushResponse},
        ioctl::{
            FSCTL_VALIDATE_NEGOTIATE_INFO, IoctlRequest, IoctlResponse,
            ValidateNegotiateInfoResponse,
        },
        query_directory::{FileInformationClass, QueryDirectoryRequest, QueryDirectoryResponse},
        query_info::{InfoType, QueryInfoRequest, QueryInfoResponse},
        read::{ReadRequest, ReadResponse},
        set_info::{SetInfoRequest, SetInfoResponse},
        tree_connect::{ShareType, TreeConnectRequest, TreeConnectResponse},
        write::{WriteRequest, WriteResponse},
    },
    pack::FileTime,
    types::{
        Command, Dialect, FileId, OplockLevel,
        flags::{SecurityMode, ShareCapabilities, ShareFlags},
    },
};

use super::{
    connection::{GUID, abilities, packed, refusal, unpacked},
    disk::{Done, status},
    server::{Answer, State},
    shares::Shares,
};

/// Does what a request says.
pub(crate) fn carry_out(state: &mut State, command: Command, body: &[u8], session: u64) -> Answer {
    if !state.sessions.contains(&session) {
        return refusal(command, status::SESSION_DELETED);
    }
    match done(state, command, body, session) {
        Ok(body) => Answer {
            status: status::SUCCESS,
            command,
            body,
        },
        Err(status) => refusal(command, status),
    }
}

/// The number of an open file has two halves here that belong together.
fn number(file: FileId) -> Done<u64> {
    if file.persistent == !file.volatile {
        Ok(file.volatile)
    } else {
        Err(status::FILE_CLOSED)
    }
}

fn done(state: &mut State, command: Command, body: &[u8], session: u64) -> Done<Vec<u8>> {
    let disk = &mut state.disk;
    let body = match command {
        Command::TreeConnect => {
            let request: TreeConnectRequest = unpacked(body);
            let has_pipes = state.shares.enter(&request.path)?;
            packed(&TreeConnectResponse {
                share_type: if has_pipes {
                    ShareType::Pipe
                } else {
                    ShareType::Disk
                },
                share_flags: ShareFlags::default(),
                // A part of DFS. Nobody has to follow that.
                capabilities: ShareCapabilities::new(ShareCapabilities::DFS),
                maximal_access: 0x001F_01FF,
            })
        }
        Command::Ioctl => {
            let request: IoctlRequest = unpacked(body);
            if request.ctl_code != FSCTL_VALIDATE_NEGOTIATE_INFO {
                let fault = format!("control code {:X}", request.ctl_code);
                state.faults.push(fault);
                return Err(status::NOT_SUPPORTED);
            }
            let dialect = if state.settings.is_weakened {
                Dialect::Smb3_1_1
            } else {
                state.settings.dialect
            };
            let answer = ValidateNegotiateInfoResponse {
                capabilities: abilities(state),
                guid: GUID,
                security_mode: SecurityMode::new(SecurityMode::SIGNING_ENABLED),
                dialect: dialect.into(),
            };
            packed(&IoctlResponse {
                ctl_code: request.ctl_code,
                file_id: request.file_id,
                flags: 0,
                output_data: packed(&answer),
            })
        }
        Command::Echo => packed(&EchoResponse),
        // The library leaves a share again if it is of another kind.
        Command::TreeDisconnect => vec![4, 0, 0, 0],
        Command::Create => {
            let request: CreateRequest = unpacked(body);
            if let Some(pipe) = state.shares.open(&request.name) {
                return Ok(opened(pipe?));
            }
            let (handle, is_new) = disk.open(&request, session)?;
            let file = disk.opened(handle);
            let time = |time: fn(&super::disk::File) -> u64| FileTime(file.map_or(1, time));
            packed(&CreateResponse {
                oplock_level: OplockLevel::None,
                flags: 0,
                create_action: if is_new {
                    CreateAction::FileCreated
                } else {
                    CreateAction::FileOpened
                },
                creation_time: FileTime(1),
                last_access_time: time(|file| file.accessed),
                last_write_time: time(|file| file.modified),
                change_time: time(|file| file.changed),
                allocation_size: 4096,
                end_of_file: file.map_or(0, |file| file.content.len().try_into().unwrap()),
                file_attributes: if file.is_some() { 0x20 } else { 0x10 },
                file_id: FileId {
                    persistent: !handle,
                    volatile: handle,
                },
                create_contexts: vec![],
            })
        }
        Command::Close => {
            let request: CloseRequest = unpacked(body);
            if Shares::is_pipe(request.file_id) {
                return Ok(closed());
            }
            let handle = number(request.file_id)?;
            if disk.is_unfinished(handle) {
                state
                    .faults
                    .push("a file was closed without a flush".to_owned());
            }
            disk.close(handle)?;
            closed()
        }
        Command::Read => {
            let request: ReadRequest = unpacked(body);
            let data = if Shares::is_pipe(request.file_id) {
                state.shares.say(request.length)
            } else {
                disk.read(number(request.file_id)?, request.offset, request.length)?
            };
            packed(&ReadResponse {
                data_offset: 0x50,
                data_remaining: 0,
                flags: 0,
                data,
            })
        }
        Command::Write => {
            let request: WriteRequest = unpacked(body);
            assert_eq!(request.data_offset, 0x70);
            let count = if Shares::is_pipe(request.file_id) {
                state.shares.hear(&request.data);
                request.data.len()
            } else {
                disk.write(number(request.file_id)?, request.offset, &request.data)?
            };
            packed(&WriteResponse {
                count: count.try_into().unwrap(),
                remaining: 0,
                write_channel_info_offset: 0,
                write_channel_info_length: 0,
            })
        }
        Command::Flush => {
            let request: FlushRequest = unpacked(body);
            disk.flush(number(request.file_id)?)?;
            packed(&FlushResponse)
        }
        Command::QueryInfo => {
            let request: QueryInfoRequest = unpacked(body);
            assert_eq!(
                (request.info_type, request.file_info_class),
                (InfoType::File, 6)
            );
            let file = disk.number_of(number(request.file_id)?)?;
            packed(&QueryInfoResponse {
                output_buffer: file.to_le_bytes().to_vec(),
            })
        }
        Command::SetInfo => {
            let request: SetInfoRequest = unpacked(body);
            let handle = number(request.file_id)?;
            let content = &request.buffer;
            match request.file_info_class {
                10 => {
                    let length = u32::from_le_bytes(content[16..20].try_into().unwrap());
                    let name = &content[20..];
                    assert_eq!(usize::try_from(length).unwrap(), name.len());
                    assert_eq!(content[1..16], [0; 15]);
                    let units = name.chunks(2);
                    let units = units.map(|it| u16::from_le_bytes([it[0], it[1]]));
                    let path = String::from_utf16(&units.collect::<Vec<_>>()).unwrap();
                    disk.rename(handle, &path, content[0] == 1)?;
                }
                13 => {
                    assert_eq!(*content, [1]);
                    disk.mark_deleted(handle)?;
                }
                20 => {
                    let size = u64::from_le_bytes(content[..].try_into().unwrap());
                    disk.set_size(handle, size)?;
                }
                class => panic!("nobody needs {class}"),
            }
            packed(&SetInfoResponse)
        }
        Command::QueryDirectory => {
            let request: QueryDirectoryRequest = unpacked(body);
            let class = request.file_information_class;
            assert_eq!(class, FileInformationClass::FileDirectoryInformation);
            assert_eq!(request.file_name, "*");
            let room = usize::try_from(request.output_buffer_length).unwrap();
            packed(&QueryDirectoryResponse {
                output_buffer: disk.list(number(request.file_id)?, room)?,
            })
        }
        command => panic!("nobody needs {command:?}"),
    };
    Ok(body)
}

/// A pipe is open. It has no times and no size.
fn opened(file_id: FileId) -> Vec<u8> {
    packed(&CreateResponse {
        oplock_level: OplockLevel::None,
        flags: 0,
        create_action: CreateAction::FileOpened,
        creation_time: FileTime(0),
        last_access_time: FileTime(0),
        last_write_time: FileTime(0),
        change_time: FileTime(0),
        allocation_size: 0,
        end_of_file: 0,
        file_attributes: 0x80,
        file_id,
        create_contexts: vec![],
    })
}

fn closed() -> Vec<u8> {
    packed(&CloseResponse {
        flags: 0,
        creation_time: FileTime(0),
        last_access_time: FileTime(0),
        last_write_time: FileTime(0),
        change_time: FileTime(0),
        allocation_size: 0,
        end_of_file: 0,
        file_attributes: 0,
    })
}
