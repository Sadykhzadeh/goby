//! The audio threads from opening to end, one for each device. A driver can take seconds to
//! open a device, and some never answer at all, so starting does not wait for them: `start`
//! returns at once and `started` says how it went, each wait has a limit, and a thread that
//! misses it is let go. Nothing here calls Windows, so any machine can test the rules.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::lang::tr;

/// Bluetooth headsets can take several seconds to open.
const ANSWER_WITHIN: Duration = Duration::from_secs(8);

/// Stops waiting for the threads that are still at `stage`.
fn give_up(stages: &mut [Stage], stage: Stage) {
    for at in stages.iter_mut().filter(|s| **s == stage) {
        *at = Stage::Late;
    }
}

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
    /// Why the first device Goby needs and did not get did not open.
    error: Option<String>,
    /// That the voice does not reach every device Goby can do without.
    spare_lost: bool,
    /// Counts the threads' answers.
    answers: usize,
    /// When the devices still opening run out of time; each answer puts it off again.
    deadline: Instant,
}

/// Threads that start and stop together. What they share belongs to them alone, so one that was
/// let go and wakes up later changes nothing for those that came after.
struct Crew {
    devices: Vec<String>,
    /// Whether Goby needs each thread's device, by thread.
    needed: Vec<bool>,
    /// How long each next answer is given.
    within: Duration,
    stop: AtomicBool,
    /// Threads nobody waits for any more, by thread: their crew may run on without them.
    late: Vec<AtomicBool>,
    /// A device Goby needs went away after it had opened.
    failed: AtomicBool,
    state: Mutex<State>,
    changed: Condvar,
}

impl Crew {
    fn new(devices: Vec<String>, needed: Vec<bool>, within: Duration) -> Crew {
        let stages = vec![Stage::Opening; devices.len()];
        let state = State { stages, error: None, spare_lost: false, answers: 0, deadline: Instant::now() + within };
        let (stop, failed) = (AtomicBool::new(false), AtomicBool::new(false));
        let late = needed.iter().map(|_| AtomicBool::new(false)).collect();
        Crew { devices, needed, within, stop, late, failed, state: Mutex::new(state), changed: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn answer(&self, thread: usize, stage: Stage, error: Option<String>) {
        let mut state = self.state();
        if let Some(e) = error {
            if !self.needed[thread] {
                state.spare_lost = true;
            } else if state.stages[thread] == Stage::Running {
                self.failed.store(true, Relaxed);
            } else {
                state.error.get_or_insert(e);
            }
        }
        state.stages[thread] = stage;
        state.answers += 1;
        state.deadline = Instant::now() + self.within;
        self.changed.notify_all();
    }

    /// How the start went, without waiting: None while a device is still opening and has time
    /// left. One Goby can do without is given that time too, so that it is let go rather than
    /// left behind, but it never fails the start.
    fn started(&self) -> Option<Result<(), String>> {
        let mut state = self.state();
        if let Some(e) = &state.error {
            return Some(Err(e.clone()));
        }
        if state.stages.contains(&Stage::Opening) {
            if Instant::now() < state.deadline {
                return None;
            }
            for (let_go, stage) in self.late.iter().zip(&state.stages) {
                let_go.store(*stage == Stage::Opening, Relaxed);
            }
            give_up(&mut state.stages, Stage::Opening);
        }
        let late = |needed: bool| self.needed.iter().zip(&state.stages).any(|(n, s)| *n == needed && *s == Stage::Late);
        let (needed_late, spare_late) = (late(true), late(false));
        state.spare_lost |= spare_late;
        if needed_late { Some(Err(tr!("error.no_answer").into())) } else { Some(Ok(())) }
    }

    /// Stops the threads and waits until they have released their devices, giving each next
    /// answer the full time again; those that miss it are let go.
    fn end(&self) {
        self.stop.store(true, Relaxed);
        let mut state = self.state();
        state.deadline = Instant::now() + self.within;
        while state.stages.iter().any(|s| matches!(s, Stage::Opening | Stage::Running)) {
            let left = state.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                give_up(&mut state.stages, Stage::Opening);
                give_up(&mut state.stages, Stage::Running);
                break;
            }
            state = self.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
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
        self.crew.stop.load(Relaxed) || self.crew.late[self.thread].load(Relaxed)
    }

    /// The device is open and plays.
    pub fn running(&self) {
        self.crew.answer(self.thread, Stage::Running, None);
    }
}

/// Opens a device, says so through `Post`, and serves it until told to stop. The device is
/// released when this returns.
pub type Job = Box<dyn FnOnce(&Post) -> Result<(), String> + Send>;

/// One device to serve.
pub struct Task {
    /// Which device, so that two crews never hold the same one.
    pub device: String,
    /// Goby needs it: without the microphone or the output the programs listen to there is no
    /// voice at all, so a device like that fails the start and stops everything when it is lost.
    /// The outputs you hear yourself on are not needed, and the voice goes on without them.
    pub needed: bool,
    pub job: Job,
}

/// The place of one crew: the next is let in when the last is out, or was let go.
pub struct Slot {
    within: Duration,
    crew: Option<Arc<Crew>>,
    let_go: Vec<Arc<Crew>>,
    /// The crew's start has been reported, so `started` has nothing left to say.
    told: bool,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot { within: ANSWER_WITHIN, crew: None, let_go: Vec::new(), told: false }
    }
}

impl Slot {
    /// Puts each task on a thread of its own and returns at once: opening a device can take
    /// seconds, and `started` says how it went. A device whose driver still owes an answer is
    /// not asked again, so that trying again does not pile up threads; the start fails when
    /// Goby needs that device and goes without it when it does not.
    pub fn start(&mut self, mut tasks: Vec<Task>) {
        self.stop();
        self.told = false;
        self.let_go.retain(|c| !c.ended());
        let held = |device: &str| self.let_go.iter().any(|c| c.holds(device));
        let (mut needed_held, mut spare_held) = (false, false);
        tasks.retain(|t| {
            if !held(&t.device) {
                return true;
            }
            if t.needed {
                needed_held = true
            } else {
                spare_held = true
            }
            false
        });
        let devices = tasks.iter().map(|t| t.device.clone()).collect();
        let needed = tasks.iter().map(|t| t.needed).collect();
        let crew = Arc::new(Crew::new(devices, needed, self.within));
        {
            let mut state = crew.state();
            state.spare_lost = spare_held;
            if needed_held {
                state.error = Some(tr!("error.no_answer").into());
            }
        }
        self.crew = Some(crew.clone());
        for (thread, task) in tasks.into_iter().enumerate() {
            let post = Post { crew: crew.clone(), thread };
            crate::spawn(Box::new(move || {
                let error = (task.job)(&post).err();
                post.crew.answer(thread, Stage::Ended, error);
            }));
        }
    }

    /// How the start went, once: None while the devices are still opening, and None again
    /// after the answer has been given, until the next start. An answer of trouble releases
    /// the devices Goby did get, so that it holds nothing while it waits to try again.
    pub fn started(&mut self) -> Option<Result<(), String>> {
        let answer = self.crew.as_ref().filter(|_| !self.told)?.started()?;
        self.told = true;
        if answer.is_err() {
            self.stop();
        }
        Some(answer)
    }

    /// Returns when the devices are released, but for those that do not answer.
    pub fn stop(&mut self) {
        if let Some(crew) = self.crew.take() {
            crew.end();
            self.let_go.push(crew);
        }
    }

    pub fn running(&self) -> bool {
        self.crew.is_some()
    }

    /// A device Goby needs went away after it had opened.
    pub fn failed(&self) -> bool {
        self.crew.as_ref().is_some_and(|c| c.failed.load(Relaxed))
    }

    /// The voice does not reach a device Goby can do without, such as the output you hear
    /// yourself on. Forgotten at the next start, which tries it again.
    pub fn spare_lost(&self) -> bool {
        self.crew.as_ref().is_some_and(|c| c.state().spare_lost)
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
        Slot { within, crew: None, let_go: Vec::new(), told: false }
    }

    /// Starts and then asks for the answer the way the window does, a frame at a time.
    fn open(slot: &mut Slot, tasks: Vec<Task>) -> Result<(), String> {
        slot.start(tasks);
        loop {
            match slot.started() {
                Some(answer) => return answer,
                None => std::thread::sleep(MS),
            }
        }
    }

    fn job(device: &str, job: impl FnOnce(&Post) -> Result<(), String> + Send + 'static) -> Task {
        Task { device: device.into(), needed: true, job: Box::new(job) }
    }

    /// The same, for an output Goby can do without, as the one you hear yourself on.
    fn spare(device: &str, work: impl FnOnce(&Post) -> Result<(), String> + Send + 'static) -> Task {
        Task { needed: false, ..job(device, work) }
    }

    /// A device that opens after `opens` and is served until it is stopped.
    fn device(name: &str, opens: Duration) -> Task {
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
        assert_eq!(open(&mut slot, vec![device("cable", MS), stuck()]), no_answer);
        assert!(!slot.running());
        for _ in 0..5 {
            assert_eq!(open(&mut slot, vec![device("cable", MS), stuck()]), no_answer);
        }
        assert_eq!(asked.load(Relaxed), 1, "every try left a thread behind");
        assert_eq!(
            open(&mut slot, vec![device("cable", MS), device("other", MS)]),
            Ok(()),
            "another device can be used"
        );
        // It wakes up while the others run, and leaves them alone.
        answer.store(true, Relaxed);
        eventually("the late thread ends", || slot.let_go.iter().all(|c| c.ended()));
        assert_eq!(wanted.load(Relaxed), 0, "nobody needs it any more");
        assert!(slot.running() && !slot.failed());
        assert_eq!(open(&mut slot, vec![device("cable", MS), stuck()]), Ok(()), "it answers again");
        assert_eq!((asked.load(Relaxed), wanted.load(Relaxed)), (2, 1));
    }

    #[test]
    fn a_start_hands_back_the_thread_it_was_asked_on_before_the_devices_open() {
        let mut slot = slot(ANSWER_WITHIN);
        let t = Instant::now();
        slot.start(vec![device("cable", 300 * MS), device("mic", 300 * MS)]);
        assert!(t.elapsed() < 100 * MS, "the start waited {:?} for the devices", t.elapsed());
        assert_eq!(slot.started(), None, "nothing has opened yet");
        let answer = loop {
            match slot.started() {
                Some(answer) => break answer,
                None => std::thread::sleep(MS),
            }
        };
        assert_eq!(answer, Ok(()));
        assert!(t.elapsed() >= 300 * MS, "it cannot have been open before the devices were");
        assert_eq!(slot.started(), None, "the answer is given once");
        assert!(slot.running() && !slot.failed());
    }

    #[test]
    fn each_answer_gives_the_next_device_the_full_wait() {
        // Three answers 300 ms apart: over the 600 ms allowed in total, within it each time.
        let slow = [("a", 300), ("b", 600), ("c", 900)].map(|(name, ms)| device(name, ms * MS));
        assert_eq!(open(&mut slot(600 * MS), slow.into()), Ok(()));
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
        open(&mut slot, vec![slow("mic"), slow("cable")]).unwrap();
        slot.stop();
        assert_eq!(released.load(Relaxed), 2);
        open(&mut slot, vec![slow("mic"), slow("cable")]).unwrap();
        open(&mut slot, vec![device("mic", MS)]).unwrap();
        assert_eq!(released.load(Relaxed), 4, "opened again while still in use");
        open(&mut slot, vec![slow("mic")]).unwrap();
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
        assert_eq!(open(&mut slot, vec![slow, job("mic", |_| Err("in use".into()))]), Err("in use".into()));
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
        assert_eq!(open(&mut slot, vec![device("cable", MS), lost]), Ok(()));
        eventually("the loss is flagged", || slot.failed());
        slot.stop();
        assert!(!slot.failed());
        assert_eq!(open(&mut slot, vec![device("cable", MS)]), Ok(()));
        assert!(!slot.failed());
    }

    #[test]
    fn an_output_goby_can_do_without_never_stops_the_voice() {
        let mut slot = slot(100 * MS);
        // Refused outright, as headphones another program holds exclusively.
        assert_eq!(open(&mut slot, vec![device("cable", MS), spare("phones", |_| Err("in use".into()))]), Ok(()));
        assert!(slot.running() && !slot.failed());
        eventually("the headphones are given up on", || slot.spare_lost());

        // Lost after it opened, as headphones that are unplugged.
        let lost = spare("phones", |post| {
            post.running();
            Err("unplugged".into())
        });
        assert_eq!(open(&mut slot, vec![device("cable", MS), lost]), Ok(()));
        eventually("the loss is noticed", || slot.spare_lost());
        assert!(slot.running() && !slot.failed(), "the cable plays on");

        // A start with working headphones forgets it.
        assert_eq!(open(&mut slot, vec![device("cable", MS), device("phones", MS)]), Ok(()));
        assert!(!slot.spare_lost() && !slot.failed());
    }

    #[test]
    fn headphones_that_open_too_late_are_not_played_on() {
        let (answered, played) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (done, heard) = (answered.clone(), played.clone());
        let late = spare("phones", move |post| {
            std::thread::sleep(400 * MS);
            heard.store(!post.stopping(), Relaxed);
            done.store(true, Relaxed);
            Ok(())
        });
        let mut slot = slot(100 * MS);
        assert_eq!(open(&mut slot, vec![device("cable", MS), late]), Ok(()));
        eventually("the headphones answer", || answered.load(Relaxed));
        assert!(!played.load(Relaxed), "played on after the window said it could not");
        assert!(slot.running() && !slot.failed() && slot.spare_lost(), "the cable plays on");
    }

    #[test]
    fn a_driver_that_hangs_on_the_headphones_still_leaves_the_voice_running() {
        let (asked, answer) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let stuck = || {
            let (asked, answer) = (asked.clone(), answer.clone());
            spare("phones", move |_| {
                asked.fetch_add(1, Relaxed);
                while !answer.load(Relaxed) {
                    std::thread::sleep(MS);
                }
                Ok(())
            })
        };
        let mut slot = slot(100 * MS);
        assert_eq!(open(&mut slot, vec![device("cable", MS), stuck()]), Ok(()), "the cable runs all the same");
        assert!(slot.running() && !slot.failed() && slot.spare_lost());
        // Still held by the thread that was let go, so it is left out rather than asked again.
        assert_eq!(open(&mut slot, vec![device("cable", MS), stuck()]), Ok(()));
        assert!(slot.running() && !slot.failed() && slot.spare_lost());
        assert_eq!(asked.load(Relaxed), 1, "the hung driver was asked again");
        // It wakes up at last; the headphones can then be used again.
        answer.store(true, Relaxed);
        eventually("the late thread ends", || slot.let_go.iter().all(|c| c.ended()));
        assert_eq!(open(&mut slot, vec![device("cable", MS), device("phones", MS)]), Ok(()));
        assert!(!slot.spare_lost());
    }
}
