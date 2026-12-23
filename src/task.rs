//! Deferred work returned by `App::update`: background jobs whose result
//! comes back as a [`Message`] (file scans, renders, plug-in scanning).

use crate::app::Message;

pub enum Task {
    None,
    Batch(Vec<Task>),
    /// Runs on a worker thread; the returned message is fed back into `update`.
    Spawn(Box<dyn FnOnce() -> Message + Send + 'static>),
}

impl Task {
    pub fn none() -> Self {
        Task::None
    }

    pub fn batch(tasks: impl IntoIterator<Item = Task>) -> Self {
        Task::Batch(tasks.into_iter().collect())
    }

    pub fn spawn(job: impl FnOnce() -> Message + Send + 'static) -> Self {
        Task::Spawn(Box::new(job))
    }

    /// Starts every job; results are sent to `tx` and `wake` is called after each.
    pub fn run(self, tx: &std::sync::mpsc::Sender<Message>, wake: &(impl Fn() + Clone + Send + 'static)) {
        match self {
            Task::None => {}
            Task::Batch(list) => list.into_iter().for_each(|t| t.run(tx, wake)),
            Task::Spawn(job) => {
                let tx = tx.clone();
                let wake = wake.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(job());
                    wake();
                });
            }
        }
    }
}
