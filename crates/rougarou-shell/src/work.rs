//! Slow things done beside the main loop, and what follows from them on it.
use super::{Shell, listen};
use std::sync::mpsc;

type Done = Box<dyn FnOnce(&mut Shell) + Send>;

#[derive(Clone)]
pub struct Sender(mpsc::Sender<Done>);
impl Sender {
    /// Has the main loop do something.
    pub fn send(&self, done: impl FnOnce(&mut Shell) + Send + 'static) {
        let _ = self.0.send(Box::new(done));
        listen::wake();
    }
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
    /// Runs `job` in the background and hands what it returns to `done`.
    pub fn work<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let tx = self.work.tx.clone();
        // Not a pool: a recording or an update lasts as long as it likes, and must not take a place.
        std::thread::spawn(move || {
            let result = job();
            tx.send(move |shell| done(shell, result));
        });
    }

    pub fn poll_work(&mut self) {
        while let Ok(done) = self.work.rx.try_recv() {
            done(self);
        }
    }
}
