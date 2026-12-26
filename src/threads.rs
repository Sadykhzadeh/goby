//! The audio threads from opening to end, one for each device. A driver can take seconds to
//! open a device, and some never answer at all, so every wait here has a limit, and a thread
//! that misses it is let go. Nothing here calls Windows, so any machine can test the rules.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::lang::tr;

/// Bluetooth headsets can take several seconds to open.
const ANSWER_WITHIN: Duration = Duration::from_secs(8);

/// Where one thread has got to.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Opening,
    Running,
    /// Still not done after all the time it was given: nobody waits for it any more.
    Late,
    Ended,
}

struct State {
    stages: Vec<Stage>,
    /// Why the first device that did not open did not.
    error: Option<String>,
    /// Counts the threads' answers.
    answers: usize,
}

/// Threads that start and stop together. What they share belongs to them alone, so one that was
/// let go and wakes up later changes nothing for those that came after.
struct Crew {
    devices: Vec<String>,
    stop: AtomicBool,
    /// A device went away after it had opened.
    failed: AtomicBool,
    state: Mutex<State>,
    changed: Condvar,
}

impl Crew {
    fn new(devices: Vec<String>) -> Crew {
        let state = State { stages: vec![Stage::Opening; devices.len()], error: None, answers: 0 };
        let (stop, failed) = (AtomicBool::new(false), AtomicBool::new(false));
        Crew { devices, stop, failed, state: Mutex::new(state), changed: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn answer(&self, thread: usize, stage: Stage, error: Option<String>) {
        let mut state = self.state();
        if let Some(e) = error {
            if state.stages[thread] == Stage::Running {
                self.failed.store(true, Relaxed);
            } else {
                state.error.get_or_insert(e);
            }
        }
        state.stages[thread] = stage;
        state.answers += 1;
        self.changed.notify_all();
    }

    /// Waits until `done`, giving each next answer up to `within`; the threads it was still
    /// waiting for then are late.
    fn wait(&self, within: Duration, waits_for: &[Stage], done: impl Fn(&State) -> bool) -> MutexGuard<'_, State> {
        let mut state = self.state();
        let (mut seen, mut deadline) = (state.answers, Instant::now() + within);
        while !done(&state) {
            if state.answers != seen {
                (seen, deadline) = (state.answers, Instant::now() + within);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                for stage in state.stages.iter_mut().filter(|s| waits_for.contains(s)) {
                    *stage = Stage::Late;
                }
                break;
            }
            state = self.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        state
    }

    /// Waits for every device to open, or for the first that does not.
    fn opened(&self, within: Duration) -> Result<(), String> {
        let done = |s: &State| s.error.is_some() || !s.stages.contains(&Stage::Opening);
        let mut state = self.wait(within, &[Stage::Opening], done);
        match state.error.take() {
            Some(e) => Err(e),
            None if state.stages.contains(&Stage::Late) => Err(tr!("error.no_answer").into()),
            None => Ok(()),
        }
    }

    /// Stops the threads and waits until they have released their devices, all but the late ones.
    fn end(&self, within: Duration) {
        self.stop.store(true, Relaxed);
        let done = |s: &State| s.stages.iter().all(|s| matches!(s, Stage::Late | Stage::Ended));
        drop(self.wait(within, &[Stage::Opening, Stage::Running], done));
    }

    fn ended(&self) -> bool {
        self.state().stages.iter().all(|s| *s == Stage::Ended)
    }

    /// Whether a thread of this crew still has to do with `device`.
    fn holds(&self, device: &str) -> bool {
        self.devices.iter().zip(&self.state().stages).any(|(d, s)| d == device && *s != Stage::Ended)
    }
}

/// How an audio thread hears from the rest and answers.
pub struct Post {
    crew: Arc<Crew>,
    thread: usize,
}

impl Post {
    /// Time to end. Ask before the device starts and before anything shared is written: the
    /// answer to a device that took too long to open is that nobody needs it any more.
    pub fn stopping(&self) -> bool {
        self.crew.stop.load(Relaxed)
    }

    /// The device is open and plays.
    pub fn running(&self) {
        self.crew.answer(self.thread, Stage::Running, None);
    }
}

/// Opens a device, says so through `Post`, and serves it until told to stop. The device is
/// released when this returns.
pub type Job = Box<dyn FnOnce(&Post) -> Result<(), String> + Send>;

/// The place of one crew: the next is let in when the last is out, or was let go.
pub struct Slot {
    within: Duration,
    crew: Option<Arc<Crew>>,
    let_go: Vec<Arc<Crew>>,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot { within: ANSWER_WITHIN, crew: None, let_go: Vec::new() }
    }
}

impl Slot {
    /// Runs each job on a thread of its own, named by the device it opens, once all have opened.
    /// A device whose driver still owes an answer is not asked again, so that trying again does
    /// not pile up threads.
    pub fn start(&mut self, jobs: Vec<(String, Job)>) -> Result<(), String> {
        self.stop();
        self.let_go.retain(|c| !c.ended());
        if jobs.iter().any(|(device, _)| self.let_go.iter().any(|c| c.holds(device))) {
            return Err(tr!("error.no_answer").into());
        }
        let (devices, jobs): (Vec<String>, Vec<Job>) = jobs.into_iter().unzip();
        let crew = Arc::new(Crew::new(devices));
        self.crew = Some(crew.clone());
        for (thread, job) in jobs.into_iter().enumerate() {
            let post = Post { crew: crew.clone(), thread };
            crate::spawn(Box::new(move || {
                let error = job(&post).err();
                post.crew.answer(thread, Stage::Ended, error);
            }));
        }
        let opened = crew.opened(self.within);
        if opened.is_err() {
            self.stop();
        }
        opened
    }

    /// Returns when the devices are released, but for those that do not answer.
    pub fn stop(&mut self) {
        if let Some(crew) = self.crew.take() {
            crew.end(self.within);
            self.let_go.push(crew);
        }
    }

    pub fn running(&self) -> bool {
        self.crew.is_some()
    }

    /// A device went away after it had opened.
    pub fn failed(&self) -> bool {
        self.crew.as_ref().is_some_and(|c| c.failed.load(Relaxed))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const MS: Duration = Duration::from_millis(1);

    fn slot(within: Duration) -> Slot {
        Slot { within, crew: None, let_go: Vec::new() }
    }

    fn job(device: &str, job: impl FnOnce(&Post) -> Result<(), String> + Send + 'static) -> (String, Job) {
        (device.into(), Box::new(job))
    }

    /// A device that opens after `opens` and is served until it is stopped.
    fn device(name: &str, opens: Duration) -> (String, Job) {
        job(name, move |post| {
            std::thread::sleep(opens);
            post.running();
            while !post.stopping() {
                std::thread::sleep(MS);
            }
            Ok(())
        })
    }

    fn eventually(what: &str, done: impl Fn() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(MS);
        }
    }

    #[test]
    fn a_device_that_never_answers_is_let_go_and_not_asked_again_until_it_does() {
        let answer = Arc::new(AtomicBool::new(false));
        let (asked, wanted) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let stuck = || {
            let (answer, asked, wanted) = (answer.clone(), asked.clone(), wanted.clone());
            job("stuck", move |post| {
                asked.fetch_add(1, Relaxed);
                while !answer.load(Relaxed) {
                    std::thread::sleep(MS);
                }
                if !post.stopping() {
                    wanted.fetch_add(1, Relaxed);
                    post.running();
                }
                Ok(())
            })
        };
        let mut slot = slot(100 * MS);
        let no_answer = Err(tr!("error.no_answer").to_string());
        // The driver hangs until the end of this test, and the start comes back all the same.
        assert_eq!(slot.start(vec![device("cable", MS), stuck()]), no_answer);
        assert!(!slot.running());
        for _ in 0..5 {
            assert_eq!(slot.start(vec![device("cable", MS), stuck()]), no_answer);
        }
        assert_eq!(asked.load(Relaxed), 1, "every try left a thread behind");
        assert_eq!(slot.start(vec![device("cable", MS), device("other", MS)]), Ok(()), "another device can be used");
        // It wakes up while the others run, and leaves them alone.
        answer.store(true, Relaxed);
        eventually("the late thread ends", || slot.let_go.iter().all(|c| c.ended()));
        assert_eq!(wanted.load(Relaxed), 0, "nobody needs it any more");
        assert!(slot.running() && !slot.failed());
        assert_eq!(slot.start(vec![device("cable", MS), stuck()]), Ok(()), "it answers again");
        assert_eq!((asked.load(Relaxed), wanted.load(Relaxed)), (2, 1));
    }

    #[test]
    fn each_answer_gives_the_next_device_the_full_wait() {
        // Three answers 300 ms apart: over the 600 ms allowed in total, within it each time.
        let slow = [("a", 300), ("b", 600), ("c", 900)].map(|(name, ms)| device(name, ms * MS));
        assert_eq!(slot(600 * MS).start(slow.into()), Ok(()));
    }

    #[test]
    fn a_stop_returns_when_every_thread_has_released_its_device() {
        let released = Arc::new(AtomicUsize::new(0));
        let slow = |name: &str| {
            let released = released.clone();
            job(name, move |post| {
                post.running();
                while !post.stopping() {
                    std::thread::sleep(MS);
                }
                std::thread::sleep(50 * MS);
                released.fetch_add(1, Relaxed);
                Ok(())
            })
        };
        let mut slot = slot(ANSWER_WITHIN);
        slot.start(vec![slow("mic"), slow("cable")]).unwrap();
        slot.stop();
        assert_eq!(released.load(Relaxed), 2);
        slot.start(vec![slow("mic"), slow("cable")]).unwrap();
        slot.start(vec![device("mic", MS)]).unwrap();
        assert_eq!(released.load(Relaxed), 4, "opened again while still in use");
        slot.start(vec![slow("mic")]).unwrap();
        drop(slot);
        assert_eq!(released.load(Relaxed), 5);
    }

    #[test]
    fn a_device_that_does_not_open_ends_the_others_and_says_why() {
        let released = Arc::new(AtomicBool::new(false));
        let out = released.clone();
        // Slower than the error, but in time: it is waited for rather than let go.
        let slow = job("headset", move |post| {
            std::thread::sleep(100 * MS);
            assert!(post.stopping());
            out.store(true, Relaxed);
            Ok(())
        });
        let mut slot = slot(ANSWER_WITHIN);
        assert_eq!(slot.start(vec![slow, job("mic", |_| Err("in use".into()))]), Err("in use".into()));
        assert!(released.load(Relaxed));
        assert!(!slot.running() && !slot.failed());
    }

    #[test]
    fn a_device_lost_after_it_opened_is_flagged_until_the_next_start() {
        let lost = job("mic", |post| {
            post.running();
            Err("unplugged".into())
        });
        let mut slot = slot(ANSWER_WITHIN);
        assert_eq!(slot.start(vec![device("cable", MS), lost]), Ok(()));
        eventually("the loss is flagged", || slot.failed());
        slot.stop();
        assert!(!slot.failed());
        assert_eq!(slot.start(vec![device("cable", MS)]), Ok(()));
        assert!(!slot.failed());
    }
}
