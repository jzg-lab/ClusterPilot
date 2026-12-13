//! Read-only capacity of this host. No process list, user names, mounts or environment.
use serde::Serialize;
use std::{env::consts, io, thread};
use sysinfo::System;

#[derive(Serialize)]
pub struct Capacity {
    os: &'static str,
    arch: &'static str,
    cpu_threads: usize,
    memory_total_bytes: u64,
    memory_available_bytes: u64,
    disk_total_bytes: u64,
    disk_available_bytes: u64,
}

pub fn sample() -> io::Result<Capacity> {
    let mut system = System::new();
    system.refresh_memory();
    let root = rustix::fs::statvfs("/")?;
    let bytes = |n: u64| {
        n.checked_mul(root.f_frsize)
            .ok_or_else(|| io::Error::other("invalid volume size"))
    };
    let result = Capacity {
        os: consts::OS,
        arch: consts::ARCH,
        cpu_threads: thread::available_parallelism()?.get(),
        memory_total_bytes: system.total_memory(),
        memory_available_bytes: system.available_memory(),
        disk_total_bytes: bytes(root.f_blocks)?,
        disk_available_bytes: bytes(root.f_bavail)?,
    };
    if result.memory_total_bytes == 0
        || result.disk_total_bytes == 0
        || result.memory_available_bytes > result.memory_total_bytes
        || result.disk_available_bytes > result.disk_total_bytes
    {
        return Err(io::Error::other("capacity unavailable"));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #[test]
    fn samples_only_host_capacity() {
        let sample = super::sample().unwrap();
        assert!(sample.cpu_threads > 0);
        assert!(!sample.os.is_empty() && !sample.arch.is_empty());
        assert_eq!(
            serde_json::to_value(sample)
                .unwrap()
                .as_object()
                .unwrap()
                .len(),
            7
        );
    }
}
