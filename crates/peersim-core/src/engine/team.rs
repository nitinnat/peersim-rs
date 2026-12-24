//! How the threads of a run in time windows agree on the next window and exchange messages.
//! `docs/verification/TimeWindows.tla` is a model of this.
//!
//! After each window every thread hands over the messages for the others and then
//! [arrives](Team::arrive). The last one to arrive picks the next window. There is no second
//! barrier between putting messages into the [`Mail`] and taking them out, so that has two
//! sides: a window fills one while the messages of the window before are taken from the other.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// How often a thread looks for the others before it sleeps, about 0.2 ms. Waking up takes as long
/// as a window.
const SPINS: u32 = if cfg!(miri) { 10 } else { 20_000 };

/// A window without events, after the last one.
pub const NEVER: i64 = i64::MAX;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a thread has done in a window. The next window depends only on this, while [`Plan`] also
/// goes by the clock.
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

/// Into how many parts to split the nodes, and whether to start threads. Nothing here changes
/// results.
#[derive(Clone)]
pub struct Plan {
    /// The most parts.
    threads: usize,
    /// The nanoseconds that each more thread adds to a window.
    overhead: f64,
    /// Whether to go by the clock. Without it, every event counts as a nanosecond.
    timed: bool,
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
    /// The nanoseconds of an event on one thread.
    cost: f64,
    /// The most parts that pay for starting their threads, as of the last [`choose`](Self::choose).
    worth: usize,
    /// The most parts that have not been too slow.
    limit: usize,
    stage: Stage,
    /// Whether the threads were too slow the last time. Once can be chance, or the start of the
    /// threads.
    warned: bool,
    /// The events and nanoseconds measured in this stage, and whether with threads.
    measured: (f64, f64),
    threaded: bool,
    /// The events of the run so far, and when to measure again.
    total: f64,
    check_at: f64,
}

/// Threads can be slower than one, for example if other programs use the cores. So now and then
/// some windows run in both ways.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    /// The threads have new parts, which are not in their caches yet.
    Warmup,
    /// Measures the threads.
    Trial,
    /// Measures one thread, after the threads took these nanoseconds for an event.
    Probe(f64),
    Checked,
}

/// The nanoseconds that each more thread adds to a window, chosen by measurement.
pub const OVERHEAD: f64 = 3_000.0;

/// Starting a thread costs as much as this many times `OVERHEAD`.
const START: f64 = 32.0;

/// The nanoseconds of an event on one thread, until they are measured.
const COST: f64 = 40.0;

/// The number of threads `n` for which `work / n + n * overhead` is smallest.
fn best(work: f64, overhead: f64) -> f64 {
    (work / overhead).sqrt()
}

impl Plan {
    pub fn new(threads: usize, overhead: f64, timed: bool) -> Self {
        Plan {
            threads,
            overhead,
            timed: timed && threads > 1,
            parts: 1,
            windows: 0.0,
            events: 0.0,
            most: 0.0,
            span: 0.0,
            last: 0,
            settle: 0,
            splits: 0,
            cost: if timed { COST } else { 1.0 },
            worth: 1,
            limit: threads,
            stage: Stage::Checked,
            warned: false,
            measured: (0.0, 0.0),
            threaded: false,
            total: 0.0,
            check_at: 0.0,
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

    /// Learns from a window that took `nanos`.
    fn time(&mut self, threaded: bool, events: usize, nanos: f64) {
        self.total += events as f64;
        if self.total >= self.check_at && self.stage == Stage::Checked {
            self.limit = self.threads.min(2 * self.limit);
            self.warned = false;
            self.enter(Stage::Trial);
            return;
        }
        if self.threaded != threaded {
            self.threaded = threaded;
            self.measured = (0.0, 0.0);
        }
        self.measured.0 += events as f64;
        self.measured.1 += nanos;
        let (events, nanos) = self.measured;
        if events == 0.0 || nanos < if threaded { 7e5 } else { 3e5 } {
            return;
        }
        let pace = nanos / events;
        if threaded {
            let slow = self.stage == Stage::Checked && !self.pays(pace);
            self.enter(match self.stage {
                Stage::Warmup => Stage::Trial,
                Stage::Trial => Stage::Probe(pace),
                Stage::Checked if slow && self.warned => Stage::Trial,
                stage => stage,
            });
            if self.stage == Stage::Checked {
                self.warned = slow;
            } else if slow {
                self.warned = false;
            }
            return;
        }
        self.cost = pace;
        let Stage::Probe(threads_pace) = self.stage else {
            self.measured = (0.0, 0.0);
            return;
        };
        if self.pays(threads_pace) {
            self.enter(Stage::Checked);
        } else if !self.warned {
            self.warned = true;
            self.enter(Stage::Trial);
            return;
        } else {
            self.limit = self.parts / 2;
            self.settle = 0;
            self.enter(Stage::Checked);
        }
        self.warned = false;
        self.check_at = 16.0 * self.total;
    }

    /// Whether threads that take these nanoseconds for an event are worth their cores.
    fn pays(&self, pace: f64) -> bool {
        self.cost > pace * (1.0 + 0.1 * (self.parts - 1) as f64)
    }

    fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.measured = (0.0, 0.0);
    }

    /// The nodes have been split into `parts` when `pending` events were due.
    pub fn split(&mut self, parts: usize, pending: usize) {
        self.parts = parts;
        self.most = self.events / parts as f64;
        self.settle = pending.saturating_mul(4 << self.splits.min(16));
        self.splits += 1;
        if parts > 1 {
            self.enter(Stage::Warmup);
        }
    }

    /// Whether to use threads from `window` to `last`, and the number of parts.
    pub fn choose(&mut self, window: i64, last: i64) -> (bool, usize) {
        if self.threads == 1 {
            return (false, 1);
        }
        if let Stage::Probe(_) = self.stage {
            return (false, self.parts);
        }
        let work = self.cost * self.events / self.span * (last - window + 1) as f64;
        self.worth = best(work, START * self.overhead) as usize;
        let wanted = self.wanted();
        let parts = if self.settle == 0 { wanted } else { self.parts };
        (wanted > 1 && parts > 1, parts)
    }

    pub fn unbalanced(&self) -> bool {
        self.settle == 0 && self.most * self.parts as f64 > 1.4 * self.events
    }

    fn wanted(&self) -> usize {
        let most = self.limit.min(self.worth).max(1);
        let best = best(self.cost * self.events / self.windows, self.overhead).round();
        // stay with the current number while it is nearly right
        if self.parts <= most && (0.7..1.3).contains(&(best.min(most as f64) / self.parts as f64)) {
            return self.parts;
        }
        (best as usize).clamp(1, most)
    }

    /// Whether to stop before `window` to go on with other parts or threads.
    fn changes(&mut self, threaded: bool, window: i64, last: i64) -> bool {
        if threaded {
            matches!(self.stage, Stage::Probe(_))
                || self.settle == 0 && (self.wanted() != self.parts || self.unbalanced())
        } else {
            self.choose(window, last) != (false, self.parts)
        }
    }
}

struct Tally {
    arrived: usize,
    report: Report,
    plan: Plan,
    /// When the last window ended.
    mark: Instant,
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
                mark: Instant::now(),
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
        if tally.plan.timed {
            let now = Instant::now();
            let nanos = (now - std::mem::replace(&mut tally.mark, now)).as_nanos();
            tally.plan.time(self.size > 1, events, nanos as f64);
        }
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
        let mut plan = Plan::new(size, 0.0, false);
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

    /// After 100 windows with this many events each.
    fn plan(threads: usize, events: usize) -> Plan {
        let mut plan = Plan::new(threads, 100.0, false);
        (0..100).for_each(|window| plan.add(window, events, events));
        plan
    }

    #[test]
    fn small_windows_get_few_parts_and_threads() {
        assert_eq!(plan(8, 200).choose(0, 1_000_000), (false, 1));
        assert_eq!(plan(8, 400).choose(0, 1_000_000), (true, 2));
        assert_eq!(plan(8, 6_400).choose(0, 1_000_000), (true, 8));
        assert_eq!(plan(15, 6_400).choose(0, 1_000_000), (true, 8));
        assert_eq!(plan(1, 6_400).choose(0, 1_000_000), (false, 1));
        // a control follows at once, or soon
        assert_eq!(plan(8, 1_600).choose(0, 0), (false, 1));
        assert_eq!(plan(8, 1_600).choose(0, 8), (true, 2));

        let mut plan = plan(8, 6_400);
        plan.split(8, 10);
        plan.add(100, 6_400, 800);
        assert_eq!(plan.choose(0, 1_000_000), (true, 8));
        (101..200).for_each(|window| plan.add(window, 4_000, 550));
        assert_eq!(plan.choose(0, 1_000_000), (true, 8), "nearly enough");
        assert!(!plan.unbalanced());
        (200..300).for_each(|window| plan.add(window, 4_000, 1_000));
        assert!(plan.unbalanced());
        (300..400).for_each(|window| plan.add(window, 400, 50));
        assert_eq!(plan.choose(0, 1_000_000), (true, 2));
    }

    /// Runs windows of 1,000 events that take one thread 1 ms, and `slower(parts)` times as long
    /// as `parts` equal shares of that.
    fn settled(windows: std::ops::Range<i64>, plan: &mut Plan, slower: impl Fn(usize) -> f64) -> usize {
        for window in windows {
            let (threaded, parts) = plan.choose(window, 1_000_000);
            if parts != plan.parts {
                plan.split(parts, 1_000);
            }
            plan.add(window, 1_000, 1_000 / parts);
            let nanos = if threaded { slower(parts) * 1e6 / parts as f64 } else { 1e6 };
            plan.time(threaded, 1_000, nanos);
        }
        plan.parts
    }

    #[test]
    fn a_slow_start_is_no_reason_to_measure_again() {
        let mut plan = Plan::new(4, OVERHEAD, true);
        plan.split(4, 1_000);
        (plan.cost, plan.stage, plan.check_at) = (1_000.0, Stage::Checked, f64::MAX);
        for nanos in [2e6, 3e5, 2e6, 3e5, 3e5] {
            plan.time(true, 1_000, nanos);
            while plan.measured.0 > 0.0 {
                plan.time(true, 1_000, nanos);
            }
            assert!(plan.stage == Stage::Checked);
        }
        plan.time(true, 1_000, 2e6);
        plan.time(true, 1_000, 2e6);
        assert!(plan.stage == Stage::Trial);
    }

    #[test]
    fn slow_threads_are_given_up_and_tried_again() {
        let new = || {
            let mut plan = Plan::new(15, OVERHEAD, true);
            plan.add(0, 1_000, 1_000);
            plan
        };
        assert_eq!(settled(1..1_000, &mut new(), |_| 1.5), 15);
        assert_eq!(settled(1..1_000, &mut new(), |parts| if parts > 7 { 20.0 } else { 1.5 }), 7);
        let mut plan = new();
        assert_eq!(settled(1..1_000, &mut plan, |_| 20.0), 1);
        assert!(settled(1_000..100_000, &mut plan, |_| 1.5) >= 4);
    }
}
