//! `peersim.edsim.EDSimulator` with its `ControlEvent`.

use super::run_initializers;
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::Control;
use crate::sim::{Payload, Sim, SimRng, PHASE_UNKNOWN, POST_SIMULATION};
use pskernel::{Heap, HeapError, Scheduler};

const PAR_PQ: &str = "simulation.eventqueue";
const PAR_PBITS_LEGACY: &str = "simulation.timebits";

/// `new Heap(prefix)`.
fn new_heap<R: SimRng, T>(sim: &Sim<R>) -> SimResult<Heap<T>> {
    let config = &sim.config;
    let prefix = if config.contains(PAR_PQ) {
        let class = sim.class_name(PAR_PQ)?;
        if class != "peersim.edsim.Heap" && class != "trace.TracingHeap" {
            return Err(SimError::Unsupported(format!("event queue {class}")));
        }
        PAR_PQ
    } else {
        ""
    };
    let size = config.get_int_or(&format!("{prefix}.size"), 65536)?;
    let pbits_name = format!("{prefix}.pbits");
    let pbits = if !config.contains(PAR_PBITS_LEGACY) {
        config.get_int_or(&pbits_name, 8)?
    } else {
        let pbits = config.get_int(PAR_PBITS_LEGACY)?;
        if config.contains(&pbits_name) {
            return Err(SimError::illegal_parameter(
                PAR_PBITS_LEGACY,
                format!(
                    "Your configuration file contains both {pbits_name} and {PAR_PBITS_LEGACY}; \
                     please remove {PAR_PBITS_LEGACY}"
                ),
            ));
        }
        pbits
    };
    if size < 0 {
        return Err(SimError::java(
            "java.lang.NegativeArraySizeException",
            size.to_string(),
        ));
    }
    Heap::new(pbits, size as usize).map_err(|e| match e {
        HeapError::IllegalPbits(_) => SimError::illegal_parameter(pbits_name, e.to_string()),
        e => SimError::illegal_argument(e.to_string()),
    })
}

struct Log {
    endtime: i64,
    logtime: i64,
    next: i64,
}

pub fn next_experiment<R: SimRng>(sim: &mut Sim<R>) -> SimResult<()> {
    let heap = new_heap(sim)?;
    let endtime = sim.config.get_long("simulation.endtime")?;
    if sim.state.clock.end_time() < 0 {
        sim.state
            .clock
            .set_end_time(endtime)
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
    let max_priority = heap.max_priority();
    sim.open_queue(heap, endtime);
    let mut log = Log {
        endtime,
        logtime: sim.config.get_long_or("simulation.logtime", i64::MAX)?,
        next: 0,
    };
    eprintln!("EDSimulator: resetting");
    sim.state.phase = PHASE_UNKNOWN;
    sim.state.clock.set_time(0);
    sim.reset_network()?;
    eprintln!("EDSimulator: running initializers");
    run_initializers(sim)?;

    let names = sim.config.get_names("control")?;
    let mut controls = Vec::with_capacity(names.len());
    for name in &names {
        controls.push((sim.new_control(name)?, sim.scheduler(name, false)?));
    }
    eprintln!("EDSimulator: loaded controls [{}]", names.join(", "));
    if controls.len() as i64 > max_priority + 1 {
        return Err(SimError::illegal_argument("Too many control objects"));
    }
    for (order, (_, schedule)) in controls.iter_mut().enumerate() {
        let next = schedule.get_next();
        if next >= 0 {
            sim.schedule_control(next, order)?;
        }
    }

    while !execute_next(sim, &mut controls, &mut log)? {}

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
    controls: &mut [(Box<dyn Control<R>>, Scheduler)],
    log: &mut Log,
) -> SimResult<bool> {
    let Some((time, event)) = sim.next_event() else {
        eprintln!(
            "EDSimulator: queue is empty, quitting at time {}",
            sim.time()
        );
        return Ok(true);
    };
    if time >= log.next {
        eprintln!("Current time: {time}");
        while time.wrapping_sub(log.next) >= log.logtime {
            log.next = log.next.wrapping_add(log.logtime);
        }
        if log.endtime.wrapping_sub(log.next) >= log.logtime {
            log.next = log.next.wrapping_add(log.logtime);
        } else {
            log.next = log.endtime;
        }
    }
    if time >= log.endtime {
        eprintln!(
            "EDSimulator: reached end time, quitting, leaving {} unprocessed events in the queue",
            sim.queue_len()
        );
        return Ok(true);
    }
    sim.state.clock.set_time(time);
    let pid = usize::from(event.pid);
    let Some(node) = event.node else {
        let Payload::Control(order) = event.payload else {
            return Err(SimError::runtime(
                "No destination specified (null) for event",
            ));
        };
        let (control, schedule) = &mut controls[order];
        let stop = control.execute(sim)?;
        let next = schedule.get_next();
        if next >= 0 {
            sim.schedule_control(next, order)?;
        }
        return Ok(stop);
    };
    if node == NodeId::PROTOTYPE || !sim.network.is_up(node) {
        return Ok(false);
    }
    sim.state.pid = pid;
    sim.state.node = node;
    match event.payload {
        Payload::NextCycle(mut event) => {
            sim.with_protocol(pid, |column, sim| {
                let class = column.java_class();
                match column.cd() {
                    Some(cd) => cd.next_cycle(node, pid, sim),
                    None => Err(SimError::class_cast(class, "peersim.cdsim.CDProtocol")),
                }
            })?;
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
                sim.schedule(delay, Payload::NextCycle(event), node, pid)?;
            }
        }
        Payload::Message(event) => sim.with_protocol(pid, |column, sim| {
            let class = column.java_class();
            let event_class = event.java_class();
            match column.ed() {
                Some(ed) => ed.process_event(node, pid, event, sim),
                None => Err(SimError::illegal_argument(format!(
                    "Protocol {} does not implement EDProtocol; class {event_class}",
                    class
                ))),
            }
        })?,
        Payload::Control(_) => {}
    }
    Ok(false)
}
