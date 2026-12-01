//! The CPU and I/O priority of the app's own threads as the OS reports them, for the S16
//! perf runs (M6 T47): whether the thread that reads a file for the analysis (the
//! read-ahead's, started by `oxitide_audio`'s decoder) competes with playback's at the
//! disk. It only reads; nothing here changes a priority.
//!
//! The numbers are the OS's own, so their meaning differs:
//!
//! - **Windows**: `cpu` is `GetThreadPriority` (0 normal; a thread in background mode
//!   reads −4); `io` is the thread's I/O priority hint
//!   (`NtQueryInformationThread(ThreadIoPriority)`): 0 very low, 1 low, 2 normal, 3
//!   high, 4 critical.
//! - **Linux**: `cpu` is the nice value; `io` is the I/O scheduling class
//!   (`ioprio_get`): 0 none set (follows nice), 1 real time, 2 best effort, 3 idle.
//!   Thread names are the kernel's, cut to 15 bytes.

/// One thread at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThreadPriority {
    pub tid: u32,
    pub name: String,
    /// `None` when the OS would not say.
    pub cpu: Option<i32>,
    pub io: Option<u32>,
}

/// The threads whose names start with `oxitide-`.
const PREFIX: &str = "oxitide-";

/// This process's named threads. A thread that ends while it is read is left out.
#[cfg(windows)]
pub fn app_threads() -> Vec<ThreadPriority> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };

    let process = std::process::id();
    // SAFETY: a snapshot of the system's threads; the handle is closed below.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return Vec::new();
    };
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    // SAFETY: `snapshot` is open and `entry` has its size set.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == process {
            out.extend(read_thread(entry.th32ThreadID));
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: the snapshot is closed once.
    let _ = unsafe { CloseHandle(snapshot) };
    out
}

#[cfg(windows)]
fn read_thread(tid: u32) -> Option<ThreadPriority> {
    use windows::Wdk::System::Threading::{NtQueryInformationThread, ThreadIoPriority};
    use windows::Win32::Foundation::{CloseHandle, LocalFree, HLOCAL};
    use windows::Win32::System::Threading::{
        GetThreadDescription, GetThreadPriority, OpenThread, THREAD_QUERY_INFORMATION,
    };

    /// What `GetThreadPriority` answers when it fails.
    const PRIORITY_ERROR: i32 = i32::MAX;

    // SAFETY: opening a thread of this process for queries; closed below.
    let handle = unsafe { OpenThread(THREAD_QUERY_INFORMATION, false, tid) }.ok()?;
    // SAFETY: `handle` is open; the description is a LocalAlloc'd string freed here.
    let name = unsafe { GetThreadDescription(handle) }
        .ok()
        .and_then(|text| {
            // SAFETY: a NUL-terminated string the call just returned.
            let name = unsafe { text.to_string() }.ok();
            // SAFETY: freed once, after the last read.
            let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
            name
        })
        .filter(|name| name.starts_with(PREFIX));
    let found = name.map(|name| {
        // SAFETY: `handle` is open with query access.
        let cpu = unsafe { GetThreadPriority(handle) };
        let mut io = 0u32;
        let mut returned = 0u32;
        // SAFETY: `io` is writable for the 4 bytes the class returns.
        let status = unsafe {
            NtQueryInformationThread(
                handle,
                ThreadIoPriority,
                std::ptr::from_mut(&mut io).cast(),
                std::mem::size_of::<u32>() as u32,
                &mut returned,
            )
        };
        ThreadPriority {
            tid,
            name,
            cpu: (cpu != PRIORITY_ERROR).then_some(cpu),
            io: status.is_ok().then_some(io),
        }
    });
    // SAFETY: the handle is closed once.
    let _ = unsafe { CloseHandle(handle) };
    found
}

/// This process's named threads. A thread that ends while it is read is left out.
#[cfg(target_os = "linux")]
pub fn app_threads() -> Vec<ThreadPriority> {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    // The kernel cuts a name to 15 bytes; the prefix is shorter.
    tasks
        .flatten()
        .filter_map(|task| {
            let tid: u32 = task.file_name().to_str()?.parse().ok()?;
            let name = std::fs::read_to_string(task.path().join("comm")).ok()?;
            let name = name.trim_end_matches('\n').to_owned();
            if !name.starts_with(PREFIX) {
                return None;
            }
            let stat = std::fs::read_to_string(task.path().join("stat")).ok()?;
            Some(ThreadPriority {
                tid,
                name,
                cpu: nice_from_stat(&stat),
                io: io_class(tid),
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn io_class(tid: u32) -> Option<u32> {
    const IOPRIO_WHO_PROCESS: libc::c_long = 1;
    const IOPRIO_CLASS_SHIFT: libc::c_long = 13;
    // SAFETY: a plain syscall with integer arguments; the thread id names one thread.
    let value = unsafe {
        libc::syscall(
            libc::SYS_ioprio_get,
            IOPRIO_WHO_PROCESS,
            tid as libc::c_long,
        )
    };
    (value >= 0).then_some((value >> IOPRIO_CLASS_SHIFT) as u32)
}

/// The nice value, field 19 of a `/proc/<pid>/task/<tid>/stat` body.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn nice_from_stat(stat: &str) -> Option<i32> {
    // `comm` (field 2) may hold spaces and parentheses: count from its end.
    let after_comm = stat.get(stat.rfind(')')? + 1..)?;
    after_comm.split_whitespace().nth(16)?.parse().ok()
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn app_threads() -> Vec<ThreadPriority> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nice_value_is_read_past_a_name_with_spaces() {
        let stat = "12 (oxitide-x (y)) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 39 19 1 0 99";
        assert_eq!(nice_from_stat(stat), Some(19));
        assert_eq!(nice_from_stat("12 (x) S 1"), None);
    }

    /// The threads the measurement tells apart, read from the OS: one left alone (as
    /// playback's read-ahead is), one in background mode (the analysis job's own) and
    /// one started by that one (as the analysis's read-ahead is). Windows does not pass
    /// background mode on to a new thread; Linux passes on nice and the I/O class.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_background_thread_reads_lower_than_a_normal_one() {
        use std::sync::mpsc;

        /// A named thread that waits until its sender is dropped.
        fn waiting(
            name: &str,
            ready: mpsc::Sender<()>,
        ) -> (std::thread::JoinHandle<()>, mpsc::Sender<()>) {
            let (done, wait) = mpsc::channel::<()>();
            let thread = std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    ready.send(()).unwrap();
                    let _ = wait.recv();
                })
                .unwrap();
            (thread, done)
        }

        let (ready_tx, ready_rx) = mpsc::channel();
        let (normal, normal_done) = waiting("oxitide-t-plain", ready_tx.clone());
        let (low_done, low_wait) = mpsc::channel::<()>();
        let low = std::thread::Builder::new()
            .name("oxitide-t-low".into())
            .spawn(move || {
                crate::background::lower_priority("test");
                let (child, child_done) = waiting("oxitide-t-child", ready_tx.clone());
                ready_tx.send(()).unwrap();
                let _ = low_wait.recv();
                drop(child_done);
                child.join().unwrap();
            })
            .unwrap();
        for _ in 0..3 {
            ready_rx.recv().unwrap();
        }

        let threads = app_threads();
        let find = |name: &str| {
            threads
                .iter()
                .find(|thread| thread.name == name)
                .unwrap_or_else(|| panic!("{name} in {threads:?}"))
                .clone()
        };
        let (plain, lowered) = (find("oxitide-t-plain"), find("oxitide-t-low"));
        let child = find("oxitide-t-child");
        drop(normal_done);
        drop(low_done);
        normal.join().unwrap();
        low.join().unwrap();

        println!("normal: {plain:?}\nbackground: {lowered:?}\nits child: {child:?}");
        #[cfg(windows)]
        {
            // A thread left alone takes the process's I/O priority: normal (2) on a
            // desktop, but a process can start lower (GitHub's Windows runner starts its
            // jobs at low, 1). Background mode is very low (0) whatever the process's.
            let process_io = process_io_priority();
            println!("the process's I/O priority: {process_io:?}");
            assert!(
                matches!(process_io, Some(1..=2)),
                "low or normal: {process_io:?}"
            );
            assert_eq!(plain.cpu, Some(0), "{plain:?}");
            assert_eq!(
                plain.io, process_io,
                "the process's I/O priority: {plain:?}"
            );
            assert_eq!(
                lowered.io,
                Some(0),
                "very low in background mode: {lowered:?}"
            );
            assert_eq!((child.cpu, child.io), (Some(0), process_io), "{child:?}");
        }
        #[cfg(target_os = "linux")]
        {
            assert_eq!(lowered.cpu, Some(19), "{lowered:?}");
            assert_eq!(lowered.io, Some(3), "idle class: {lowered:?}");
            assert_ne!(plain.io, Some(3), "{plain:?}");
            assert_eq!((child.cpu, child.io), (Some(19), Some(3)), "{child:?}");
        }
    }

    /// This process's I/O priority hint (`NtQueryInformationProcess(ProcessIoPriority)`),
    /// on the same scale as a thread's.
    #[cfg(windows)]
    fn process_io_priority() -> Option<u32> {
        use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessIoPriority};
        use windows::Win32::System::Threading::GetCurrentProcess;

        let mut io = 0u32;
        let mut returned = 0u32;
        // SAFETY: the current process's pseudo handle; `io` is writable for the 4 bytes
        // the class returns.
        let status = unsafe {
            NtQueryInformationProcess(
                GetCurrentProcess(),
                ProcessIoPriority,
                std::ptr::from_mut(&mut io).cast(),
                std::mem::size_of::<u32>() as u32,
                &mut returned,
            )
        };
        status.is_ok().then_some(io)
    }
}
