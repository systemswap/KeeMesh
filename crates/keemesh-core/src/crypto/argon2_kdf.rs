//! Argon2 (RFC 9106).
//!
//! Lanes and threads are different things. The number of lanes comes from the
//! file and is part of the result. The number of threads that share the lanes
//! is decided here and changes only the speed. The library hands the lanes as
//! tasks to the thread pool of `rayon` in which it is called. Without a pool
//! of our own that would be the global one, which starts a thread for every
//! core even for a single lane, takes its size from an environment variable
//! and ends the program with a panic if the threads cannot be started.

use argon2::{Algorithm, AssociatedData, Block, ParamsBuilder, Version};
use rayon::{ThreadPool, ThreadPoolBuilder};
use zeroize::Zeroize;

use super::{Argon2, Argon2Variant, Argon2Version};
use crate::{
    error::{Error, KdfParameter, ParameterProblem, Result},
    secret::SecretKey,
    stack,
};

/// The most associated data the library takes.
pub(super) const MAX_ASSOCIATED_DATA: usize = argon2::Params::MAX_DATA_LEN;

/// The memory Argon2 works in.
///
/// It belongs to this crate and not to the library for two reasons. Memory
/// that is not available has to be an error and must not end the program
/// (KDBX-07), and the memory is overwritten afterwards: the derived key
/// follows from its last blocks with a single step (KDBX-08).
struct Memory(Vec<Block>);

impl Memory {
    fn new(blocks: usize) -> Result<Self> {
        let mut memory = Vec::new();
        memory
            .try_reserve_exact(blocks)
            .map_err(|_| Error::OutOfMemory)?;
        memory.resize(blocks, Block::new());
        Ok(Self(memory))
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.0.iter_mut().for_each(Zeroize::zeroize);
    }
}

/// Number of threads for a number of lanes: one each, but never more than the
/// machine has cores. A value from a file must not start hundreds of threads.
fn threads_for(lanes: u32, cores: usize) -> usize {
    usize::try_from(lanes)
        .unwrap_or(usize::MAX)
        .clamp(1, cores.max(1))
}

/// A thread pool that lives as long as one derivation.
fn thread_pool(lanes: u32) -> Result<ThreadPool> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    ThreadPoolBuilder::new()
        .num_threads(threads_for(lanes, cores))
        .build()
        .map_err(|_| Error::OutOfMemory)
}

/// Derives a key of 32 bytes. The caller has checked the ranges.
pub(super) fn derive(params: &Argon2, composite: &SecretKey<32>) -> Result<SecretKey<32>> {
    let mut key = SecretKey::zeroed();
    hash(params, composite.expose(), key.expose_mut())?;
    Ok(key)
}

fn hash(params: &Argon2, password: &[u8], out: &mut [u8]) -> Result<()> {
    let out_of_range = |parameter| Error::KdfParameter {
        parameter,
        problem: ParameterProblem::OutOfRange,
    };
    // Values that do not fit into 32 bits are refused. Cutting them would
    // turn a huge value into a small one and give a wrong key.
    let memory =
        u32::try_from(params.memory / 1024).map_err(|_| out_of_range(KdfParameter::Memory))?;
    let iterations =
        u32::try_from(params.iterations).map_err(|_| out_of_range(KdfParameter::Iterations))?;
    let associated_data =
        AssociatedData::new(params.associated_data.as_deref().unwrap_or_default())
            .map_err(|_| out_of_range(KdfParameter::AssociatedData))?;
    let settings = ParamsBuilder::new()
        .m_cost(memory)
        .t_cost(iterations)
        .p_cost(params.parallelism)
        .data(associated_data)
        .build()
        .map_err(|_| out_of_range(KdfParameter::Memory))?;
    let blocks = settings.block_count();
    let algorithm = match params.variant {
        Argon2Variant::D => Algorithm::Argon2d,
        Argon2Variant::Id => Algorithm::Argon2id,
    };
    let version = match params.version {
        Argon2Version::V10 => Version::V0x10,
        Argon2Version::V13 => Version::V0x13,
    };
    // An absent secret key and an empty one mean the same to Argon2.
    let secret_key = params.secret_key.as_deref().unwrap_or_default();
    let argon2 = argon2::Argon2::new_with_secret(secret_key, algorithm, version, settings)
        .map_err(|_| out_of_range(KdfParameter::SecretKey))?;

    let mut memory = Memory::new(blocks)?;
    let pool = thread_pool(params.parallelism)?;
    let result = pool.install(|| {
        let memory = memory.0.as_mut_slice();
        argon2.hash_password_into_with_memory(password, &params.salt, out, memory)
    });
    // The library leaves the derived key and the last blocks on the stacks of
    // the threads, and the system keeps these stacks after the threads end.
    pool.broadcast(|_| stack::overwrite());
    result.map_err(|_| out_of_range(KdfParameter::Salt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::testing::unhex;

    /// RFC 9106, sections 5.1 and 5.3. The vectors of version 1.0 use the
    /// same input and come with the reference implementation of Argon2.
    #[test]
    fn vectors_of_rfc_9106_and_of_the_reference_implementation() {
        let cases = [
            (
                Argon2Variant::D,
                Argon2Version::V13,
                "512b391b6f1162975371d30919734294f868e3be3984f3c1a13a4db9fabe4acb",
            ),
            (
                Argon2Variant::Id,
                Argon2Version::V13,
                "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659",
            ),
            (
                Argon2Variant::D,
                Argon2Version::V10,
                "96a9d4e5a1734092c85e29f410a45914a5dd1f5cbf08b2670da68a0285abf32b",
            ),
            (
                Argon2Variant::Id,
                Argon2Version::V10,
                "b64615f07789b66b645b67ee9ed3b377ae350b6bfcbb0fc95141ea8f322613c0",
            ),
        ];
        for (variant, version, tag) in cases {
            let params = Argon2 {
                variant,
                version,
                salt: vec![2; 16],
                memory: 32 << 10,
                iterations: 3,
                parallelism: 4,
                secret_key: Some(vec![3; 8]),
                associated_data: Some(vec![4; 12]),
            };
            let mut out = [0; 32];
            hash(&params, &[1; 32], &mut out).unwrap();
            assert_eq!(out.to_vec(), unhex(tag), "{variant:?} {version:?}");
        }
    }

    #[test]
    fn threads_never_outnumber_the_cores() {
        assert_eq!(threads_for(1, 8), 1);
        assert_eq!(threads_for(4, 8), 4);
        assert_eq!(threads_for(8, 8), 8);
        assert_eq!(threads_for(1024, 8), 8);
        assert_eq!(threads_for(u32::MAX, 1), 1);
        assert_eq!(threads_for(2, 0), 1);
        assert_eq!(thread_pool(2).unwrap().current_num_threads(), 2);
    }

    #[test]
    fn a_rest_below_one_kib_does_not_count() {
        let mut params = Argon2 {
            variant: Argon2Variant::Id,
            version: Argon2Version::V13,
            salt: vec![2; 32],
            memory: 9 << 10,
            iterations: 1,
            parallelism: 1,
            secret_key: None,
            associated_data: None,
        };
        let key = derive(&params, &SecretKey::zeroed()).unwrap();
        params.memory += 1023;
        params.secret_key = Some(Vec::new());
        params.associated_data = Some(Vec::new());
        let same = derive(&params, &SecretKey::zeroed()).unwrap();
        assert_eq!(key.expose(), same.expose());
    }
}
