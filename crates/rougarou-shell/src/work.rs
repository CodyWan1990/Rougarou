//! Slow things done beside the main loop, and what follows from them on it.
use super::{Shell, listen};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

type Done = Box<dyn FnOnce(&mut Shell) + Send>;
type Task = Box<dyn FnOnce() + Send>;

#[derive(Clone)]
pub struct Sender(mpsc::Sender<Done>);
impl Sender {
    /// Has the main loop do something.
    pub fn send(&self, done: impl FnOnce(&mut Shell) + Send + 'static) {
        let _ = self.0.send(Box::new(done));
        listen::wake();
    }
}

/// Shared bounded pool (4 worker threads) so periodic/UI background jobs reuse
/// warm threads instead of spawning a fresh OS thread per task.
fn pool() -> &'static mpsc::Sender<Task> {
    static POOL: OnceLock<mpsc::Sender<Task>> = OnceLock::new();
    POOL.get_or_init(|| {
        const WORKERS: usize = 4;
        let (tx, rx) = mpsc::channel::<Task>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..WORKERS {
            let rx = rx.clone();
            std::thread::spawn(move || {
                loop {
                    let task = {
                        let Ok(guard) = rx.lock() else { return };
                        guard.recv()
                    };
                    match task {
                        Ok(run) => run(),
                        Err(_) => return,
                    }
                }
            });
        }
        tx
    })
}

pub struct Work {
    pub tx: Sender,
    rx: mpsc::Receiver<Done>,
}
impl Default for Work {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx: Sender(tx), rx }
    }
}

impl Shell {
    /// Runs `job` in the background pool and hands what it returns to `done`.
    pub fn work<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let tx = self.work.tx.clone();
        let _ = pool().send(Box::new(move || {
            let result = job();
            tx.send(move |shell| done(shell, result));
        }));
    }

    pub fn poll_work(&mut self) {
        while let Ok(done) = self.work.rx.try_recv() {
            done(self);
        }
    }
}
