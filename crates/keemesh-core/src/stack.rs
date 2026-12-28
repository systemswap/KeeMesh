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

/// Does some work and overwrites the part of the stack it has used.
///
/// The result has to keep its secrets on the heap: it is moved to the caller.
/// What a panic leaves behind is not covered.
pub(crate) fn leave_no_trace<T>(work: impl FnOnce() -> T) -> T {
    let result = in_own_frame(work);
    overwrite();
    result
}

/// Everything that `work` puts on the stack lies below the frame of the
/// caller, where [`overwrite`] reaches it.
#[inline(never)]
fn in_own_frame<T>(work: impl FnOnce() -> T) -> T {
    work()
}

/// Overwrites the stack below the frame of the caller.
#[inline(never)]
pub(crate) fn overwrite() {
    // The compiler has to assume that the array is changed and read. A
    // reference to a constant one would lead to static memory and overwrite
    // nothing.
    let mut area = [0_u8; SIZE];
    black_box(&mut area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_comes_through() {
        let text = String::from("work");
        assert_eq!(leave_no_trace(|| text.len()), 4);
        let failed: Result<(), u8> = leave_no_trace(|| Err(7));
        assert_eq!(failed, Err(7));
    }
}
