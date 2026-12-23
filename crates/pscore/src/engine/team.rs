//! How the threads of a run in time windows agree on the next window and exchange messages.
//! `docs/verification/TimeWindows.tla` is a model of this.
//!
//! After each window every thread hands over the messages for the others and then
//! [arrives](Team::arrive). The last one to arrive picks the next window. There is no second
//! barrier between putting messages into the [`Mail`] and taking them out, so that has two
//! sides: a window fills one while the messages of the window before are taken from the other.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// How often a thread looks for the others before it sleeps, about 0.2 ms. Waking up takes as long
/// as a window.
const SPINS: u32 = if cfg!(miri) { 10 } else { 20_000 };

/// A window without events, after the last one.
pub const NEVER: i64 = i64::MAX;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a thread has done in a window. The same reports lead to the same decisions in every run.
#[derive(Clone, Copy)]
pub struct Report {
    /// No event is due in a window before this one.
    pub next: i64,
    pub events: usize,
    /// The most events of one part.
    pub most: usize,
    pub failed: bool,
}

impl Report {
    pub const EMPTY: Report = Report { next: NEVER, events: 0, most: 0, failed: false };

    pub fn add(&mut self, other: Report) {
        self.next = self.next.min(other.next);
        self.events += other.events;
        self.most = self.most.max(other.most);
        self.failed |= other.failed;
    }
}

/// Into how many parts to split the nodes, and whether threads are worth starting. Nothing here
/// changes results.
#[derive(Clone)]
pub struct Plan {
    /// The most parts.
    threads: usize,
    /// A part needs this many events per window to be worth a thread.
    min_events: f64,
    pub parts: usize,
    /// Sums over the last windows, where older ones count less. `span` includes windows without
    /// events.
    windows: f64,
    events: f64,
    most: f64,
    span: f64,
    last: i64,
    /// How many events to run before the nodes are split anew. Grows each time, because that
    /// takes longer than running the events.
    settle: usize,
    splits: u32,
}

/// Threads are started for this many windows of `min_events` for each of them, or more.
const WORTH: f64 = 16.0;

impl Plan {
    pub fn new(threads: usize, min_events: f64) -> Self {
        Plan {
            threads,
            min_events,
            parts: 1,
            windows: 0.0,
            events: 0.0,
            most: 0.0,
            span: 0.0,
            last: 0,
            settle: 0,
            splits: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.windows == 0.0
    }

    pub fn add(&mut self, window: i64, events: usize, most: usize) {
        const KEEP: f64 = 15.0 / 16.0;
        self.windows = self.windows * KEEP + 1.0;
        self.events = self.events * KEEP + events as f64;
        self.most = self.most * KEEP + most as f64;
        self.span = self.span * KEEP + (window - self.last).max(1) as f64;
        self.last = window;
        self.settle = self.settle.saturating_sub(events);
    }

    /// The nodes have been split into `parts` when `pending` events were due.
    pub fn split(&mut self, parts: usize, pending: usize) {
        self.parts = parts;
        self.most = self.events / parts as f64;
        self.settle = pending.saturating_mul(4 << self.splits.min(16));
        self.splits += 1;
    }

    /// Whether to use threads from `window` to `last`, and the number of parts.
    pub fn choose(&self, window: i64, last: i64) -> (bool, usize) {
        if self.threads == 1 {
            return (false, 1);
        }
        let expected = self.events / self.span * (last - window + 1) as f64;
        let wanted = self.wanted();
        let threaded = wanted > 1 && expected >= WORTH * self.min_events * wanted as f64;
        let parts = match (self.settle, threaded) {
            (0, true) => wanted,
            (0, false) => 1,
            _ => self.parts,
        };
        (threaded && parts > 1, parts)
    }

    pub fn unbalanced(&self) -> bool {
        self.settle == 0 && self.most * self.parts as f64 > 1.4 * self.events
    }

    fn wanted(&self) -> usize {
        let enough = |parts: usize| self.events >= self.min_events * parts as f64 * self.windows;
        let mut parts = self.threads;
        while parts > 1 && !enough(parts) {
            parts /= 2;
        }
        // stay with the current number while it is nearly right
        if parts < self.parts && enough(self.parts.div_ceil(2)) {
            self.parts
        } else {
            parts
        }
    }

    /// Whether to stop before `window` to go on with other parts or threads.
    fn changes(&self, threaded: bool, window: i64, last: i64) -> bool {
        if threaded {
            self.settle == 0 && (self.wanted() != self.parts || self.unbalanced())
        } else {
            self.choose(window, last) != (false, self.parts)
        }
    }
}

struct Tally {
    arrived: usize,
    report: Report,
    plan: Plan,
    asleep: usize,
    /// No events are left before the control.
    ended: bool,
    abandoned: bool,
}

/// The threads that run windows together, from one control to the next at most.
pub struct Team {
    size: usize,
    /// The last window before the control.
    last: i64,
    tally: Mutex<Tally>,
    /// Signals a new round to those who sleep.
    wake: Condvar,
    round: AtomicUsize,
    /// The window of this round, or `NEVER` to stop.
    window: AtomicI64,
}

impl Team {
    pub fn new(size: usize, window: i64, last: i64, plan: Plan) -> Self {
        Team {
            size,
            last,
            tally: Mutex::new(Tally {
                arrived: 0,
                report: Report::EMPTY,
                plan,
                asleep: 0,
                ended: false,
                abandoned: false,
            }),
            wake: Condvar::new(),
            round: AtomicUsize::new(0),
            window: AtomicI64::new(window),
        }
    }

    pub fn window(&self) -> Option<i64> {
        Some(self.window.load(Ordering::Relaxed)).filter(|&window| window != NEVER)
    }

    /// Waits for the others and returns the next window, or `None` for all of them to stop.
    pub fn arrive(&self, report: Report) -> Option<i64> {
        // cannot change before this thread has arrived, unless the team is abandoned
        let round = self.round.load(Ordering::Relaxed);
        let mut tally = lock(&self.tally);
        if tally.abandoned {
            return None;
        }
        tally.report.add(report);
        tally.arrived += 1;
        if tally.arrived == self.size {
            let next = self.next(&mut tally);
            tally.arrived = 0;
            tally.report = Report::EMPTY;
            self.start_round(tally, next);
            return self.window();
        }
        drop(tally);
        for _ in 0..SPINS {
            if self.round.load(Ordering::Acquire) != round {
                return self.window();
            }
            std::hint::spin_loop();
        }
        let mut tally = lock(&self.tally);
        tally.asleep += 1;
        while self.round.load(Ordering::Relaxed) == round {
            tally = self.wake.wait(tally).unwrap_or_else(PoisonError::into_inner);
        }
        tally.asleep -= 1;
        self.window()
    }

    fn next(&self, tally: &mut Tally) -> i64 {
        let Report { next, events, most, failed } = tally.report;
        let window = self.window.load(Ordering::Relaxed);
        tally.plan.add(window, events, most);
        // a control can split the last window, which then still has events
        tally.ended = window == self.last || next > self.last;
        if failed || tally.ended || tally.plan.changes(self.size > 1, next, self.last) {
            NEVER
        } else {
            next
        }
    }

    fn start_round(&self, tally: MutexGuard<Tally>, window: i64) {
        self.window.store(window, Ordering::Relaxed);
        self.round.fetch_add(1, Ordering::Release);
        if tally.asleep > 0 {
            self.wake.notify_all();
        }
    }

    /// Stops the others, who would wait forever for a thread that does not come.
    pub fn abandon(&self) {
        let mut tally = lock(&self.tally);
        tally.abandoned = true;
        self.start_round(tally, NEVER);
    }

    /// Abandons the team if the thread panics before the guard is dropped.
    pub fn guard(&self) -> impl Drop + '_ {
        struct Guard<'a>(&'a Team);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.abandon();
                }
            }
        }
        Guard(self)
    }

    /// The plan, and whether all windows have run.
    pub fn into_plan(self) -> (Plan, bool) {
        let tally = self.tally.into_inner().unwrap_or_else(PoisonError::into_inner);
        (tally.plan, tally.ended)
    }
}

/// A box for each side, receiver and sender.
pub struct Mail<T> {
    parts: usize,
    boxes: Vec<Mutex<Vec<T>>>,
}

impl<T> Mail<T> {
    pub fn new(parts: usize) -> Self {
        let boxes = if parts == 1 { 0 } else { 2 * parts * parts };
        Mail { parts, boxes: (0..boxes).map(|_| Mutex::default()).collect() }
    }

    /// Swaps the messages from one part to the others with the empty buffers in the boxes.
    pub fn put(&self, side: usize, from: usize, out: &mut [Vec<T>]) {
        for (to, out) in out.iter_mut().enumerate() {
            if !out.is_empty() {
                let mut taken = lock(&self.boxes[(side * self.parts + to) * self.parts + from]);
                debug_assert!(taken.is_empty(), "messages left behind");
                std::mem::swap(&mut *taken, out);
            }
        }
    }

    pub fn take(&self, side: usize, to: usize, mut receive: impl FnMut(T)) {
        if self.parts > 1 {
            let first = (side * self.parts + to) * self.parts;
            for from in &self.boxes[first..first + self.parts] {
                lock(from).drain(..).for_each(&mut receive);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    fn team(size: usize, last: i64) -> Team {
        let mut plan = Plan::new(size, 0.0);
        plan.split(size, usize::MAX);
        Team::new(size, 0, last, plan)
    }

    /// Every part sends its window to every part, also itself, for the window after it.
    #[test]
    fn all_mail_arrives_before_the_next_window() {
        const LAST: i64 = if cfg!(miri) { 40 } else { 5_000 };
        for size in [1, 2, 3, 8] {
            let (team, mail) = (team(size, LAST), Mail::new(size));
            thread::scope(|scope| {
                for part in 0..size {
                    let (team, mail) = (&team, &mail);
                    scope.spawn(move || {
                        let mut out = vec![Vec::new(); size];
                        let mut side = 0;
                        let mut expected = 0;
                        while let Some(window) = (expected <= LAST).then(|| team.window()).flatten() {
                            assert_eq!(window, expected);
                            let mut received = Vec::new();
                            mail.take(side ^ 1, part, |sent: (usize, i64)| received.push(sent));
                            if window > 0 && size > 1 {
                                assert_eq!(received, Vec::from_iter((0..size).map(|from| (from, window - 1))));
                            }
                            if size > 1 {
                                out.iter_mut().for_each(|out| out.push((part, window)));
                                mail.put(side, part, &mut out);
                            }
                            if part == window as usize % 11 {
                                thread::yield_now();
                            }
                            // only one part knows of the next window
                            let next = if part == window as usize % size { window + 1 } else { NEVER };
                            let next = team.arrive(Report { next, events: 1, most: 1, failed: false });
                            expected += 1;
                            assert_eq!(next, (expected <= LAST).then_some(expected));
                            side ^= 1;
                        }
                        let mut left = 0;
                        mail.take(side ^ 1, part, |_| left += 1);
                        assert_eq!(left, if size > 1 { size } else { 0 });
                    });
                }
            });
        }
    }

    #[test]
    fn a_failure_stops_all_after_the_window() {
        let team = team(3, 100);
        thread::scope(|scope| {
            for part in 0..3 {
                let team = &team;
                scope.spawn(move || {
                    let mut windows = 0;
                    let mut window = team.window();
                    while let Some(now) = window {
                        windows += 1;
                        let failed = part == 1 && now == 7;
                        window = team.arrive(Report { next: now + 1, failed, ..Report::EMPTY });
                    }
                    assert_eq!(windows, 8);
                });
            }
        });
    }

    #[test]
    fn a_lost_thread_does_not_leave_the_others_waiting() {
        let team = team(4, 100);
        let lost = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while team.arrive(Report { next: 1, ..Report::EMPTY }).is_some() {}
                    assert!(lost.load(Ordering::Relaxed));
                    assert_eq!(team.arrive(Report::EMPTY), None);
                });
            }
            let result = scope
                .spawn(|| {
                    let _guard = team.guard();
                    lost.store(true, Ordering::Relaxed);
                    std::panic::resume_unwind(Box::new("lost"));
                })
                .join();
            assert!(result.is_err());
        });
    }

    #[test]
    fn small_windows_get_few_parts_and_threads() {
        let plan = |threads, events: usize| {
            let mut plan = Plan::new(threads, 100.0);
            (0..100).for_each(|window| plan.add(window, events, events));
            plan
        };
        assert_eq!(plan(8, 50).choose(0, 1_000_000), (false, 1));
        assert_eq!(plan(8, 250).choose(0, 1_000_000), (true, 2));
        assert_eq!(plan(8, 5_000).choose(0, 1_000_000), (true, 8));
        assert_eq!(plan(15, 5_000).choose(0, 1_000_000), (true, 15));
        assert_eq!(plan(1, 5_000).choose(0, 1_000_000), (false, 1));
        // a control follows at once
        assert_eq!(plan(8, 5_000).choose(0, 0), (false, 1));

        let mut plan = plan(8, 1_000);
        plan.split(8, 10);
        plan.add(100, 1_000, 125);
        assert_eq!(plan.choose(0, 1_000_000), (true, 8));
        (101..200).for_each(|window| plan.add(window, 450, 60));
        assert_eq!(plan.choose(0, 1_000_000), (true, 8), "nearly enough");
        assert!(!plan.unbalanced());
        (200..300).for_each(|window| plan.add(window, 450, 120));
        assert!(plan.unbalanced());
        (300..400).for_each(|window| plan.add(window, 210, 50));
        assert_eq!(plan.choose(0, 1_000_000), (true, 2));
    }
}
