//! A seekable read-ahead over a local file (V2-D35).
//!
//! A background thread keeps up to `READ_AHEAD` bytes between the file and the
//! decoder. A slow drive starves that window, not the decoder: the decoder
//! waits on the window, and the engine reports `buffering` while it waits
//! (`ReadAheadControl::is_starved`). A seek inside the window moves the read
//! position; any other seek flushes the window and repositions the file.
//!
//! The thread owns the file and never holds the state lock across a read, so
//! a drop never waits on the disk: cancelling only sets a flag and wakes the
//! waiters. The thread exits after its current read returns and closes the
//! file then. Nothing joins it.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use symphonia::core::io::MediaSource;

/// Bytes the reader thread keeps ahead of the decoder (V2-D35).
pub const READ_AHEAD: u64 = 4 * 1024 * 1024;
/// Bytes asked of the file per read.
const CHUNK: usize = 64 * 1024;
/// Consumed bytes are released once this many sit behind the read position.
const RELEASE_AFTER: usize = 1024 * 1024;

/// What the reader thread reads: a file, or a stand-in in tests.
pub trait ReadSeek: Read + Seek + Send {}

impl<T: Read + Seek + Send> ReadSeek for T {}

pub type Source = Box<dyn ReadSeek>;

struct State {
    /// Bytes read from the source; `buf[0]` is at file offset `base`.
    buf: Vec<u8>,
    base: u64,
    /// The decoder's read position, absolute; never below `base`.
    pos: u64,
    /// The length the file had when it was opened.
    len: u64,
    /// The thread reached the end: `len`, or an earlier end (truncated).
    eof: bool,
    /// The end came before `len`: the file was cut short while being read.
    truncated: bool,
    /// A read failed. Served after the bytes before it; no retry.
    failure: Option<(io::ErrorKind, String)>,
    /// Bumped by every reposition, so a read that raced it is dropped.
    epoch: u64,
    cancelled: bool,
}

struct Shared {
    state: Mutex<State>,
    /// The reader thread waits here for room, a reposition or a cancel.
    room: Condvar,
    /// The decoder waits here for bytes, the end, a failure or a cancel.
    data: Condvar,
    /// The decoder is waiting for the thread to bring bytes in.
    starved: AtomicBool,
    /// The reader thread has returned.
    exited: AtomicBool,
}

/// Marks the thread as exited however it returns, panics included.
struct ExitMark<'a>(&'a Shared);

impl Drop for ExitMark<'_> {
    fn drop(&mut self) {
        self.0.exited.store(true, Ordering::SeqCst);
    }
}

/// The decoder's side: a seekable `MediaSource` over the read-ahead window.
pub struct ReadAhead {
    shared: Arc<Shared>,
    len: u64,
}

/// The engine's side of a read-ahead: whether the decoder is starved, whether
/// the file was truncated, and how to stop the reader thread.
#[derive(Clone)]
pub struct ReadAheadControl {
    shared: Arc<Shared>,
}

impl ReadAhead {
    /// Start the reader thread over `source`, which is `len` bytes long.
    pub fn spawn(source: Source, len: u64) -> io::Result<(ReadAhead, ReadAheadControl)> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                buf: Vec::new(),
                base: 0,
                pos: 0,
                len,
                eof: false,
                truncated: false,
                failure: None,
                epoch: 0,
                cancelled: false,
            }),
            room: Condvar::new(),
            data: Condvar::new(),
            starved: AtomicBool::new(false),
            exited: AtomicBool::new(false),
        });
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("oxitide-readahead".into())
            .spawn(move || run(thread_shared, source))?;
        Ok((
            ReadAhead {
                shared: shared.clone(),
                len,
            },
            ReadAheadControl { shared },
        ))
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        cancel(&self.shared);
    }
}

impl ReadAheadControl {
    /// The decoder is waiting for bytes the reader thread has not read yet.
    pub fn is_starved(&self) -> bool {
        self.shared.starved.load(Ordering::SeqCst)
    }

    /// The file ended before the length it had when it was opened.
    pub fn truncated(&self) -> bool {
        self.shared.state.lock().unwrap().truncated
    }

    /// Stop the reader thread once its current read returns, and fail any
    /// read still waiting on it. Never blocks on the disk.
    pub fn cancel(&self) {
        cancel(&self.shared);
    }

    /// The reader thread has returned (it closes the file on the way out).
    #[cfg(test)]
    pub fn has_exited(&self) -> bool {
        self.shared.exited.load(Ordering::SeqCst)
    }
}

fn cancel(shared: &Shared) {
    shared.state.lock().unwrap().cancelled = true;
    shared.room.notify_all();
    shared.data.notify_all();
}

fn run(shared: Arc<Shared>, mut source: Source) {
    let _exit = ExitMark(&shared);
    let mut chunk = vec![0u8; CHUNK];
    // Where the source's own cursor is. Unknown after a failed seek or read.
    let mut cursor = 0u64;
    loop {
        let (offset, epoch, want) = {
            let mut st = shared.state.lock().unwrap();
            loop {
                if st.cancelled {
                    return;
                }
                let fill = st.base + st.buf.len() as u64;
                if st.failure.is_none() && !st.eof {
                    if fill >= st.len {
                        st.eof = true;
                        shared.data.notify_all();
                    } else if fill.saturating_sub(st.pos) < READ_AHEAD {
                        let want = (st.len - fill).min(CHUNK as u64) as usize;
                        break (fill, st.epoch, want);
                    }
                }
                st = shared.room.wait(st).unwrap();
            }
        };
        if cursor != offset {
            if let Err(e) = source.seek(SeekFrom::Start(offset)) {
                cursor = u64::MAX;
                fail(&shared, epoch, e);
                continue;
            }
            cursor = offset;
        }
        let n = match source.read(&mut chunk[..want]) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                cursor = u64::MAX;
                fail(&shared, epoch, e);
                continue;
            }
        };
        cursor += n as u64;
        let mut st = shared.state.lock().unwrap();
        if st.epoch != epoch {
            continue;
        }
        if n == 0 {
            st.eof = true;
            st.truncated = offset < st.len;
        } else {
            st.buf.extend_from_slice(&chunk[..n]);
        }
        shared.data.notify_all();
    }
}

fn fail(shared: &Shared, epoch: u64, error: io::Error) {
    let mut st = shared.state.lock().unwrap();
    if st.epoch == epoch && st.failure.is_none() {
        st.failure = Some((error.kind(), error.to_string()));
    }
    shared.data.notify_all();
}

impl Read for ReadAhead {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let shared = &*self.shared;
        let mut st = shared.state.lock().unwrap();
        loop {
            if st.cancelled {
                shared.starved.store(false, Ordering::SeqCst);
                return Err(io::Error::other("read-ahead cancelled"));
            }
            let end = st.base + st.buf.len() as u64;
            if st.pos < end {
                let at = (st.pos - st.base) as usize;
                let n = out.len().min(st.buf.len() - at);
                out[..n].copy_from_slice(&st.buf[at..at + n]);
                st.pos += n as u64;
                let behind = (st.pos - st.base) as usize;
                if behind >= RELEASE_AFTER {
                    st.buf.drain(..behind);
                    st.base = st.pos;
                }
                shared.starved.store(false, Ordering::SeqCst);
                shared.room.notify_one();
                return Ok(n);
            }
            shared.starved.store(false, Ordering::SeqCst);
            if let Some((kind, message)) = &st.failure {
                return Err(io::Error::new(*kind, message.clone()));
            }
            if st.eof {
                if st.truncated {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "file ended before its declared length",
                    ));
                }
                return Ok(0);
            }
            shared.starved.store(true, Ordering::SeqCst);
            st = shared.data.wait(st).unwrap();
        }
    }
}

impl Seek for ReadAhead {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let mut st = self.shared.state.lock().unwrap();
        let target = match from {
            SeekFrom::Start(p) => i128::from(p),
            SeekFrom::End(d) => i128::from(self.len) + i128::from(d),
            SeekFrom::Current(d) => i128::from(st.pos) + i128::from(d),
        };
        let target = u64::try_from(target)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "seek outside the file"))?;
        let end = st.base + st.buf.len() as u64;
        if target >= st.base && target <= end {
            st.pos = target;
        } else {
            // Flush the window and reposition the file at the target.
            st.buf.clear();
            st.base = target;
            st.pos = target;
            st.eof = false;
            st.truncated = false;
            st.failure = None;
            st.epoch += 1;
            self.shared.room.notify_all();
        }
        Ok(st.pos)
    }
}

impl MediaSource for ReadAhead {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;
    use std::time::{Duration, Instant};

    use super::*;

    /// Waits for `ready`, failing the test if it never holds.
    fn wait_until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ready() {
            assert!(Instant::now() < deadline, "condition not reached");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    /// A source over bytes that counts what it hands out, can block until
    /// released, can end or fail early.
    struct Probe {
        bytes: Vec<u8>,
        at: u64,
        handed: Arc<AtomicU64>,
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
        end_at: Option<u64>,
        fail_at: Option<u64>,
    }

    impl Probe {
        fn new(bytes: Vec<u8>, handed: Arc<AtomicU64>) -> Self {
            Self {
                bytes,
                at: 0,
                handed,
                gate: None,
                end_at: None,
                fail_at: None,
            }
        }
    }

    impl Read for Probe {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if let Some(gate) = &self.gate {
                let mut open = gate.0.lock().unwrap();
                while !*open {
                    open = gate.1.wait(open).unwrap();
                }
            }
            if self.fail_at.is_some_and(|at| self.at >= at) {
                return Err(io::Error::other("disk gone"));
            }
            let limit = self.end_at.unwrap_or(self.bytes.len() as u64);
            let n = out
                .len()
                .min((limit.saturating_sub(self.at)) as usize)
                .min(self.bytes.len().saturating_sub(self.at as usize));
            out[..n].copy_from_slice(&self.bytes[self.at as usize..self.at as usize + n]);
            self.at += n as u64;
            self.handed.fetch_add(n as u64, Ordering::SeqCst);
            Ok(n)
        }
    }

    impl Seek for Probe {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            match pos {
                SeekFrom::Start(p) => self.at = p,
                _ => unreachable!("the read-ahead only seeks from the start"),
            }
            Ok(self.at)
        }
    }

    fn gate() -> Arc<(Mutex<bool>, Condvar)> {
        Arc::new((Mutex::new(false), Condvar::new()))
    }

    fn open_gate(gate: &(Mutex<bool>, Condvar)) {
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
    }

    #[test]
    fn reads_the_whole_file_in_order() {
        let bytes = pattern(300_000);
        let (mut reader, control) = ReadAhead::spawn(
            Box::new(Probe::new(bytes.clone(), Arc::new(AtomicU64::new(0)))),
            bytes.len() as u64,
        )
        .unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, bytes);
        assert!(!control.truncated());
    }

    #[test]
    fn keeps_about_the_read_ahead_in_flight() {
        let bytes = pattern(8 * 1024 * 1024);
        let handed = Arc::new(AtomicU64::new(0));
        let (reader, _control) = ReadAhead::spawn(
            Box::new(Probe::new(bytes.clone(), handed.clone())),
            bytes.len() as u64,
        )
        .unwrap();
        // The decoder has read nothing yet: the thread fills the window and
        // stops once it is READ_AHEAD ahead.
        wait_until(|| handed.load(Ordering::SeqCst) >= READ_AHEAD);
        std::thread::sleep(Duration::from_millis(50));
        let filled = handed.load(Ordering::SeqCst);
        assert!(filled >= READ_AHEAD, "{filled}");
        assert!(filled <= READ_AHEAD + CHUNK as u64, "{filled}");
        drop(reader);
    }

    #[test]
    fn a_seek_inside_the_window_moves_the_position_only() {
        let bytes = pattern(256 * 1024);
        let handed = Arc::new(AtomicU64::new(0));
        let (mut reader, _control) = ReadAhead::spawn(
            Box::new(Probe::new(bytes.clone(), handed.clone())),
            bytes.len() as u64,
        )
        .unwrap();
        wait_until(|| handed.load(Ordering::SeqCst) == bytes.len() as u64);
        let mut head = [0u8; 100];
        reader.read_exact(&mut head).unwrap();
        let before = handed.load(Ordering::SeqCst);
        assert_eq!(reader.seek(SeekFrom::Start(10)).unwrap(), 10);
        let mut again = [0u8; 100];
        reader.read_exact(&mut again).unwrap();
        assert_eq!(&again[..], &bytes[10..110]);
        assert_eq!(handed.load(Ordering::SeqCst), before, "no disk read");
    }

    #[test]
    fn a_seek_outside_the_window_repositions_the_file() {
        let bytes = pattern(9 * 1024 * 1024);
        let (mut reader, _control) = ReadAhead::spawn(
            Box::new(Probe::new(bytes.clone(), Arc::new(AtomicU64::new(0)))),
            bytes.len() as u64,
        )
        .unwrap();
        let mut head = [0u8; 16];
        reader.read_exact(&mut head).unwrap();
        // Far past the first window: the window is flushed and refilled there.
        let far = 7 * 1024 * 1024 + 123;
        assert_eq!(reader.seek(SeekFrom::Start(far)).unwrap(), far);
        let mut out = [0u8; 4096];
        reader.read_exact(&mut out).unwrap();
        assert_eq!(&out[..], &bytes[far as usize..far as usize + 4096]);
        // And back before the window the reader has since released.
        assert_eq!(reader.seek(SeekFrom::Start(5)).unwrap(), 5);
        let mut back = [0u8; 32];
        reader.read_exact(&mut back).unwrap();
        assert_eq!(&back[..], &bytes[5..37]);
    }

    #[test]
    fn a_starved_window_reports_it_and_resumes_when_bytes_arrive() {
        let bytes = pattern(100_000);
        let release = gate();
        let mut source = Probe::new(bytes.clone(), Arc::new(AtomicU64::new(0)));
        source.gate = Some(release.clone());
        let (mut reader, control) = ReadAhead::spawn(Box::new(source), bytes.len() as u64).unwrap();
        let reading = std::thread::spawn(move || {
            let mut out = Vec::new();
            reader.read_to_end(&mut out).unwrap();
            out
        });
        wait_until(|| control.is_starved());
        open_gate(&release);
        assert_eq!(reading.join().unwrap(), bytes);
        assert!(!control.is_starved());
    }

    #[test]
    fn a_read_error_arrives_after_the_bytes_before_it() {
        let bytes = pattern(200_000);
        let mut source = Probe::new(bytes.clone(), Arc::new(AtomicU64::new(0)));
        source.fail_at = Some(70_000);
        let (mut reader, _control) =
            ReadAhead::spawn(Box::new(source), bytes.len() as u64).unwrap();
        let mut out = Vec::new();
        let error = reader.read_to_end(&mut out).unwrap_err();
        assert_eq!(error.to_string(), "disk gone");
        assert!(out.len() >= 70_000 && out[..] == bytes[..out.len()]);
    }

    #[test]
    fn a_file_cut_short_while_read_is_an_unexpected_end() {
        let bytes = pattern(100_000);
        let mut source = Probe::new(bytes.clone(), Arc::new(AtomicU64::new(0)));
        source.end_at = Some(40_000);
        let (mut reader, control) = ReadAhead::spawn(Box::new(source), bytes.len() as u64).unwrap();
        let mut out = Vec::new();
        let error = reader.read_to_end(&mut out).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(out, bytes[..40_000]);
        assert!(control.truncated());
    }

    #[test]
    fn dropping_the_reader_ends_the_thread_after_its_read() {
        let bytes = pattern(100_000);
        let release = gate();
        let mut source = Probe::new(bytes, Arc::new(AtomicU64::new(0)));
        source.gate = Some(release.clone());
        let (reader, control) = ReadAhead::spawn(Box::new(source), 100_000).unwrap();
        // The thread is blocked inside the source; dropping must not wait.
        let started = Instant::now();
        drop(reader);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(!control.has_exited());
        open_gate(&release);
        wait_until(|| control.has_exited());
    }

    #[test]
    fn cancel_fails_a_read_that_waits_on_a_blocked_source() {
        let bytes = pattern(100_000);
        let release = gate();
        let mut source = Probe::new(bytes, Arc::new(AtomicU64::new(0)));
        source.gate = Some(release.clone());
        let (mut reader, control) = ReadAhead::spawn(Box::new(source), 100_000).unwrap();
        let canceller = control.clone();
        let reading = std::thread::spawn(move || {
            let mut out = [0u8; 16];
            reader.read(&mut out)
        });
        wait_until(|| control.is_starved());
        canceller.cancel();
        assert!(reading.join().unwrap().is_err());
        open_gate(&release);
        wait_until(|| control.has_exited());
    }
}
