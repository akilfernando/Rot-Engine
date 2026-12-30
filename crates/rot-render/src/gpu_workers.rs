//! Thread ownership is separate from the caches that receive pipeline results.

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Keep GPU work alive across document or renderer changes. The last owner
/// waits for the threads themselves, including cleanup after publishing a
/// result. Only the host or cache owns this group, never the jobs it tracks.
#[derive(Clone, Default)]
pub struct GpuWorkers(Arc<Mutex<Jobs>>);

#[derive(Default)]
struct Jobs(Vec<JoinHandle<()>>);

impl GpuWorkers {
    /// Register a worker once its thread has started. Its task must be able
    /// to finish without the host polling it. Close any input queue before
    /// releasing the last group owner.
    ///
    /// While the presentation clock is held, this waits for the worker: a
    /// run that draws every picture for a file shows no stand-in shader.
    pub fn track(&self, worker: JoinHandle<()>) {
        if rot_scene::presentation_clock::is_held() {
            let _ = worker.join();
            return;
        }
        let finished = {
            let mut jobs = self.0.lock().unwrap_or_else(|error| error.into_inner());
            let finished = jobs
                .0
                .extract_if(.., |job| job.is_finished())
                .collect::<Vec<_>>();
            jobs.0.push(worker);
            finished
        };
        // is_finished can precede thread-local cleanup. Don't detach a job
        // even then. No group lock is held while joining.
        for job in finished {
            let _ = job.join();
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // A failed compiler already falls back through the result slot.
        // Still join the remaining jobs if one of them panicked.
        for job in self.0.drain(..) {
            let _ = job.join();
        }
    }
}

#[cfg(test)]
impl GpuWorkers {
    pub(super) fn owns_jobs(&self) -> bool {
        !self.0.lock().unwrap().0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    const LIMIT: Duration = Duration::from_secs(5);

    #[test]
    fn shutdown_waits_past_publication_and_slot_retirement() {
        let workers = GpuWorkers::default();
        let cache = crate::ScreenColorCache::with_workers(workers.clone());
        let (published, result) = mpsc::sync_channel(1);
        let (resume, cleanup) = mpsc::channel();
        let (released, resource) = mpsc::channel();
        workers.track(thread::spawn(move || {
            published.send(()).unwrap();
            // A result consumer can go away before native cleanup finishes.
            cleanup.recv_timeout(LIMIT).unwrap();
            released.send(()).unwrap();
        }));
        result.recv_timeout(LIMIT).unwrap();
        drop(result);
        drop(workers);
        let (started, start) = mpsc::channel();
        let (closed, close) = mpsc::channel();
        let shutdown = thread::spawn(move || {
            started.send(()).unwrap();
            drop(cache);
            closed.send(()).unwrap();
        });
        start.recv_timeout(LIMIT).unwrap();
        assert_eq!(
            close.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        resume.send(()).unwrap();
        close.recv_timeout(LIMIT).unwrap();
        resource.try_recv().expect("cleanup preceded shutdown");
        shutdown.join().unwrap();
    }

    #[test]
    fn finished_jobs_are_reaped_and_a_failed_job_does_not_detach_later_jobs() {
        let workers = GpuWorkers::default();
        let previous = thread::spawn(|| {});
        let limit = Instant::now() + LIMIT;
        while !previous.is_finished() {
            assert!(Instant::now() < limit);
            thread::yield_now();
        }
        workers.track(previous);
        let (crash, signal) = mpsc::channel();
        workers.track(thread::spawn(move || {
            signal.recv_timeout(LIMIT).unwrap();
            panic!("failed shader compiler");
        }));
        assert_eq!(workers.0.lock().unwrap().0.len(), 1);
        let (release, wait) = mpsc::channel();
        let (done, ended) = mpsc::channel();
        workers.track(thread::spawn(move || {
            wait.recv_timeout(LIMIT).unwrap();
            done.send(()).unwrap();
        }));
        crash.send(()).unwrap();
        release.send(()).unwrap();
        drop(workers);
        ended.try_recv().unwrap();
    }
}
