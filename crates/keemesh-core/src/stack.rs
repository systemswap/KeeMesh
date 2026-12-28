//! Overwrites what a calculation leaves on the stack (KDBX-08).
//!
//! Keys live in buffers on the heap that are overwritten when they are
//! released. While a hash function or a cipher works, however, it holds parts
//! of them in local variables, and not all of these are overwritten by the
//! libraries. A stack that is used again soon covers such a rest by itself.
//! The stack of a thread that has ended is not: the system keeps it for the
//! next thread, and the key would stay in it for as long as the program runs.

use core::hint::black_box;

/// How much of the stack is overwritten. The calculations of this crate need
/// less.
const SIZE: usize = 128 << 10;

/// Overwrites the stack below the frame of the caller.
#[inline(never)]
pub(crate) fn overwrite() {
    // The compiler has to assume that the array is changed and read. A
    // reference to a constant one would lead to static memory and overwrite
    // nothing.
    let mut area = [0_u8; SIZE];
    black_box(&mut area);
}
