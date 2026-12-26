//! A single-instance lock, and a child copy of this executable that dies with its parent.

use std::io::{PipeReader, PipeWriter};
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, HANDLE_FLAG_INHERIT,
    SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateMutexW, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessTimes, IDLE_PRIORITY_CLASS,
    INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadDescription, OpenThread, SetProcessShutdownParameters,
    SetThreadDescription, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_LOWEST,
    THREAD_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};
use windows::Win32::UI::WindowsAndMessaging::{
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT,
};
use windows::core::{HSTRING, PWSTR};

use crate::error::Context;
use crate::handle::OwnedHandle;
use crate::{Error, Result};

/// Held by one process in the session at a time; released when dropped or when the process
/// ends.
#[derive(Debug)]
pub struct SingleInstance(#[expect(dead_code, reason = "held for its lifetime only")] OwnedHandle);

impl SingleInstance {
    /// Takes the lock `name` in this session's namespace. `None` if another process holds it.
    pub fn acquire(name: &str) -> Result<Option<Self>> {
        let name = HSTRING::from(format!("Local\\{name}"));
        // SAFETY: default security, not initially owned (ownership is not what is checked);
        // the name outlives the call.
        let handle =
            unsafe { CreateMutexW(None, false, &name) }.context("create the instance lock")?;
        // SAFETY: reads this thread's last error, set by CreateMutexW just above.
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        // SAFETY: CreateMutexW returned a new handle that nothing else closes.
        let handle = unsafe { OwnedHandle::new(handle) };
        Ok((!existed).then_some(Self(handle)))
    }
}

/// A job object whose processes are killed when the last handle to it closes, which happens
/// when the process that made it ends in any way.
#[derive(Debug)]
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> Result<Self> {
        // SAFETY: an unnamed job with default security.
        let handle = unsafe { CreateJobObjectW(None, None) }.context("create the job")?;
        // SAFETY: a new handle that nothing else closes.
        let job = Self(unsafe { OwnedHandle::new(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // Programs the child starts (apps launched from the dock) must not die with it: silent
        // breakaway leaves them out of the job.
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        // SAFETY: `limits` is the structure this information class expects, with its size.
        unsafe {
            SetInformationJobObject(
                job.0.raw(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .context("set the job's limits")?;
        Ok(job)
    }
}

/// A running copy of this executable inside a [`Job`].
#[derive(Debug)]
pub struct Child {
    process: OwnedHandle,
    id: u32,
}

impl Child {
    /// Starts this executable with `args`, inside `job` before it runs any code.
    ///
    /// Arguments are fixed tokens chosen by the caller; anything that would need quoting is
    /// refused rather than quoted.
    pub fn spawn_self(job: &Job, args: &[&str]) -> Result<Self> {
        Self::spawn(job, args, None, PROCESS_CREATION_FLAGS::default())
    }

    /// As [`spawn_self`](Self::spawn_self), with the child's standard input and output given
    /// to the caller. A `quiet` child gets only the processor time nothing else wants.
    pub fn spawn_self_piped(
        job: &Job,
        args: &[&str],
        quiet: bool,
    ) -> Result<(Self, PipeWriter, PipeReader)> {
        let failed = |_| Error::last("make the child's pipes");
        let (input, to_child) = std::io::pipe().map_err(failed)?;
        let (from_child, output) = std::io::pipe().map_err(failed)?;
        let ends = [&input as &dyn AsRawHandle, &output].map(|end| HANDLE(end.as_raw_handle()));
        for end in ends {
            // SAFETY: a live handle of this process. Only a child that names it in its list of
            // handles gets it.
            unsafe { SetHandleInformation(end, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
                .context("share the child's pipes")?;
        }
        let priority = if quiet {
            IDLE_PRIORITY_CLASS
        } else {
            PROCESS_CREATION_FLAGS::default()
        };
        let child = Self::spawn(job, args, Some(&ends), priority)?;
        // This process's copies of the child's ends close here, so each side sees the other go.
        Ok((child, to_child, from_child))
    }

    fn spawn(
        job: &Job,
        args: &[&str],
        pipes: Option<&[HANDLE; 2]>,
        flags: PROCESS_CREATION_FLAGS,
    ) -> Result<Self> {
        let invalid = |a: &&str| a.is_empty() || a.chars().any(|c| c.is_whitespace() || c == '"');
        if args.iter().any(invalid) {
            return Err(Error::from_code(
                "start the child",
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        let exe = this_executable()?;
        // File names cannot contain quotes, so quoting the path is enough.
        let mut command: Vec<u16> = "\"".encode_utf16().collect();
        command.extend(exe.as_os_str().encode_wide());
        command.push(u16::from(b'"'));
        for arg in args {
            command.push(u16::from(b' '));
            command.extend(arg.encode_utf16());
        }
        command.push(0);

        let mut startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut flags = flags | CREATE_SUSPENDED;
        let inherited = pipes.map(HandleList::new).transpose()?;
        if let (Some(list), Some(&[input, output])) = (&inherited, pipes) {
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = input;
            startup.StartupInfo.hStdOutput = output;
            startup.lpAttributeList = list.raw();
            flags |= EXTENDED_STARTUPINFO_PRESENT;
        }
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: the command line is a writable null-terminated buffer, as CreateProcessW
        // requires; `startup`, of the size it states, and `info` are valid. Handles are
        // inherited only with a list of them, which lives until the end of this function.
        unsafe {
            CreateProcessW(
                None,
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                inherited.is_some(),
                flags,
                None,
                None,
                &startup.StartupInfo,
                &mut info,
            )
        }
        .context("start the child")?;
        // SAFETY: the handle is new and owned here.
        let process = unsafe { OwnedHandle::new(info.hProcess) };
        // SAFETY: as above.
        let thread = unsafe { OwnedHandle::new(info.hThread) };

        // SAFETY: both handles are valid; the process has not run yet.
        if let Err(error) = unsafe { AssignProcessToJobObject(job.0.raw(), process.raw()) } {
            // A child outside the job would outlive us; do not let it start.
            // SAFETY: the process handle is valid and has terminate access.
            let _ = unsafe { TerminateProcess(process.raw(), 1) };
            return Err(Error::new("put the child in its job", &error));
        }
        // SAFETY: the thread handle is the child's suspended main thread.
        if unsafe { ResumeThread(thread.raw()) } == u32::MAX {
            let error = Error::last("resume the child");
            // SAFETY: as above.
            let _ = unsafe { TerminateProcess(process.raw(), 1) };
            return Err(error);
        }
        Ok(Self {
            process,
            id: info.dwProcessId,
        })
    }

    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The exit code once the child has ended; `None` while it runs.
    #[must_use]
    pub fn exit_code(&self) -> Option<u32> {
        const STILL_ACTIVE: u32 = 259;
        let mut code = 0;
        // SAFETY: the handle is valid and `code` is a valid out pointer.
        unsafe { GetExitCodeProcess(self.process.raw(), &mut code) }.ok()?;
        // A process that really exits with 259 is reported as running until the wait says
        // otherwise; callers wait on the handle first.
        (code != STILL_ACTIVE).then_some(code)
    }

    /// Ends the child at once.
    pub fn kill(&self) {
        // SAFETY: the handle has terminate access; a child that has ended makes it fail.
        let _ = unsafe { TerminateProcess(self.process.raw(), 1) };
    }
}

/// The path of the running program.
pub fn this_executable() -> Result<PathBuf> {
    std::env::current_exe().map_err(|_| Error::last("find this executable"))
}

/// The only handles a new process inherits, whatever else is inheritable at that moment.
struct HandleList<'a> {
    /// Memory for the list, in units that align it.
    memory: Vec<usize>,
    handles: PhantomData<&'a [HANDLE; 2]>,
}

impl<'a> HandleList<'a> {
    fn new(handles: &'a [HANDLE; 2]) -> Result<Self> {
        let mut size = 0;
        // SAFETY: without a buffer the call only reports the size, as an error.
        let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
        let mut memory = vec![0usize; size.div_ceil(size_of::<usize>())];
        let raw = LPPROC_THREAD_ATTRIBUTE_LIST(memory.as_mut_ptr().cast());
        // SAFETY: the buffer has the size asked for.
        unsafe { InitializeProcThreadAttributeList(Some(raw), 1, None, &mut size) }
            .context("list the child's handles")?;
        let list = Self {
            memory,
            handles: PhantomData,
        };
        // SAFETY: an initialized list with room for one attribute; the handles outlive it.
        unsafe {
            UpdateProcThreadAttribute(
                raw,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr().cast()),
                size_of_val(handles),
                None,
                None,
            )
        }
        .context("list the child's handles")?;
        Ok(list)
    }

    fn raw(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.memory.as_ptr().cast_mut().cast())
    }
}

impl Drop for HandleList<'_> {
    fn drop(&mut self) {
        // SAFETY: initialized in `new` and deleted once; its memory is freed after.
        unsafe { DeleteProcThreadAttributeList(self.raw()) };
    }
}

/// What ended a [`wait`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// The child at this index ended.
    ChildExited(usize),
    /// A message arrived for this thread.
    Message,
    TimedOut,
}

/// Sleeps until one of `children` ends, a message arrives for this thread, or `timeout` passes.
pub fn wait(children: &[&Child], timeout: Option<Duration>) -> Wake {
    let handles: Vec<_> = children.iter().map(|c| c.process.raw()).collect();
    let millis = timeout.map_or(INFINITE, |t| {
        u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1)
    });
    // SAFETY: the handles are valid for the call; INPUTAVAILABLE also returns for messages
    // already queued but not yet seen.
    let result = unsafe {
        MsgWaitForMultipleObjectsEx(Some(&handles), millis, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
    };
    let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    if result == WAIT_TIMEOUT {
        Wake::TimedOut
    } else if index < handles.len() {
        Wake::ChildExited(index)
    } else {
        // The message slot, and also a failed wait: both send the caller back to pumping, which
        // keeps it responsive either way.
        Wake::Message
    }
}

/// Facts about a running process, for measuring it from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// When the system created the process.
    pub created: SystemTime,
    /// The part of the working set no other process shares: what Task Manager shows as
    /// "Memory".
    pub private_working_set: u64,
    /// Memory committed for the process alone, resident or paged out.
    pub private_commit: u64,
    /// Kernel and user time used so far, as the scheduler samples it: in steps of the clock
    /// tick (15.6 ms by default), so one short wakeup can show as a whole tick.
    pub cpu: Duration,
    /// Processor cycles the process's threads used so far: exact, so zero growth means no
    /// thread ran.
    pub cycles: u64,
}

/// The creation time, memory and CPU time of process `pid`.
pub fn stats(pid: u32) -> Result<Stats> {
    // SAFETY: opens a query handle that is owned and closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .context("open the process")?;
    // SAFETY: a new handle that nothing else closes.
    let process = unsafe { OwnedHandle::new(handle) };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: `counters` is a writable PROCESS_MEMORY_COUNTERS_EX2 whose size is passed as
    // `cb`, which is how the API tells the extended layout from the basic one.
    unsafe {
        GetProcessMemoryInfo(
            process.raw(),
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    }
    .context("read the process's memory")?;
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: the four out pointers are distinct, writable FILETIMEs.
    unsafe {
        GetProcessTimes(
            process.raw(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .context("read the process's CPU time")?;
    let mut cycles = 0;
    // SAFETY: `cycles` is a valid out pointer.
    unsafe { QueryProcessCycleTime(process.raw(), &mut cycles) }
        .context("read the process's cycle count")?;
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // FILETIME counts 100 ns ticks since 1601-01-01; the Unix epoch is this many ticks later.
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    let since_epoch = Duration::from_nanos(
        ticks(created)
            .saturating_sub(UNIX_EPOCH_TICKS)
            .saturating_mul(100),
    );
    Ok(Stats {
        created: SystemTime::UNIX_EPOCH + since_epoch,
        private_working_set: counters.PrivateWorkingSetSize as u64,
        private_commit: counters.PrivateUsage as u64,
        cycles,
        cpu: Duration::from_nanos((ticks(kernel) + ticks(user)).saturating_mul(100)),
    })
}

/// The ids of the running processes whose parent is `pid`.
pub fn children(pid: u32) -> Result<Vec<u32>> {
    // SAFETY: a snapshot of all processes; the handle is owned and closed below.
    let handle =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.context("list processes")?;
    // SAFETY: a new handle that nothing else closes.
    let snapshot = unsafe { OwnedHandle::new(handle) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: `entry` has its size set and is a valid out pointer for both calls.
    let mut more = unsafe { Process32FirstW(snapshot.raw(), &mut entry) }.is_ok();
    while more {
        if entry.th32ParentProcessID == pid {
            found.push(entry.th32ProcessID);
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.raw(), &mut entry) }.is_ok();
    }
    Ok(found)
}

/// Names the calling thread, as debuggers, dumps and the budget's per-thread measurement show
/// it. Threads made with `std::thread::Builder::name` are named already.
pub fn name_this_thread(name: &str) {
    // SAFETY: no arguments; the pseudo handle needs no closing.
    let this = unsafe { GetCurrentThread() };
    // SAFETY: a valid thread handle and a string that outlives the call. A name is only a
    // label, so a failure changes nothing that matters.
    let _ = unsafe { SetThreadDescription(this, &HSTRING::from(name)) };
}

/// Has Windows end this process after the ones it started, when the session ends. Processes
/// are told of the end from the highest shutdown level to the lowest, and may be ended as soon
/// as they have answered.
pub fn end_after_children() -> Result<()> {
    /// One below the level a process starts with.
    const LEVEL: u32 = 0x27F;
    // SAFETY: a plain call about this process.
    unsafe { SetProcessShutdownParameters(LEVEL, 0) }.context("set the shutdown order")
}

/// Lets every other thread that wants the processor go before the calling one.
pub fn lower_this_thread() {
    // SAFETY: no arguments; the pseudo handle needs no closing.
    let this = unsafe { GetCurrentThread() };
    // SAFETY: a valid thread handle. A failure leaves the usual priority, which is no fault.
    let _ = unsafe { SetThreadPriority(this, THREAD_PRIORITY_LOWEST) };
}

/// From now on this thread gets the processor and the disk only when nothing else wants them.
/// Of the thread and not of the process, whose memory Windows would then cut to some megabytes.
pub fn work_in_background() {
    // SAFETY: no arguments; the pseudo handle needs no closing.
    let this = unsafe { GetCurrentThread() };
    // SAFETY: a valid thread handle. A failure leaves the usual priority, which is no fault.
    let _ = unsafe { SetThreadPriority(this, THREAD_MODE_BACKGROUND_BEGIN) };
}

/// One thread of a process, measured from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadStats {
    pub id: u32,
    /// The thread's description; empty for threads nobody named, which in this app's process
    /// means threads Windows started (the thread pool, COM).
    pub name: String,
    /// Processor cycles the thread used so far.
    pub cycles: u64,
}

/// The threads of process `pid`.
pub fn threads(pid: u32) -> Result<Vec<ThreadStats>> {
    // SAFETY: a snapshot of all threads; the handle is owned and closed below.
    let handle =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }.context("list threads")?;
    // SAFETY: a new handle that nothing else closes.
    let snapshot = unsafe { OwnedHandle::new(handle) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: `entry` has its size set and is a valid out pointer for both calls.
    let mut more = unsafe { Thread32First(snapshot.raw(), &mut entry) }.is_ok();
    while more {
        // A thread that ends between the snapshot and the query is left out.
        if entry.th32OwnerProcessID == pid
            && let Some(stats) = thread_stats(entry.th32ThreadID)
        {
            found.push(stats);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.raw(), &mut entry) }.is_ok();
    }
    Ok(found)
}

fn thread_stats(id: u32) -> Option<ThreadStats> {
    // SAFETY: opens a query handle that is owned and closed below.
    let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }.ok()?;
    // SAFETY: a new handle that nothing else closes.
    let thread = unsafe { OwnedHandle::new(handle) };
    let mut cycles = 0;
    // SAFETY: `cycles` is a valid out pointer.
    unsafe { QueryThreadCycleTime(thread.raw(), &mut cycles) }.ok()?;
    // SAFETY: the returned string is allocated by the call and freed below.
    let name = match unsafe { GetThreadDescription(thread.raw()) } {
        Ok(text) => {
            // SAFETY: the call returned a valid NUL-terminated string.
            let name = unsafe { text.to_string() }.unwrap_or_default();
            // SAFETY: the string was allocated with LocalAlloc, as GetThreadDescription says.
            let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
            name
        }
        Err(_) => String::new(),
    };
    Some(ThreadStats { id, name, cycles })
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn a_piped_child_is_heard_until_it_ends() {
        let job = Job::new().unwrap();
        // This executable is the test runner, which lists its tests on its output.
        let (_child, _input, mut output) =
            Child::spawn_self_piped(&job, &["--list"], true).unwrap();
        let mut said = String::new();
        output.read_to_string(&mut said).unwrap();
        assert!(said.contains("a_piped_child_is_heard_until_it_ends"));
    }
}
