//! Probe 2 runs for about 15 minutes (hours with `--long`), mostly waiting:
//! ask Windows not to put the PC to sleep while it
//! does. This only stops idle sleep; closing a laptop lid or choosing Sleep
//! still sleeps the PC, so the tester is told to turn sleep off as well.

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

/// Keeps the system awake until the process exits. Call from the thread that
/// lives for the whole run (the main thread). Returns whether Windows agreed.
pub fn keep_awake() -> bool {
    #[cfg(windows)]
    {
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        // SAFETY: a plain Win32 call with flag arguments; no pointers.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) != 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}
