//! Controlled provider expiry, independent of caller cancellation or timer precision.
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

pub(crate) struct Controller {
    handle: Option<std::thread::JoinHandle<()>>,
    started: Instant,
    context: String,
    completed: std::sync::mpsc::Receiver<()>,
}
impl Controller {
    fn finish(&mut self) {
        if let Some(handle) = self.handle.take() {
            let observation = self.completed.recv_timeout(Duration::from_secs(15));
            let result = handle.join();
            assert!(
                result.is_ok() && observation.is_ok(),
                "Controller failed: {} phase=join elapsed={:?}",
                self.context,
                self.started.elapsed()
            );
        }
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Default)]
struct State {
    entered: bool,
    pending: bool,
    expired: bool,
    expiries: usize,
    waker: Option<Waker>,
    context: String,
    started: Option<Instant>,
}
#[derive(Clone, Default)]
pub(crate) struct ControlledDeadline(Arc<(Mutex<State>, Condvar)>);
impl ControlledDeadline {
    pub(crate) fn start(&self, context: String) -> Controller {
        let this = self.clone();
        let diagnostic = context.clone();
        let started = Instant::now();
        {
            let mut state = self.0 .0.lock().unwrap();
            state.context = context.clone();
            state.started = Some(started);
        }
        let (done, completed) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (mutex, changed) = &*this.0;
            let (mut state, _) = changed
                .wait_timeout_while(mutex.lock().unwrap(), Duration::from_secs(10), |s| {
                    !s.entered
                })
                .unwrap();
            assert!(
                state.entered && state.pending && !state.expired && state.expiries == 0,
                "Provider not pending: {context} phase=enter elapsed={:?}",
                started.elapsed()
            );
            state.expiries += 1;
            state.expired = true;
            let waker = state.waker.take();
            changed.notify_all();
            drop(state);
            if let Some(waker) = waker {
                waker.wake();
            }
            let _ = done.send(());
        });
        Controller {
            handle: Some(handle),
            started,
            context: diagnostic,
            completed,
        }
    }
    fn enter(&self) {
        let (mutex, changed) = &*self.0;
        let mut state = mutex.lock().unwrap();
        assert!(!state.entered && !state.pending && state.expiries == 0);
        state.entered = true;
        state.pending = true;
        changed.notify_all();
    }
    pub(crate) fn wait(&self) {
        self.enter();
        let (mutex, changed) = &*self.0;
        let (mut state, _) = changed
            .wait_timeout_while(mutex.lock().unwrap(), Duration::from_secs(10), |s| {
                !s.expired
            })
            .unwrap();
        assert!(
            state.expired,
            "Provider liveness failure: {} phase=pending-sync elapsed={:?}",
            state.context,
            state.started.unwrap().elapsed()
        );
        state.pending = false;
    }
    pub(crate) async fn wait_async(&self) {
        self.enter();
        let (context, started) = {
            let state = self.0 .0.lock().unwrap();
            (state.context.clone(), state.started.unwrap())
        };
        let wait = std::future::poll_fn(|cx| {
            let mut state = self.0 .0.lock().unwrap();
            if state.expired {
                state.pending = false;
                Poll::Ready(())
            } else {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        });
        assert!(
            tokio::time::timeout(Duration::from_secs(10), wait)
                .await
                .is_ok(),
            "Provider liveness failure: {context} phase=pending-native elapsed={:?}",
            started.elapsed()
        );
    }
    pub(crate) fn join(&self, mut controller: Controller) {
        controller.finish();
        let state = self.0 .0.lock().unwrap();
        assert!(state.entered && state.expired && !state.pending && state.expiries == 1);
    }
}
