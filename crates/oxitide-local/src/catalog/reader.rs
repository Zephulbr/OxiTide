//! The catalog's reader thread (V2-D23): blocking index reads run here, and
//! the async trait methods await the answer, so no `rusqlite` call runs on an
//! async runtime thread.
//!
//! One thread serialises the catalog's reads. They already serialise on the
//! index's read connection, so a second thread would only add a queue to
//! wait in front of that lock.

use std::future::Future;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
#[cfg(test)]
use std::sync::Mutex;
use std::sync::{
    mpsc::{self, Sender},
    Arc,
};
use std::thread::{self, JoinHandle};

use futures_channel::oneshot;
use oxitide_core::SourceError;

use crate::index::{Error as IndexError, Index};

type Job = Box<dyn FnOnce(&Index) + Send>;

pub(super) struct Reader {
    jobs: Option<Sender<Job>>,
    handle: Option<JoinHandle<()>>,
    /// The thread each read ran on, recorded by the tests that prove reads
    /// leave the runtime's thread.
    #[cfg(test)]
    seen: Arc<Mutex<Vec<thread::ThreadId>>>,
}

impl Reader {
    pub(super) fn spawn(index: Arc<Index>) -> io::Result<Self> {
        let (jobs, received) = mpsc::channel::<Job>();
        let handle = thread::Builder::new()
            .name("oxitide-local-read".to_owned())
            .spawn(move || {
                for job in received {
                    job(&index);
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            handle: Some(handle),
            #[cfg(test)]
            seen: Arc::new(Mutex::new(Vec::new())),
        })
    }

    /// Queues `job` on the reader thread and returns a future for its answer.
    /// The future owns everything it needs, so it can be boxed and sent
    /// anywhere. A job that panics fails only its own read.
    pub(super) fn run<T, F>(
        &self,
        job: F,
    ) -> impl Future<Output = Result<T, SourceError>> + Send + 'static
    where
        T: Send + 'static,
        F: FnOnce(&Index) -> Result<T, IndexError> + Send + 'static,
    {
        let (reply, answer) = oneshot::channel::<Result<T, SourceError>>();
        #[cfg(test)]
        let seen = Arc::clone(&self.seen);
        let work: Job = Box::new(move |index: &Index| {
            #[cfg(test)]
            seen.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(thread::current().id());
            let outcome = match catch_unwind(AssertUnwindSafe(|| job(index))) {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(error)) => Err(SourceError::Other(error.to_string())),
                Err(_) => Err(SourceError::Other(
                    "a local library read panicked".to_owned(),
                )),
            };
            // The caller may have stopped waiting; then nobody reads the answer.
            let _ = reply.send(outcome);
        });
        if let Some(jobs) = &self.jobs {
            // If the thread is gone the job is dropped with its sender, and the
            // caller's answer is cancelled below.
            let _ = jobs.send(work);
        }
        async move {
            answer.await.unwrap_or_else(|_| {
                Err(SourceError::Other(
                    "the local library reader has stopped".to_owned(),
                ))
            })
        }
    }

    #[cfg(test)]
    pub(super) fn thread_id(&self) -> thread::ThreadId {
        self.handle
            .as_ref()
            .map(|handle| handle.thread().id())
            .expect("the reader thread runs until the catalog is dropped")
    }

    #[cfg(test)]
    pub(super) fn observed(&self) -> Vec<thread::ThreadId> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Closing the queue lets the thread finish the jobs already queued and
        // return; joining then cannot block on anything but those jobs.
        drop(self.jobs.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
