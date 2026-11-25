//! What the app's background threads share: the drop to the lowest OS priority the scan
//! thread (V2-D8) and the analysis job (V2-D28) run at.

/// Lowers the calling thread to the lowest background priority the OS offers. Windows:
/// background mode, which lowers CPU, disk and memory priority of this thread. Linux:
/// nice 19 and the idle I/O class, both set on this thread only (Linux applies per-thread
/// nice and ioprio to a thread id). `thread` names the thread in a warning.
pub fn lower_priority(thread: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        // SAFETY: `GetCurrentThread` is a pseudo-handle valid in the calling thread.
        let result = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        if let Err(error) = result {
            tracing::warn!("the {thread} thread keeps its normal priority: {error}");
        }
    }
    #[cfg(target_os = "linux")]
    {
        const IOPRIO_WHO_PROCESS: libc::c_long = 1;
        const IOPRIO_CLASS_IDLE: libc::c_long = 3;
        const IOPRIO_CLASS_SHIFT: libc::c_long = 13;
        // SAFETY: `gettid` takes no arguments and cannot fail.
        let tid = unsafe { libc::syscall(libc::SYS_gettid) };
        // SAFETY: plain syscalls and libc calls with integer arguments; the
        // thread id names this thread only.
        unsafe {
            if libc::setpriority(libc::PRIO_PROCESS, tid as libc::id_t, 19) != 0 {
                tracing::warn!(
                    "the {thread} thread keeps its CPU priority: {}",
                    std::io::Error::last_os_error()
                );
            }
            let ioprio = IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT;
            if libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, tid, ioprio) != 0 {
                tracing::warn!(
                    "the {thread} thread keeps its disk priority: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = thread;
}
