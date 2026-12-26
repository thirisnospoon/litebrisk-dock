//! How busy the PC is, and with which programs.

use std::time::{Duration, Instant};

use domain::load::Used;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::apps::Process;
use crate::error::Context;
use crate::{Error, Result, process};

/// The most processes looked at.
const MAX_PROCESSES: usize = 4096;
/// `HardwareInterface`, the first bit of an interface's flags: an adapter, not a filter or a
/// tunnel over one, whose traffic would count twice.
const HARDWARE: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    /// Of all processors together, from 0 to 1.
    pub cpu: f32,
    /// In bytes.
    pub memory_used: u64,
    pub memory: u64,
    /// In bytes a second.
    pub received: u64,
    pub sent: u64,
}

/// The counters at one moment. The load is what they grew by until the next.
#[derive(Debug, Clone, Copy)]
pub struct Counters {
    at: Instant,
    idle: u64,
    all: u64,
    received: u64,
    sent: u64,
}

impl Counters {
    pub fn read() -> Result<Self> {
        let (mut idle, mut kernel, mut user) = <(FILETIME, FILETIME, FILETIME)>::default();
        // SAFETY: three distinct, writable FILETIMEs.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }
            .context("read how busy the processors are")?;
        let (received, sent) = traffic()?;
        Ok(Self {
            at: Instant::now(),
            idle: ticks(idle),
            // The time in the kernel includes the idle time.
            all: ticks(kernel) + ticks(user),
            received,
            sent,
        })
    }

    /// The load from `before` until this moment.
    pub fn since(&self, before: &Self) -> Result<Load> {
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: a writable structure with its size set.
        unsafe { GlobalMemoryStatusEx(&mut memory) }.context("read the memory in use")?;
        let all = self.all.saturating_sub(before.all);
        let idle = self.idle.saturating_sub(before.idle);
        let seconds = self.at.saturating_duration_since(before.at).as_secs_f64();
        // An adapter that has gone takes its count along.
        let rate =
            |now: u64, before: u64| (now.saturating_sub(before) as f64 / seconds.max(0.001)) as u64;
        Ok(Load {
            cpu: if all == 0 {
                0.0
            } else {
                (1.0 - idle as f32 / all as f32).clamp(0.0, 1.0)
            },
            memory_used: memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys),
            memory: memory.ullTotalPhys,
            received: rate(self.received, before.received),
            sent: rate(self.sent, before.sent),
        })
    }
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The bytes received and sent by all network adapters so far.
fn traffic() -> Result<(u64, u64)> {
    struct Table(*mut MIB_IF_TABLE2);
    impl Drop for Table {
        fn drop(&mut self) {
            // SAFETY: the table `GetIfTable2` allocated, freed once.
            unsafe { FreeMibTable(self.0.cast()) };
        }
    }

    const READ: &str = "read the network's traffic";
    let mut table = std::ptr::null_mut();
    // SAFETY: a valid out pointer; on success it is a table to free.
    let result = unsafe { GetIfTable2(&mut table) };
    if result.is_err() {
        return Err(Error::from_code(READ, result.to_hresult()));
    }
    let table = Table(table);
    // SAFETY: the table was filled and lives until it is dropped.
    let count = unsafe { (*table.0).NumEntries } as usize;
    // SAFETY: as above; only the address is taken.
    let first = unsafe { &raw const (*table.0).Table }.cast();
    // SAFETY: the table holds so many rows from there on.
    let rows: &[windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2] =
        unsafe { std::slice::from_raw_parts(first, count) };
    Ok(rows
        .iter()
        .filter(|row| row.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0)
        .fold((0, 0), |(received, sent), row| {
            (received + row.InOctets, sent + row.OutOctets)
        }))
}

/// What each process the user may look at has used so far, by the path of its program.
pub fn processes() -> Result<Vec<Used<String>>> {
    let mut ids = vec![0u32; MAX_PROCESSES];
    let mut bytes = 0;
    // SAFETY: the buffer is writable for the size given; `bytes` receives how much was filled.
    unsafe {
        EnumProcesses(
            ids.as_mut_ptr(),
            size_of_val(ids.as_slice()) as u32,
            &mut bytes,
        )
    }
    .context("list processes")?;
    ids.truncate(bytes as usize / size_of::<u32>());
    Ok(ids
        .into_iter()
        .filter(|&id| id != 0)
        .filter_map(|id| {
            let program = Process::open(id)?.image_path()?;
            let stats = process::stats(id).ok()?;
            Some(Used {
                process: id,
                program,
                cpu: stats.cpu,
                memory: stats.private_working_set,
            })
        })
        .collect())
}

#[must_use]
pub fn processors() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

/// How long between two looks tells something.
pub const APART: Duration = Duration::from_millis(400);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_is_within_what_the_pc_has() {
        let before = Counters::read().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let load = Counters::read().unwrap().since(&before).unwrap();
        assert!((0.0..=1.0).contains(&load.cpu));
        assert!(load.memory_used > 0 && load.memory_used <= load.memory);
    }

    #[test]
    fn this_process_is_among_them() {
        let id = std::process::id();
        let processes = processes().unwrap();
        let this = processes.iter().find(|used| used.process == id).unwrap();
        let path = std::env::current_exe().unwrap();
        assert_eq!(
            this.program.to_lowercase(),
            path.to_string_lossy().to_lowercase()
        );
        assert!(this.memory > 0);
    }
}
