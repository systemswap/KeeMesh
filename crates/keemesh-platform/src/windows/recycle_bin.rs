//! The recycle bin.

use std::{ffi::c_void, fs::File, io, path::Path, ptr};

use windows::{
    Win32::{
        Foundation::{E_ABORT, E_NOINTERFACE, E_POINTER, S_OK},
        System::Com::{CLSCTX_ALL, CoCreateInstance},
        UI::Shell::{
            FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
            IFileOperationProgressSink, IFileOperationProgressSink_Vtbl, IShellItem,
            SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR},
};

use super::{apartment::in_apartment, system_error, wide, without_prefix};
use crate::{Trash, files::FileStamp};

/// The recycle bin of the user.
#[derive(Debug)]
pub(crate) struct RecycleBin;

impl Trash for RecycleBin {
    fn take(&self, path: &Path, file: &File) -> io::Result<()> {
        let own = FileStamp::of(file)?;
        let is_there = || -> io::Result<bool> {
            match FileStamp::of_name(path) {
                Ok(found) => Ok(own.is_same_file(&found) != Some(false)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(error),
            }
        };
        if !is_there()? {
            return Err(io::ErrorKind::NotFound.into());
        }
        // The desktop does not know the prefix for long paths.
        let name = wide(without_prefix(std::path::absolute(path)?))?;
        in_apartment(|| recycle(&name))?;
        // The desktop does not count a file that was left out as an error.
        if is_there()? {
            return Err(io::ErrorKind::Other.into());
        }
        Ok(())
    }
}

fn recycle(name: &[u16]) -> io::Result<()> {
    // SAFETY: This thread is registered for COM, and all objects are released before
    // that ends. The text ends with a zero.
    #[allow(unsafe_code)]
    unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(system_error)?;
        // No question and no message: the program has asked, and shows what went wrong.
        let flags = FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE;
        operation.SetOperationFlags(flags).map_err(system_error)?;
        let item: IShellItem =
            SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).map_err(system_error)?;
        operation
            .DeleteItem(&item, &never_for_ever())
            .map_err(system_error)?;
        operation.PerformOperations().map_err(system_error)?;
        if operation
            .GetAnyOperationsAborted()
            .map_err(system_error)?
            .as_bool()
        {
            return Err(io::ErrorKind::Other.into());
        }
    }
    Ok(())
}

/// Hears of every step of the desktop and stops it before a file is deleted for ever.
///
/// Without a recycle bin, as on a memory stick or a server, or if the user has switched
/// it off, the desktop deletes the file without a word when no questions are allowed.
///
/// The object is a constant without any state. It is there as long as the program, so
/// nobody has to count who uses it.
#[repr(C)]
struct Guard {
    methods: &'static IFileOperationProgressSink_Vtbl,
}

static GUARD: Guard = Guard { methods: &METHODS };

fn never_for_ever() -> IFileOperationProgressSink {
    let this = ptr::from_ref(&GUARD).cast_mut().cast::<c_void>();
    // SAFETY: `GUARD` begins with the table of the methods of this interface, as every
    // object of COM does. It is never written to, and never released.
    #[allow(unsafe_code)]
    unsafe {
        IFileOperationProgressSink::from_raw(this)
    }
}

/// What the desktop is told before it deletes a file. The flag says that the file goes
/// to the recycle bin; the desktop leaves it out if that is not possible.
fn before_deletion(flags: u32) -> HRESULT {
    if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0.cast_unsigned() == 0 {
        E_ABORT
    } else {
        S_OK
    }
}

/// The methods of [`GUARD`]. All but one only agree.
static METHODS: IFileOperationProgressSink_Vtbl = {
    type This = *mut c_void;
    type Item = *mut c_void;
    type Name = PCWSTR;

    #[allow(unsafe_code)]
    unsafe extern "system" fn query(this: This, id: *const GUID, found: *mut This) -> HRESULT {
        if id.is_null() || found.is_null() {
            return E_POINTER;
        }
        // SAFETY: The caller passes the identifier of an interface and a place for the
        // answer, and neither is null.
        unsafe {
            let is_known = [IUnknown::IID, IFileOperationProgressSink::IID].contains(&*id);
            *found = if is_known { this } else { ptr::null_mut() };
            if is_known { S_OK } else { E_NOINTERFACE }
        }
    }
    extern "system" fn count(_: This) -> u32 {
        1
    }
    extern "system" fn agree(_: This) -> HRESULT {
        S_OK
    }
    extern "system" fn finish(_: This, _: HRESULT) -> HRESULT {
        S_OK
    }
    extern "system" fn before_name(_: This, _: u32, _: Item, _: Name) -> HRESULT {
        S_OK
    }
    extern "system" fn after_name(
        _: This,
        _: u32,
        _: Item,
        _: Name,
        _: HRESULT,
        _: Item,
    ) -> HRESULT {
        S_OK
    }
    extern "system" fn before_place(_: This, _: u32, _: Item, _: Item, _: Name) -> HRESULT {
        S_OK
    }
    extern "system" fn after_place(
        _: This,
        _: u32,
        _: Item,
        _: Item,
        _: Name,
        _: HRESULT,
        _: Item,
    ) -> HRESULT {
        S_OK
    }
    extern "system" fn before_delete(_: This, flags: u32, _: Item) -> HRESULT {
        before_deletion(flags)
    }
    extern "system" fn after_delete(_: This, _: u32, _: Item, _: HRESULT, _: Item) -> HRESULT {
        S_OK
    }
    #[allow(clippy::too_many_arguments)]
    extern "system" fn after_new(
        _: This,
        _: u32,
        _: Item,
        _: Name,
        _: Name,
        _: u32,
        _: HRESULT,
        _: Item,
    ) -> HRESULT {
        S_OK
    }
    extern "system" fn progress(_: This, _: u32, _: u32) -> HRESULT {
        S_OK
    }

    IFileOperationProgressSink_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: query,
            AddRef: count,
            Release: count,
        },
        StartOperations: agree,
        FinishOperations: finish,
        PreRenameItem: before_name,
        PostRenameItem: after_name,
        PreMoveItem: before_place,
        PostMoveItem: after_place,
        PreCopyItem: before_place,
        PostCopyItem: after_place,
        PreDeleteItem: before_delete,
        PostDeleteItem: after_delete,
        PreNewItem: before_name,
        PostNewItem: after_new,
        UpdateProgress: progress,
        ResetTimer: agree,
        PauseTimer: agree,
        ResumeTimer: agree,
    }
};

#[cfg(test)]
mod tests {
    use std::fs;

    use windows::Win32::Foundation::E_NOTIMPL;

    use super::*;
    use crate::testing::TestFolder;

    /// The file is never lost without a word: if the recycle bin has not taken it, it is
    /// where it was. That may only be because the system does not know the call.
    #[test]
    fn a_file_is_taken_or_stays() {
        let folder = TestFolder::new();
        let path = folder.path().join("invented \u{E9}.txt");
        fs::write(&path, "invented").unwrap();
        let file = File::options().read(true).write(true).open(&path).unwrap();
        match RecycleBin.take(&path, &file) {
            Ok(()) => assert!(!path.exists()),
            Err(error) => {
                assert_eq!(error.raw_os_error(), Some(E_NOTIMPL.0), "{error}");
                assert_eq!(fs::read(&path).unwrap(), b"invented");
            }
        }
    }

    #[test]
    fn another_file_with_the_name_stays() {
        let folder = TestFolder::new();
        let (path, moved) = (folder.path().join("file"), folder.path().join("moved"));
        fs::write(&path, "old").unwrap();
        let file = File::options().read(true).write(true).open(&path).unwrap();
        fs::rename(&path, &moved).unwrap();
        let error = RecycleBin.take(&path, &file).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        fs::write(&path, "new").unwrap();
        let error = RecycleBin.take(&path, &file).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(folder.names(), ["file", "moved"]);
    }

    #[test]
    #[allow(unsafe_code)]
    fn nothing_is_deleted_for_ever() {
        let guard = never_for_ever();
        let recycled = TSF_DELETE_RECYCLE_IF_POSSIBLE.0.cast_unsigned();
        // SAFETY: The object is constant, and no method uses what it gets.
        unsafe {
            guard.PreDeleteItem(recycled | 3, None).unwrap();
            let error = guard.PreDeleteItem(3, None).unwrap_err();
            assert_eq!(error.code(), E_ABORT);
            guard.StartOperations().unwrap();
            guard.UpdateProgress(2, 1).unwrap();
        }
        let same: IUnknown = guard.cast().unwrap();
        assert_eq!(same.as_raw(), guard.as_raw());
        assert!(guard.cast::<IShellItem>().is_err());
    }
}
