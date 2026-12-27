//! Ports of the stock PeerSim components, grouped by Java package.

pub mod cdsim;
pub mod core;
pub mod dynamics;
pub mod edsim;
pub mod example;
pub mod failures;
pub mod faults;
mod neighbor_lists;
pub mod newscast;
pub mod reports;
pub mod transport;
pub mod vector;
pub mod wave3_graph;
pub mod wave3_vector;
pub mod wave3_misc;

use crate::error::SimResult;
use crate::local::Local;
use crate::protocol::Control;
use crate::registry::Registry;
use crate::sim::{Sim, SimRng};
use peersim_kernel::StatField;

pub(crate) struct OutputFiles {
    base: String,
    counter: u64,
}

impl OutputFiles {
    fn new(config: &peersim_config::Config, prefix: &str) -> Option<Self> {
        let base = config.get_optional_string(&format!("{prefix}.outf"))?;
        Some(Self { base, counter: 0 })
    }

    fn next(&mut self, extension: &str) -> String {
        let path = format!("{}{:08}.{extension}", self.base, self.counter);
        self.counter += 1;
        path
    }

    fn create<R: SimRng>(
        sim: &mut Sim<R>,
        path: &str,
    ) -> Result<std::io::BufWriter<std::fs::File>, String> {
        Self::open(sim, path).map(std::io::BufWriter::new)
    }

    pub(crate) fn open<R: SimRng>(
        sim: &mut Sim<R>,
        path: &str,
    ) -> Result<std::fs::File, String> {
        sim.create_file(path).map_err(|err| {
            let message = err.to_string();
            let reason = message.split(" (os error ").next().unwrap_or(&message);
            format!("java.io.FileNotFoundException: {path} ({reason})")
        })
    }
}

/// Adds every component of this crate under its Java class name.
pub fn register<R: SimRng>(r: &mut Registry<R>) {
    r.control("trace.StateDump", |_, _| Ok(Box::new(StateDump)));

    r.protocol("peersim.core.IdleProtocol", |p, s| {
        Ok(Box::new(core::IdleProtocol::new(p, s)?))
    });

    r.protocol("peersim.core.OracleIdleProtocol", |_, _| {
        Ok(Box::new(core::OracleIdleProtocol))
    });
    r.protocol("peersim.cdsim.DaemonProtocol", |p, s| {
        Ok(Box::new(cdsim::DaemonProtocol::new(p, s)?))
    });
    r.protocol("example.newscast.SimpleNewscast", |p, s| {
        Ok(Box::new(newscast::SimpleNewscast::new(p, s)?))
    });
    r.node_initializer("peersim.dynamics.StarNI", |p, s| {
        Ok(Box::new(dynamics::StarNI::new(p, s)?))
    });

    r.control("peersim.cdsim.FullNextCycle", |p, s| {
        Ok(Box::new(cdsim::FullNextCycle::new(p, s)?))
    });
    r.control("peersim.cdsim.NextCycle", |p, s| {
        Ok(Box::new(cdsim::FullNextCycle::selected(p, s)?))
    });
    r.control("peersim.cdsim.Shuffle", |_, _| Ok(Box::new(cdsim::Shuffle)));

    r.control("peersim.edsim.CDScheduler", |p, s| {
        Ok(Box::new(edsim::CDScheduler::new(p, s)?))
    });
    r.node_initializer("peersim.edsim.CDScheduler", |p, s| {
        Ok(Box::new(edsim::CDScheduler::new(p, s)?))
    });
    r.control("peersim.edsim.EventCounter", |p, s| {
        Ok(Box::new(edsim::EventCounter::new(p, s)?))
    });
    r.static_init("peersim.edsim.CDScheduler", edsim::CDScheduler::init_schedules);
    r.next_cycle("peersim.edsim.NextCycleEvent", |_, _| {
        Ok(Box::new(edsim::FixedNextCycle))
    });
    r.next_cycle("peersim.edsim.RandNextCycle", |_, _| {
        Ok(Box::new(edsim::RandNextCycle))
    });
    r.next_cycle("peersim.edsim.RegRandNextCycle", |_, _| {
        Ok(Box::new(edsim::RegRandNextCycle::default()))
    });

    r.protocol("peersim.transport.UniformRandomTransport", |p, s| {
        Ok(Box::new(transport::UniformRandomTransport::new(p, s)?))
    });
    r.protocol("peersim.transport.UnreliableTransport", |p, s| {
        Ok(Box::new(transport::UnreliableTransport::new(p, s)?))
    });

    r.protocol("peersim.transport.FaultyTransport", |p, s| {
        Ok(Box::new(faults::FaultyTransport::new(p, s)?))
    });
    r.control("peersim.reports.TrafficObserver", |p, s| {
        Ok(Box::new(faults::TrafficObserver::new(p, s)?))
    });

    r.control("peersim.dynamics.WireKOut", |p, s| {
        Ok(Box::new(dynamics::WireKOut::new(p, s)?))
    });
    r.control("peersim.dynamics.DynamicNetwork", |p, s| {
        Ok(Box::new(dynamics::DynamicNetwork::new(p, s)?))
    });
    r.node_initializer("peersim.dynamics.RandNI", |p, s| {
        Ok(Box::new(dynamics::RandNI::new(p, s)?))
    });

    r.protocol("peersim.vector.SingleValueHolder", |_, _| {
        Ok(Box::new(vector::SingleValueHolder::new(
            "peersim.vector.SingleValueHolder",
        )))
    });
    r.control("peersim.vector.LinearDistribution", |p, s| {
        Ok(Box::new(vector::LinearDistribution::new(p, s)?))
    });
    r.control("peersim.vector.UniformDistribution", |p, s| {
        Ok(Box::new(vector::UniformDistribution::new(p, s)?))
    });
    r.node_initializer("peersim.vector.UniformDistribution", |p, s| {
        Ok(Box::new(vector::UniformDistribution::new(p, s)?))
    });
    r.control("peersim.vector.PeakDistribution", |p, s| {
        Ok(Box::new(vector::PeakDistribution::new(p, s)?))
    });
    r.control("peersim.vector.SingleValueObserver", |p, s| {
        Ok(Box::new(vector::SingleValueObserver::new(p, s)?))
    });
    r.control("peersim.vector.VectorObserver", |p, _| {
        Ok(Box::new(vector::VectorObserver::new(p)))
    });
    r.control("peersim.vector.ValueDumper", |p, s| {
        Ok(Box::new(vector::ValueDumper::new(p, s)?))
    });

    r.control("peersim.reports.DegreeStats", |p, s| {
        Ok(Box::new(reports::DegreeStats::new(p, s)?))
    });
    r.control("peersim.reports.MemoryObserver", |p, _| {
        Ok(Box::new(reports::MemoryObserver(p.to_owned())))
    });

    r.protocol("example.aggregation.AverageFunction", |_, _| {
        Ok(Box::new(example::AverageFunction::new()))
    });
    r.control("example.aggregation.AverageObserver", |p, s| {
        Ok(Box::new(example::AverageObserver::new(p, s)?))
    });
    r.control("example.aggregation.PeakDistributionInitializer", |p, s| {
        Ok(Box::new(example::PeakDistributionInitializer::new(p, s)?))
    });
    r.protocol("example.edaggregation.AverageED", |_, _| {
        Ok(Box::new(Local::new(example::AverageED, 0.0)))
    });
    failures::register(r);
    wave3_graph::register(r);
    wave3_vector::register(r);
    wave3_misc::register(r);
}

/// The oracle's `trace.StateDump`: the control that takes the checkpoints of cycle-driven runs.
struct StateDump;

impl<R: SimRng> Control<R> for StateDump {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        sim.checkpoint();
        Ok(false)
    }
}

/// The `toString` of the statistics classes: the fields separated by single spaces.
pub fn stats_string(fields: &[StatField]) -> String {
    let mut text = String::new();
    for (i, field) in fields.iter().enumerate() {
        if i > 0 {
            text.push(' ');
        }
        match field {
            StatField::Double(v) => text.push_str(&peersim_javafmt::double_to_string(*v)),
            StatField::Int(v) => text.push_str(&v.to_string()),
        }
    }
    text
}

/// `String.split("\\s")`: one separator per whitespace character, trailing empty strings dropped.
pub(crate) fn split_whitespace_java(s: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split([' ', '\t', '\n', '\x0B', '\x0C', '\r']).collect();
    while parts.len() > 1 && parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

/// `Math.round(double)`.
pub(crate) fn java_round(x: f64) -> i64 {
    let floor = x.floor();
    (if x - floor >= 0.5 { floor + 1.0 } else { floor }) as i64
}
