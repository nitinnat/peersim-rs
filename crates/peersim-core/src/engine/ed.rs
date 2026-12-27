//! `peersim.edsim.EDSimulator` with its `ControlEvent`.

use super::cd::reset_network;
use super::windows::{self, Windows};
use super::{run_initializers, ControlOrder, Engine, Schedule, Times, PAR_ORDER};
use crate::error::{SimError, SimResult};
use crate::network::{FailState, NodeId};
use crate::protocol::Control;
use crate::sim::{Priorities, Queued, Sim, SimRng, WhileDown, PHASE_UNKNOWN, POST_SIMULATION};
use peersim_kernel::Heap;

const PAR_PQ: &str = "simulation.eventqueue";

/// `new Heap(prefix)`, and how its priorities are made.
fn new_heap<R: SimRng, T>(
    sim: &mut Sim<R>,
    order: Option<ControlOrder>,
) -> SimResult<(Heap<T>, Priorities)> {
    let prefix = if sim.config.contains(PAR_PQ) {
        let class = sim.class_name(PAR_PQ)?;
        if class != "peersim.edsim.Heap" && class != "trace.TracingHeap" {
            sim.construct(PAR_PQ, &class)?;
            return Err(SimError::class_cast(&class, "peersim.edsim.PriorityQ"));
        }
        PAR_PQ
    } else {
        ""
    };
    let (pbits, size) = sim.heap_params(prefix)?;
    let heap = Heap::new(pbits + i32::from(order.is_some()), size).map_err(|e| {
        if order.is_some() {
            return SimError::illegal_parameter(PAR_ORDER, "The event queue must have fewer than 30 priority bits");
        }
        SimError::illegal_argument(e.to_string())
    })?;
    Ok((heap, Priorities::new(pbits as u32, order)))
}

pub(super) struct Log {
    endtime: i64,
    logtime: i64,
    next: i64,
}

impl Log {
    pub fn new(endtime: i64, logtime: i64) -> Self {
        Log { endtime, logtime, next: 0 }
    }

    pub fn report(&mut self, time: i64) {
        if time < self.next {
            return;
        }
        progress!("Current time: {time}");
        if self.logtime > 0 {
            let elapsed = time - self.next;
            let last_boundary = time - elapsed % self.logtime;
            self.next = last_boundary.saturating_add(self.logtime).min(self.endtime);
        } else {
            // Zero and negative intervals are accepted by the reference.
            while time.wrapping_sub(self.next) >= self.logtime {
                self.next = self.next.wrapping_add(self.logtime);
            }
            self.next = if self.endtime.wrapping_sub(self.next) >= self.logtime {
                self.next.wrapping_add(self.logtime)
            } else {
                self.endtime
            };
        }
    }
}

pub fn next_experiment<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let threads = windows::requested(sim, Engine::EventDriven)?;
    let order = ControlOrder::of(sim, Engine::EventDriven)?;
    // controls never enter the queue in time windows
    let (heap, priorities) = match new_heap(sim, order.filter(|_| threads.is_none())) {
        Err(SimError::Config(error))
            if sim.config.is_checking() && sim.compat_1_0_5 && sim.config.contains(PAR_PQ) =>
        {
            sim.config.check_result(Err(error), ())?;
            return Err(SimError::null_pointer("Event queue is null"));
        }
        result => result?,
    };
    let endtime = sim.config.get_long("simulation.endtime")?;
    sim.init_common_state()?;
    if sim.state.clock.end_time() < 0 {
        sim.state
            .clock
            .set_end_time(endtime, sim.compat_1_0_5)
            .map_err(|e| SimError::runtime(e.to_string()))?;
    }
    if heap.max_time() < endtime {
        return Err(SimError::illegal_parameter(
            "simulation.endtime",
            format!(
                "End time is too large: configured event queue only supports {}",
                heap.max_time()
            ),
        ));
    }
    let max_controls = priorities.max_controls();
    sim.open_queue(heap, priorities, endtime);
    let mut log = Log::new(endtime, sim.config.get_long_or("simulation.logtime", i64::MAX)?);
    progress!("EDSimulator: resetting");
    sim.state.phase = PHASE_UNKNOWN;
    sim.state.clock.set_time(0);
    reset_network(sim)?;
    let windows = match threads {
        Some(threads) => Some(Windows::new(sim, endtime, threads)?),
        None => None,
    };
    progress!("EDSimulator: running initializers");
    run_initializers(sim)?;

    let names = sim.config.get_names("control")?;
    let mut controls = Vec::with_capacity(names.len());
    for name in &names {
        controls.push(sim.scheduled_control(name, false)?);
    }
    progress!("EDSimulator: loaded controls [{}]", names.join(", "));
    if controls.len() > max_controls {
        return Err(SimError::illegal_argument("Too many control objects"));
    }
    if sim.is_recovering() {
        return Ok(());
    }
    if let Some(windows) = windows {
        windows.run(sim, &mut controls, order == Some(ControlOrder::Last), &mut log)?;
    } else {
        for (order, (_, schedule)) in controls.iter().enumerate() {
            if schedule.next >= 0 {
                sim.schedule_control(schedule.next, order)?;
            }
        }
        while !execute_next(sim, &mut controls, &mut log)? {}
    }

    sim.state.phase = POST_SIMULATION;
    for (control, schedule) in &mut controls {
        if schedule.fin {
            control.execute(sim)?;
        }
    }
    Ok(())
}

/// True when the run is over.
fn execute_next<R: SimRng>(
    sim: &mut Sim<R>,
    controls: &mut [(Box<dyn Control<R>>, Schedule)],
    log: &mut Log,
) -> SimResult<bool> {
    sim.free_slots(|_| {});
    let Some((time, event)) = sim.next_event() else {
        progress!(
            "EDSimulator: queue is empty, quitting at time {}",
            sim.time()
        );
        return Ok(true);
    };
    log.report(time);
    if time >= log.endtime {
        progress!(
            "EDSimulator: reached end time, quitting, leaving {} unprocessed events in the queue",
            sim.queue_len()
        );
        return Ok(true);
    }
    sim.state.clock.set_time(time);
    let (node, pid) = match event {
        Queued::Control(order) => {
            let (control, schedule) = &mut controls[order];
            let stop = control.execute(sim)?;
            // a configured schedule goes on, because Java reports a time overflow here
            if stop && matches!(schedule.times, Times::Own { .. }) {
                return Ok(true);
            }
            schedule.advance()?;
            if schedule.next >= 0 {
                sim.schedule_control(schedule.next, order)?;
            }
            return Ok(stop);
        }
        Queued::NextCycle { node, pid, .. }
        | Queued::Message { node, pid, .. }
        | Queued::Timer { node, pid, .. } => (node, usize::from(pid)),
    };
    if node == NodeId::PROTOTYPE {
        return Ok(false);
    }
    let up = sim.network.is_up(node);
    let handled_while_down = matches!(
        event,
        Queued::NextCycle { while_down: WhileDown { reschedule, execute }, .. }
            if reschedule || execute
    );
    if !up && (!handled_while_down || sim.network.fail_state(node) == FailState::Dead) {
        let held = match &event {
            Queued::Message { event, .. } => event.held_while_down(),
            // `next_event` leaves only those that are held
            Queued::Timer { .. } => true,
            _ => false,
        };
        if held && sim.network.fail_state(node) == FailState::Down {
            sim.hold(node, event);
        }
        return Ok(false);
    }
    sim.state.pid = pid;
    sim.state.node = node;
    match event {
        Queued::NextCycle {
            mut event,
            while_down,
            ..
        } => {
            if up || while_down.execute {
                sim.count_events(pid, 1);
                if !sim.next_cycle(pid, node)? {
                    return Err(SimError::class_cast(
                        sim.protocols.get(pid)?.java_class(),
                        "peersim.cdsim.CDProtocol",
                    ));
                }
            }
            if !up && !while_down.reschedule {
                return Ok(false);
            }
            let schedule = sim
                .cd_schedules
                .as_ref()
                .and_then(|all| all.get(pid)?.as_ref())
                .map(|s| (s.step, s.until));
            let Some((step, until)) = schedule else {
                return Err(SimError::Java {
                    class: "java.lang.NullPointerException",
                    message: None,
                });
            };
            let delay = event.next_delay(step, sim);
            if sim.time().wrapping_add(delay) < until {
                let queued = Queued::NextCycle {
                    event,
                    node,
                    pid: pid as u8,
                    while_down,
                };
                sim.schedule(delay, queued, pid)?;
            }
        }
        Queued::Message { event, .. } => {
            sim.count_events(pid, 1);
            sim.with_protocol(pid, |column, sim| {
                let class = column.java_class();
                let event_class = event.java_class();
                match column.ed() {
                    Some(ed) => ed.process_event(node, pid, event, sim),
                    None => Err(SimError::illegal_argument(format!(
                        "Protocol {} does not implement EDProtocol; class {event_class}",
                        class
                    ))),
                }
            })?
        }
        // `next_event` turns a timer of a node that is up into its message
        Queued::Control(_) | Queued::Timer { .. } => {}
    }
    Ok(false)
}
