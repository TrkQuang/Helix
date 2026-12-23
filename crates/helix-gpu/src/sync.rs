//! Minimal pure-`std`, zero-`unsafe` future executor for synchronous `wgpu` calls.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

struct ThreadWaker {
    thread: Thread,
}

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.thread.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.thread.unpark();
    }
}

/// Polls `future` to completion on the current thread without external runtime crates.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(ThreadWaker {
        thread: thread::current(),
    }));
    let mut cx = Context::from_waker(&waker);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn block_on_resolves_immediate_future() {
        assert_eq!(block_on(async { 42_u32 }), 42);
    }

    #[test]
    fn block_on_resolves_multi_poll_future() {
        struct TwoPoll {
            ready: Arc<AtomicBool>,
        }
        impl Future for TwoPoll {
            type Output = &'static str;
            fn poll(self: std::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
                if self.ready.load(Ordering::Acquire) {
                    Poll::Ready("done")
                } else {
                    let ready = Arc::clone(&self.ready);
                    let waker = cx.waker().clone();
                    thread::spawn(move || {
                        ready.store(true, Ordering::Release);
                        waker.wake();
                    });
                    Poll::Pending
                }
            }
        }
        let f = TwoPoll {
            ready: Arc::new(AtomicBool::new(false)),
        };
        assert_eq!(block_on(f), "done");
    }
}
