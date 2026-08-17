use std::{
    io::{self, Read},
    iter,
    mem,
    panic,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle, sleep},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use lockfree_fuzzing_core::seed::Seed;
use rand::distr::Distribution;

pub fn launch<F, D, T>(input_distrbution: &D, target: F) -> Result<()>
where
    D: Distribution<T>,
    F: FnOnce(T) -> Result<()>,
{
    let mut buf = [0; Seed::SIZE];
    io::stdin().read_exact(&mut buf).context("failed to read seed")?;
    let mut extra = [0];
    let count = io::stdin()
        .read(&mut extra)
        .context("failed to wait for end of input")?;
    if count != 0 {
        bail!("trailing bytes in input");
    }

    let seed = Seed::from_bytes(buf);

    let mut rng = seed.make_rng();

    let input = input_distrbution.sample(&mut rng);

    target(input).context("failed to run target")
}

#[derive(Debug)]
struct ThreadManagerInner {
    active_handles: Box<[Option<JoinHandle<Result<()>>>]>,
    finished_handles: Vec<JoinHandle<Result<()>>>,
    free_ixs: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct ThreadManager {
    inner: Arc<Mutex<ThreadManagerInner>>,
}

impl ThreadManager {
    pub fn new(max_threads: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ThreadManagerInner {
                active_handles: iter::repeat_with(|| None)
                    .take(max_threads)
                    .collect(),
                finished_handles: Vec::new(),
                free_ixs: (0 .. max_threads).collect(),
            })),
        }
    }

    pub fn alloc_slot(&self) -> Option<ThreadSlot> {
        let mut inner = self.inner.lock().expect("poisoned lock");
        let index = inner.free_ixs.pop()?;
        Some(ThreadSlot { guard: ThreadGuard { manager: self.clone(), index } })
    }

    pub fn join_all(&self) -> Result<()> {
        loop {
            let (done, finished_handles);
            {
                let mut inner = self.inner.lock().expect("poisoned lock");
                done = inner.free_ixs.len() == inner.active_handles.len();
                finished_handles = mem::take(&mut inner.finished_handles);
            };

            if finished_handles.is_empty() {
                sleep(Duration::from_millis(32));
            } else {
                for handle in finished_handles {
                    match handle.join() {
                        Ok(result) => result.context("thread failed")?,
                        Err(payload) => panic::resume_unwind(payload),
                    }
                }
            }

            if done {
                break Ok(());
            }
        }
    }
}

#[derive(Debug)]
pub struct ThreadSlot {
    guard: ThreadGuard,
}

impl ThreadSlot {
    pub fn spawn<F>(self, f: F)
    where
        F: FnOnce() -> Result<()> + Send + 'static,
    {
        let manager = self.guard.manager.clone();
        let index = self.guard.index;
        let guard = self.guard;

        let mut inner = manager.inner.lock().expect("poisoned lock");
        let join_handle = thread::spawn(move || {
            let _guard = guard;
            f()
        });

        inner.active_handles[index] = Some(join_handle);
    }
}

#[derive(Debug)]
struct ThreadGuard {
    manager: ThreadManager,
    index: usize,
}

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        let mut inner = self.manager.inner.lock().expect("poisoned lock");
        if let Some(handle) = inner.active_handles[self.index].take() {
            inner.finished_handles.push(handle);
        }
        inner.free_ixs.push(self.index);
    }
}
