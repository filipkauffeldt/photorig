use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

struct Slot<Request> {
    waiting: Mutex<Waiting<Request>>,
    arrived: Condvar,
    went_idle: Condvar,
    serve: Box<dyn Fn(Request) + Send + Sync>,
}

struct Waiting<Request> {
    latest: Option<Request>,
    serving: bool,
    shutting_down: bool,
}

impl<Request> Waiting<Request> {
    fn has_work_left(&self) -> bool {
        self.latest.is_some() || self.serving
    }
}

pub(crate) struct LatestRequestWorker<Request> {
    thread_name: &'static str,
    slot: Arc<Slot<Request>>,
    thread_started: bool,
}

impl<Request: Send + 'static> LatestRequestWorker<Request> {
    pub(crate) fn new(
        thread_name: &'static str,
        serve: impl Fn(Request) + Send + Sync + 'static,
    ) -> Self {
        let slot = Slot {
            waiting: Mutex::new(Waiting {
                latest: None,
                serving: false,
                shutting_down: false,
            }),
            arrived: Condvar::new(),
            went_idle: Condvar::new(),
            serve: Box::new(serve),
        };
        Self {
            thread_name,
            slot: Arc::new(slot),
            thread_started: false,
        }
    }

    pub(crate) fn request(&mut self, request: Request) -> std::io::Result<()> {
        self.start_the_thread_once()?;
        lock(&self.slot.waiting).latest = Some(request);
        self.slot.arrived.notify_one();
        Ok(())
    }

    pub(crate) fn wait_until_idle(&self) {
        let _idle = self
            .slot
            .went_idle
            .wait_while(lock(&self.slot.waiting), |waiting| waiting.has_work_left())
            .unwrap_or_else(PoisonError::into_inner);
    }

    fn start_the_thread_once(&mut self) -> std::io::Result<()> {
        if self.thread_started {
            return Ok(());
        }
        let slot = self.slot.clone();
        std::thread::Builder::new()
            .name(self.thread_name.into())
            .spawn(move || serve_until_shut_down(&slot))?;
        self.thread_started = true;
        Ok(())
    }
}

impl<Request> Drop for LatestRequestWorker<Request> {
    fn drop(&mut self) {
        lock(&self.slot.waiting).shutting_down = true;
        self.slot.arrived.notify_all();
    }
}

fn serve_until_shut_down<Request>(slot: &Slot<Request>) {
    while let Some(request) = wait_for_the_latest_request(slot) {
        // Serving touches no guarded worker state, so a panic leaves the next request safe to serve.
        let _ = catch_unwind(AssertUnwindSafe(|| (slot.serve)(request)));
        mark_idle(slot);
    }
}

fn mark_idle<Request>(slot: &Slot<Request>) {
    lock(&slot.waiting).serving = false;
    slot.went_idle.notify_all();
}

fn wait_for_the_latest_request<Request>(slot: &Slot<Request>) -> Option<Request> {
    let mut waiting = slot
        .arrived
        .wait_while(lock(&slot.waiting), |waiting| {
            waiting.latest.is_none() && !waiting.shutting_down
        })
        .unwrap_or_else(PoisonError::into_inner);
    let latest = match waiting.shutting_down {
        true => None,
        false => waiting.latest.take(),
    };
    waiting.serving = latest.is_some();
    latest
}

fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(30);

    #[test]
    fn serves_a_request_on_its_own_thread() {
        let (served, results) = mpsc::channel();
        let mut worker = LatestRequestWorker::new("test-worker", move |request: u32| {
            served
                .send((request, std::thread::current().name().map(str::to_owned)))
                .unwrap();
        });

        worker.request(7).unwrap();

        let (request, thread_name) = results.recv_timeout(PATIENCE).unwrap();
        assert_eq!(request, 7);
        assert_eq!(thread_name.as_deref(), Some("test-worker"));
    }

    #[test]
    fn a_request_made_while_the_worker_is_busy_replaces_the_one_already_waiting() {
        let (started, busy) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let (served, results) = mpsc::channel();
        let mut worker = LatestRequestWorker::new("test-worker", move |request: u32| {
            started.send(request).unwrap();
            lock(&released).recv_timeout(PATIENCE).ok();
            served.send(request).unwrap();
        });
        worker.request(1).unwrap();
        assert_eq!(busy.recv_timeout(PATIENCE).unwrap(), 1);

        worker.request(2).unwrap();
        worker.request(3).unwrap();
        release.send(()).unwrap();
        release.send(()).unwrap();

        let served_requests: Vec<u32> = (0..2)
            .map(|_| results.recv_timeout(PATIENCE).unwrap())
            .collect();
        assert_eq!(served_requests, vec![1, 3]);
        assert!(results.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn the_thread_ends_when_the_worker_is_dropped() {
        let marker = Arc::new(());
        let held_by_the_worker = marker.clone();
        let (served, results) = mpsc::channel();
        let mut worker = LatestRequestWorker::new("test-worker", move |request: u32| {
            let _held = &held_by_the_worker;
            served.send(request).unwrap();
        });
        worker.request(1).unwrap();
        results.recv_timeout(PATIENCE).unwrap();

        drop(worker);

        let give_up = Instant::now() + PATIENCE;
        while Arc::strong_count(&marker) > 1 && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(Arc::strong_count(&marker), 1);
    }

    #[test]
    fn a_request_still_waiting_when_the_worker_is_dropped_is_not_served() {
        let (started, busy) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let (served, results) = mpsc::channel();
        let mut worker = LatestRequestWorker::new("test-worker", move |request: u32| {
            started.send(request).unwrap();
            lock(&released).recv_timeout(PATIENCE).ok();
            served.send(request).unwrap();
        });
        worker.request(1).unwrap();
        busy.recv_timeout(PATIENCE).unwrap();
        worker.request(2).unwrap();

        drop(worker);
        release.send(()).unwrap();

        assert_eq!(results.recv_timeout(PATIENCE).unwrap(), 1);
        assert!(results.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn waiting_until_idle_returns_once_the_latest_request_is_served() {
        let (served, results) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let mut worker = LatestRequestWorker::new("test-worker", move |request: u32| {
            lock(&released).recv_timeout(PATIENCE).ok();
            served.send(request).unwrap();
        });
        worker.request(1).unwrap();
        worker.request(2).unwrap();
        release.send(()).unwrap();
        release.send(()).unwrap();

        worker.wait_until_idle();

        let served_requests: Vec<u32> = results.try_iter().collect();
        assert_eq!(served_requests.last(), Some(&2));
    }

    #[test]
    fn waiting_until_idle_returns_at_once_when_nothing_was_requested() {
        let worker = LatestRequestWorker::new("test-worker", |_: u32| {});

        worker.wait_until_idle();
    }

    #[test]
    fn a_request_that_panics_does_not_stop_the_next_one() {
        let (started, serving) = mpsc::channel();
        let (served, results) = mpsc::channel();
        let mut worker = LatestRequestWorker::new("test-worker", move |request: u32| {
            started.send(request).unwrap();
            if request == 1 {
                panic!("serving failed");
            }
            served.send(request).unwrap();
        });
        worker.request(1).unwrap();
        assert_eq!(serving.recv_timeout(PATIENCE).unwrap(), 1);
        worker.wait_until_idle();
        worker.request(2).unwrap();

        assert_eq!(results.recv_timeout(PATIENCE).unwrap(), 2);
        worker.wait_until_idle();
    }
}
