//! Secrets that are left in memory (SEC-03, SEC-45).

use std::{
    alloc::{GlobalAlloc, Layout, System},
    arch::asm,
    io,
};

/// Overwrites all memory at the moment in which it is released.
///
/// The types for secrets overwrite their own content, but others handle
/// secrets as well: the user interface keeps what is typed into a field and
/// what it shows as ordinary texts, which it releases without overwriting.
/// Such a copy would stay in the memory of the program after locking, until
/// something else happens to use the same place.
///
/// The program names it as its global allocator. It covers what is written in
/// Rust, not the libraries of the system.
#[derive(Debug, Default)]
pub struct WipingAllocator<A = System> {
    inner: A,
}

impl WipingAllocator {
    /// Takes the memory from the system.
    #[must_use]
    pub const fn new() -> Self {
        Self { inner: System }
    }
}

// SAFETY: Every call goes on to the inner allocator with the same arguments,
// so its guarantees hold. The only addition writes to a block that still
// belongs to the caller, within the size with which it was allocated.
//
// `realloc` is the one of the trait on purpose: it allocates, copies and
// releases. That of the system can move a block and leave the old one as it is.
#[allow(unsafe_code)]
unsafe impl<A: GlobalAlloc> GlobalAlloc for WipingAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as demanded of the caller.
        unsafe { self.inner.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as demanded of the caller.
        unsafe { self.inner.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: The caller gives back a block of this size and does not use
        // it any more. The empty assembly may read the block as far as the
        // compiler knows, so the writing before it cannot be left out.
        unsafe {
            block.write_bytes(0, layout.size());
            asm!("/* {0} */", in(reg) block, options(nostack, preserves_flags));
            self.inner.dealloc(block, layout);
        }
    }
}

/// Keeps the system from writing the memory of the program into a file if it
/// crashes, and from sending parts of it to somebody.
///
/// # Errors
///
/// The system refuses it, or it is not known how to do it there.
pub fn forbid_memory_dumps() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{Resource, Rlimit, setrlimit};

        // With 0 a program that collects dumps would still get one. The kernel
        // takes 1 as the sign to make none at all, and a file of one byte is
        // not written either.
        let none = Rlimit {
            current: Some(1),
            maximum: Some(1),
        };
        // The user may have forbidden them already.
        let limit = rustix::process::getrlimit(Resource::Core);
        if limit.maximum == Some(0) {
            return Ok(());
        }
        setrlimit(Resource::Core, none)?;
        Ok(())
    }
    #[cfg(windows)]
    return crate::windows::forbid_memory_dumps();
    #[cfg(not(any(target_os = "linux", windows)))]
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Looks at each block that it gets back.
    #[derive(Default)]
    struct Observer {
        released: RefCell<Vec<Vec<u8>>>,
    }

    // SAFETY: Everything is left to the allocator of the system.
    #[allow(unsafe_code)]
    unsafe impl GlobalAlloc for Observer {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as demanded of the caller.
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
            // SAFETY: The block has this size, and the test has filled it.
            unsafe {
                let content = std::slice::from_raw_parts(block, layout.size());
                self.released.borrow_mut().push(content.to_vec());
                System.dealloc(block, layout);
            }
        }
    }

    #[test]
    #[allow(unsafe_code)]
    fn a_block_is_empty_when_it_is_released_or_moved() {
        let memory = WipingAllocator::<Observer>::default();
        let layout = Layout::from_size_align(48, 8).unwrap();
        // SAFETY: Every block is used within its size and released once with
        // the layout that belongs to it.
        unsafe {
            let block = memory.alloc(layout);
            assert!(!block.is_null());
            block.write_bytes(7, 48);
            let larger = memory.realloc(block, layout, 96);
            assert!(!larger.is_null());
            assert_eq!(std::slice::from_raw_parts(larger, 48), [7; 48]);
            larger.write_bytes(7, 96);
            memory.dealloc(larger, Layout::from_size_align(96, 8).unwrap());
        }
        let released = memory.inner.released.into_inner();
        assert_eq!(released, [vec![0; 48], vec![0; 96]]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_crash_leaves_no_dump() {
        use rustix::process::{Resource, getrlimit};

        for _ in 0..2 {
            forbid_memory_dumps().unwrap();
            let limit = getrlimit(Resource::Core);
            assert!(limit.current.is_some_and(|limit| limit <= 1));
            assert!(limit.maximum.is_some_and(|limit| limit <= 1));
        }
    }
}
