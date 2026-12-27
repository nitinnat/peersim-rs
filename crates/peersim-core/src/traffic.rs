//! What transports count, and who hears of lost messages.

use crate::network::{Network, NodeId};
use crate::protocol::{Event, Pid};
use crate::sim::{Sim, SimRng};

/// Messages and the sum of their [`Event::size`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub messages: u64,
    pub size: u64,
}

impl Count {
    #[inline]
    pub(crate) fn add(&mut self, size: u64) {
        self.messages += 1;
        self.size += size;
    }

    fn merge(&mut self, other: Count) {
        self.messages += other.messages;
        self.size += other.size;
    }
}

/// What went through a transport since the start of the experiment. Of the messages sent,
/// `sent - lost + duplicated` go on to the transport below. They can still be under way, be due
/// after the end of the run, or reach a node that is down, none of which counts as lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    /// All messages given to the transport, the lost ones included.
    pub sent: Count,
    pub lost: Count,
    /// The additional copies.
    pub duplicated: Count,
}

impl Traffic {
    pub(crate) fn merge(&mut self, other: Traffic) {
        self.sent.merge(other.sent);
        self.lost.merge(other.lost);
        self.duplicated.merge(other.duplicated);
    }
}

/// A lost message, for [`Sim::on_loss`].
pub struct Loss<'a> {
    /// When it was sent.
    pub time: i64,
    /// The transport that lost it.
    pub transport: Pid,
    pub src: NodeId,
    pub dest: NodeId,
    /// The protocol it was for.
    pub pid: Pid,
    pub event: &'a dyn Event,
    /// For the IDs of the nodes.
    pub network: &'a Network,
}

impl<R: SimRng> Sim<R> {
    /// The counts of a transport. `None` if it does not count, like `UniformRandomTransport`.
    /// `UnreliableTransport` and [`FaultyTransport`](crate::components::faults::FaultyTransport)
    /// do, and the latter can stand over any other transport. In time windows
    /// (`simulation.threads`) the counts are up to date whenever a control runs.
    pub fn traffic(&self, transport: Pid) -> Option<Traffic> {
        self.protocols.traffic.get(transport).copied().flatten()
    }

    /// Calls `hook` for every message that a transport loses from now on, in place of an earlier
    /// hook. In time windows it is called before the next control, in the order of the times and
    /// for each protocol by itself.
    pub fn on_loss(&mut self, hook: impl FnMut(&Loss) + 'static) {
        self.loss_hook = Some(Box::new(hook));
    }

    /// For a transport with [`Protocol::counts_traffic`](crate::Protocol::counts_traffic), when
    /// it gets a message.
    #[inline]
    pub fn count_sent(&mut self, transport: Pid, event: &dyn Event) {
        if let Some(Some(traffic)) = self.protocols.traffic.get_mut(transport) {
            traffic.sent.add(event.size());
        }
    }

    /// Like [`count_sent`](Self::count_sent), when it makes a copy.
    pub fn count_duplicated(&mut self, transport: Pid, event: &dyn Event) {
        if let Some(Some(traffic)) = self.protocols.traffic.get_mut(transport) {
            traffic.duplicated.add(event.size());
        }
    }

    /// Like [`count_sent`](Self::count_sent), when it loses a message. Also calls the hook of
    /// [`on_loss`](Self::on_loss).
    #[inline]
    pub fn count_lost(&mut self, transport: Pid, src: NodeId, dest: NodeId, event: &dyn Event, pid: Pid) {
        if let Some(Some(traffic)) = self.protocols.traffic.get_mut(transport) {
            traffic.lost.add(event.size());
        }
        let time = self.time();
        if let Some(hook) = &mut self.loss_hook {
            let event = event.message().unwrap_or(event);
            hook(&Loss { time, transport, src, dest, pid, event, network: &self.network });
        }
    }
}
