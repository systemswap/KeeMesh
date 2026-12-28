//! Threads that share a piece of work with secrets.
//!
//! The libraries hand their tasks to the thread pool of `rayon` in which they
//! are called. Without a pool of our own that would be the global one, which
//! starts a thread for every core even for a single task, takes its size from
//! an environment variable and ends the program with a panic if the threads
//! cannot be started.

use rayon::ThreadPoolBuilder;

use crate::{
    error::{Error, Result},
    stack,
};

/// Does some work that can be shared by up to `tasks` threads, and overwrites
/// what is left on their stacks: the system keeps these stacks after the
/// threads have ended (KDBX-08).
///
/// # Errors
///
/// [`Error::OutOfMemory`] if the threads cannot be started.
pub(super) fn share<T: Send>(tasks: usize, work: impl FnOnce() -> T + Send) -> Result<T> {
    // The pool is put together on the stack and moved to the heap, with gaps
    // that keep what was in this place before. It must not be a key.
    stack::overwrite();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let pool = ThreadPoolBuilder::new()
        .num_threads(threads_for(tasks, cores))
        .build()
        .map_err(|_| Error::OutOfMemory)?;
    let result = pool.install(work);
    pool.broadcast(|_| stack::overwrite());
    Ok(result)
}

/// Number of threads for a number of tasks: one each, but never more than the
/// machine has cores. A value from a file must not start hundreds of threads.
fn threads_for(tasks: usize, cores: usize) -> usize {
    tasks.clamp(1, cores.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_never_outnumber_the_cores() {
        assert_eq!(threads_for(0, 8), 1);
        assert_eq!(threads_for(1, 8), 1);
        assert_eq!(threads_for(4, 8), 4);
        assert_eq!(threads_for(8, 8), 8);
        assert_eq!(threads_for(1024, 8), 8);
        assert_eq!(threads_for(usize::MAX, 1), 1);
        assert_eq!(threads_for(2, 0), 1);
    }

    #[test]
    fn the_work_runs_in_the_pool() {
        assert_eq!(share(1, rayon::current_num_threads), Ok(1));
        assert_eq!(share(1, || Err::<(), _>(7)), Ok(Err(7)));
    }
}
