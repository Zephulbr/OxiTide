//! Scheduling for the threads that keep the device fed (issue #20).
//!
//! At normal priority a thread on a busy system can be kept off the CPU for
//! longer than the audio queued ahead of it, and the device plays a gap.
//! Players register these threads with the Multimedia Class Scheduler Service
//! (MMCSS), which runs them ahead of ordinary work and still caps their share
//! of the CPU. [`raise`] does that for the calling thread and returns a guard
//! that reverts it when the thread is done. Where MMCSS is unavailable (the
//! service disabled, or its per-process thread limit reached) the thread gets
//! a plain raised priority instead.
//!
//! Linux: nothing yet. Raising priority there needs rtkit or a capability; the
//! ALSA buffer (~150 ms) rides out ordinary delays.

/// What the thread does, which decides how far it is raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioThread {
    /// Hands audio to the device every period (the WASAPI pump): MMCSS
    /// "Pro Audio", else time-critical.
    // Only the Windows backends use it.
    #[cfg_attr(not(windows), allow(dead_code))]
    Device,
    /// Fills the output ring ahead of the device (the playback worker): MMCSS
    /// "Audio", else highest.
    Feeder,
}

/// Keeps the raised scheduling for the life of the guard. Not `Send`: it
/// belongs to the thread that called [`raise`].
pub(crate) struct Raised {
    #[cfg(windows)]
    mmcss: Option<windows::Win32::Foundation::HANDLE>,
}

impl Raised {
    /// Whether MMCSS took the thread (false: the fallback priority, or none).
    #[cfg(all(test, windows))]
    pub(crate) fn by_mmcss(&self) -> bool {
        self.mmcss.is_some()
    }

    #[cfg(all(test, not(windows)))]
    pub(crate) fn by_mmcss(&self) -> bool {
        false
    }
}

/// Raise the calling thread for `thread`'s role. Never fails: a refusal is
/// logged at debug and playback goes on at whatever priority the thread has.
#[cfg(windows)]
pub(crate) fn raise(thread: AudioThread) -> Raised {
    use windows::core::w;
    use windows::Win32::System::Threading::{
        AvSetMmThreadCharacteristicsW, GetCurrentThread, SetThreadPriority,
        THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL,
    };

    let task = match thread {
        AudioThread::Device => w!("Pro Audio"),
        AudioThread::Feeder => w!("Audio"),
    };
    let mut index = 0u32;
    // SAFETY: `task` is a static wide string; `index` outlives the call.
    match unsafe { AvSetMmThreadCharacteristicsW(task, &mut index) } {
        Ok(handle) => Raised {
            mmcss: Some(handle),
        },
        Err(e) => {
            let priority = match thread {
                AudioThread::Device => THREAD_PRIORITY_TIME_CRITICAL,
                AudioThread::Feeder => THREAD_PRIORITY_HIGHEST,
            };
            // SAFETY: the pseudo handle of the calling thread.
            let fallback = unsafe { SetThreadPriority(GetCurrentThread(), priority) };
            tracing::debug!(
                "MMCSS refused the {thread:?} thread ({e}); raised priority instead: {}",
                if fallback.is_ok() { "ok" } else { "refused" }
            );
            Raised { mmcss: None }
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn raise(_thread: AudioThread) -> Raised {
    Raised {}
}

#[cfg(windows)]
impl Drop for Raised {
    fn drop(&mut self) {
        if let Some(handle) = self.mmcss.take() {
            // SAFETY: the handle MMCSS returned to this thread, reverted once.
            let _ = unsafe {
                windows::Win32::System::Threading::AvRevertMmThreadCharacteristics(handle)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both roles raise and revert on a thread of their own, whichever way
    /// the machine allows. On Windows with the scheduler service running,
    /// MMCSS takes them.
    #[test]
    fn raising_and_reverting_a_thread_never_fails() {
        for role in [AudioThread::Device, AudioThread::Feeder] {
            let by_mmcss = std::thread::spawn(move || {
                let raised = raise(role);
                let by_mmcss = raised.by_mmcss();
                drop(raised);
                by_mmcss
            })
            .join()
            .expect("the raise must not panic");
            eprintln!("{role:?}: MMCSS {by_mmcss}");
            #[cfg(not(windows))]
            assert!(!by_mmcss);
        }
    }
}
