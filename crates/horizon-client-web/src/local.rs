//! The game's connection to its own integrated server, in the browser.
//!
//! Natively single player's window and its server thread talk through an
//! in-memory pipe, each blocking on its end. The page has one thread, so the
//! client's end is a task polled by hand: while the server's login waits on
//! the pipe (`Pipe`'s blocked-read hook) and around the server's ticks
//! (`horizon_protocol::connection::pump_other_end`). No timer or browser event
//! wakes it: a task that has nothing to read yields, and the next pump looks
//! again.

use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};

type Task = Pin<Box<dyn Future<Output = ()>>>;

thread_local! {
    static TASKS: RefCell<Vec<Task>> = const { RefCell::new(Vec::new()) };
    /// Bytes or packets moved by the tasks; a pump that changed it did something.
    static ACTIVITY: Cell<u64> = const { Cell::new(0) };
    static PUMPING: Cell<bool> = const { Cell::new(false) };
}

/// Run `task` from the next pump on.
pub fn spawn(task: impl Future<Output = ()> + 'static) {
    TASKS.with_borrow_mut(|tasks| tasks.push(Box::pin(task)));
}

/// A task moved bytes: the pump around it made progress.
pub fn note_activity() {
    ACTIVITY.with(|a| a.set(a.get().wrapping_add(1)));
}

/// Poll every task once. True when any moved bytes or finished: the caller
/// (a read waiting on the other end) may find something to read now.
pub fn pump() -> bool {
    if PUMPING.with(|p| p.replace(true)) {
        return false;
    }
    let before = ACTIVITY.with(Cell::get);
    let mut tasks = TASKS.with_borrow_mut(std::mem::take);
    let mut cx = Context::from_waker(Waker::noop());
    let mut finished = false;
    tasks.retain_mut(|task| match task.as_mut().poll(&mut cx) {
        Poll::Ready(()) => {
            finished = true;
            false
        }
        Poll::Pending => true,
    });
    TASKS.with_borrow_mut(|left| {
        // Tasks spawned while these ran come after them.
        let spawned = std::mem::replace(left, tasks);
        left.extend(spawned);
    });
    PUMPING.with(|p| p.set(false));
    finished || ACTIVITY.with(Cell::get) != before
}

/// Pending once, then ready: a task with nothing to read lets the pump go on.
#[derive(Default)]
pub struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if std::mem::replace(&mut self.0, true) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task runs to its first yield on the first pump, and to its end on the next.
    #[test]
    fn tasks_run_to_their_yields() {
        let steps = std::rc::Rc::new(Cell::new(0));
        let seen = steps.clone();
        spawn(async move {
            seen.set(1);
            note_activity();
            YieldOnce::default().await;
            seen.set(2);
        });
        assert!(pump());
        assert_eq!(steps.get(), 1);
        assert!(pump(), "finishing is progress");
        assert_eq!(steps.get(), 2);
        assert!(!pump(), "nothing left");
    }
}
