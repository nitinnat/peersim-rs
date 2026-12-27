//! Events that can be cancelled. The queue holds only the number of such an event. What it
//! delivers is kept here, so cancelling it leaves the queue and the order of all other events
//! alone.

use crate::engine::windows::{Due, What};
use crate::network::NodeId;
use crate::protocol::{Event, Pid};
use std::collections::BTreeMap;

/// An event that [`Sim::add_timer`](crate::Sim::add_timer) or
/// [`LocalCtx::set_timer`](crate::LocalCtx::set_timer) has scheduled. It stands for that one event
/// for the whole experiment, also after the event was delivered or cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timer {
    pub(crate) id: u64,
    pub(crate) node: NodeId,
    pub(crate) pid: u8,
}

impl Timer {
    /// Of an event past the end of the run, which is never queued.
    pub(crate) fn never(node: NodeId, pid: Pid) -> Self {
        Timer { id: u64::MAX, node, pid: pid as u8 }
    }
}

/// The IDs that [`NodeTimers`] gives have this bit, and those of [`Pending`] do not.
const OF_NODE: u64 = 1 << 63;

/// The events of all timers in the event queue. An ID is a place and how often it was used.
#[derive(Default)]
pub(crate) struct Pending {
    places: Vec<(u32, Option<Box<dyn Event>>)>,
    free: Vec<u32>,
}

impl Pending {
    pub fn add(&mut self, event: Box<dyn Event>) -> u64 {
        let place = self.free.pop().unwrap_or_else(|| {
            self.places.push((0, None));
            self.places.len() as u32 - 1
        });
        let (used, slot) = &mut self.places[place as usize];
        *slot = Some(event);
        u64::from(*used) << 32 | u64::from(place)
    }

    /// `None` if the event was taken before.
    pub fn get(&self, id: u64) -> Option<&dyn Event> {
        let (used, event) = self.places.get(id as u32 as usize)?;
        event.as_deref().filter(|_| u64::from(*used) == id >> 32)
    }

    /// `None` if the event was taken before.
    pub fn take(&mut self, id: u64) -> Option<Box<dyn Event>> {
        let (used, slot) = self.places.get_mut(id as u32 as usize)?;
        if u64::from(*used) != id >> 32 {
            return None;
        }
        let event = slot.take()?;
        *used = (*used + 1) & (u32::MAX >> 1);
        self.free.push(id as u32);
        Some(event)
    }

    pub fn events(&self) -> impl Iterator<Item = &dyn Event> {
        self.places.iter().filter_map(|(_, event)| event.as_deref())
    }
}

/// The timers of one node in time windows, where each thread has its own nodes.
pub(crate) struct NodeTimers<M> {
    set: u64,
    messages: BTreeMap<u64, M>,
    /// The events that wait until the node is up, see [`Event::held_while_down`]. The messages of
    /// the timers among them are still in `messages`.
    pub held: Vec<Due<M>>,
}

impl<M> Default for NodeTimers<M> {
    fn default() -> Self {
        NodeTimers { set: 0, messages: BTreeMap::new(), held: Vec::new() }
    }
}

impl<M> NodeTimers<M> {
    pub fn add(&mut self, message: M) -> u64 {
        let id = OF_NODE | self.set;
        self.set += 1;
        self.messages.insert(id, message);
        id
    }

    /// Takes over a timer from [`Pending`].
    pub fn insert(&mut self, id: u64, message: M) {
        self.messages.insert(id, message);
    }

    pub fn get(&self, id: u64) -> Option<&M> {
        self.messages.get(&id)
    }

    pub fn take(&mut self, id: u64) -> Option<M> {
        self.messages.remove(&id)
    }

    pub fn discard_held(&mut self) {
        for due in std::mem::take(&mut self.held) {
            if let What::Timer(id) = due.what {
                self.messages.remove(&id);
            }
        }
    }

    /// Not a new value, because no later timer may get the ID of an earlier one.
    pub fn clear(&mut self) {
        self.messages.clear();
        self.held.clear();
    }

    pub fn messages(&self) -> impl Iterator<Item = &M> {
        let held = self.held.iter().filter_map(|due| match &due.what {
            What::Message(message) => Some(message),
            _ => None,
        });
        self.messages.values().chain(held)
    }
}

/// `None` until the node sets its first timer.
pub(crate) type TimersOfNode<M> = Option<Box<NodeTimers<M>>>;
