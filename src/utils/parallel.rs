use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, mpsc};
use std::thread;
use thiserror::Error;

/// A unit of work for [`run_parallel`]. Jobs may borrow data that outlives the call.
pub trait Job: Send {
    type Output: Send + std::fmt::Debug;
    type Error: Send + std::error::Error;
    type Id: Send + Clone + std::fmt::Display;

    fn id(&self) -> &Self::Id;
    fn execute(self) -> Result<Self::Output, Self::Error>;
}

#[derive(Debug, Error)]
pub enum JobError<J: Job> {
    #[error("job failed with a safe error: {0}")]
    Error(J::Error),
    #[error("job panicked with error: {0}")]
    Panicked(String),
    #[error("job was not run because an earlier job failed")]
    Skipped,
}

#[derive(Debug)]
pub struct JobResult<J: Job> {
    pub job_id: J::Id,
    pub result: Result<J::Output, JobError<J>>,
}

/// Runs every job on `num_workers` threads and returns one result per job, in completion order.
///
/// With `fail_fast`, the first job to fail or panic stops the rest of the queue from running;
/// those jobs come back as [`JobError::Skipped`]. A panicking job is caught and reported as
/// [`JobError::Panicked`] without stopping its worker.
pub fn run_parallel<J, I>(num_workers: usize, fail_fast: bool, jobs: I) -> Vec<JobResult<J>>
where
    J: Job,
    I: IntoIterator<Item = J>,
{
    assert!(num_workers > 0, "run_parallel needs at least one worker");

    // TODO: Move to mpmc when its stable https://doc.rust-lang.org/std/sync/mpmc/index.html
    let (sender, receiver) = mpsc::channel::<J>();
    let receiver = Mutex::new(receiver);
    let failed = AtomicBool::new(false);

    thread::scope(|s| {
        let workers: Vec<_> = (0..num_workers)
            .map(|_| {
                s.spawn(|| {
                    let mut results = Vec::new();
                    loop {
                        let next = {
                            let rx = receiver.lock().unwrap();
                            rx.recv()
                        };
                        let Ok(job) = next else { break };
                        let job_id = job.id().clone();
                        let result = if failed.load(Relaxed) {
                            Err(JobError::Skipped)
                        } else {
                            match catch_unwind(AssertUnwindSafe(|| job.execute())) {
                                Ok(r) => r.map_err(JobError::Error),
                                Err(p) => Err(JobError::Panicked(panic_message(&*p))),
                            }
                        };
                        if fail_fast && result.is_err() {
                            failed.store(true, Relaxed);
                        }
                        results.push(JobResult { job_id, result });
                    }
                    results
                })
            })
            .collect();

        for job in jobs {
            // Cannot fail: `receiver` outlives this scope.
            sender.send(job).unwrap();
        }
        drop(sender); // workers exit once the queue drains

        workers
            .into_iter()
            .flat_map(|w| w.join().expect("job panics are caught"))
            .collect()
    })
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<unknown panic payload>".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Debug, Error)]
    #[error("boom")]
    struct Boom;

    enum Outcome {
        Succeed,
        Fail,
        Panic,
    }

    /// Borrows its counter, as scoped threads allow.
    struct CountingJob<'a> {
        id: usize,
        outcome: Outcome,
        ran: &'a AtomicUsize,
    }

    impl Job for CountingJob<'_> {
        type Output = ();
        type Error = Boom;
        type Id = usize;

        fn id(&self) -> &usize {
            &self.id
        }

        fn execute(self) -> Result<(), Boom> {
            self.ran.fetch_add(1, Relaxed);
            match self.outcome {
                Outcome::Succeed => Ok(()),
                Outcome::Fail => Err(Boom),
                Outcome::Panic => panic!("kaboom"),
            }
        }
    }

    fn run(
        workers: usize,
        fail_fast: bool,
        outcomes: Vec<Outcome>,
    ) -> (Vec<JobResult<CountingJob<'static>>>, usize) {
        // Leaked so the results can name CountingJob<'static>; a few bytes per test.
        let ran: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        let jobs = outcomes
            .into_iter()
            .enumerate()
            .map(|(id, outcome)| CountingJob { id, outcome, ran });
        let results = run_parallel(workers, fail_fast, jobs);
        (results, ran.load(Relaxed))
    }

    fn skipped<J: Job>(results: &[JobResult<J>]) -> usize {
        results
            .iter()
            .filter(|r| matches!(r.result, Err(JobError::Skipped)))
            .count()
    }

    #[test]
    fn without_fail_fast_every_job_runs_despite_a_failure() {
        use Outcome::*;
        let (results, ran) = run(1, false, vec![Fail, Succeed, Succeed]);
        assert_eq!(ran, 3);
        assert_eq!(results.len(), 3);
        assert_eq!(skipped(&results), 0);
    }

    #[test]
    fn fail_fast_skips_the_jobs_queued_behind_a_failure() {
        use Outcome::*;
        // One worker, so queue order is execution order.
        let (results, ran) = run(1, true, vec![Fail, Succeed, Succeed]);
        assert_eq!(ran, 1, "only the failing job should have executed");
        assert_eq!(skipped(&results), 2);
        assert_eq!(results.len(), 3, "every job is still accounted for");
    }

    #[test]
    fn fail_fast_runs_everything_when_nothing_fails() {
        use Outcome::*;
        let (results, ran) = run(1, true, vec![Succeed, Succeed, Succeed]);
        assert_eq!(ran, 3);
        assert!(results.iter().all(|r| r.result.is_ok()));
    }

    #[test]
    fn a_panicking_job_is_reported_and_its_worker_keeps_going() {
        use Outcome::*;
        let (results, ran) = run(2, false, vec![Panic, Succeed, Panic, Succeed, Succeed]);
        assert_eq!(ran, 5);
        let panicked: Vec<_> = results
            .iter()
            .filter_map(|r| match &r.result {
                Err(JobError::Panicked(msg)) => Some(msg.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(panicked, ["kaboom", "kaboom"]);
    }

    #[test]
    fn many_jobs_across_many_workers_each_come_back_once() {
        let (results, ran) = run(8, false, (0..1000).map(|_| Outcome::Succeed).collect());
        assert_eq!(ran, 1000);
        let mut ids: Vec<usize> = results.iter().map(|r| r.job_id).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..1000).collect::<Vec<_>>());
    }
}
