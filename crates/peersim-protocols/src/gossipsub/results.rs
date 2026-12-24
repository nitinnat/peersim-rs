use peersim_core::Network;
use std::collections::{BTreeMap, VecDeque};

/// What became of the messages. A message is `open` until its deadline has passed.
#[derive(Default)]
pub struct Results {
    /// By ID, without gaps.
    open: VecDeque<Record>,
    /// The ID of the first open message.
    first: u32,
    /// The latest heartbeat, for `leave`, which is not told the time.
    now: i64,
    pub totals: Totals,
}

/// Sums over all messages past their deadline, and over all control messages.
#[derive(Clone, Default)]
pub struct Totals {
    pub messages: u64,
    /// Messages that reached all nodes they should.
    pub complete: u64,
    /// Nodes that should have got a message, over all messages.
    pub expected: u64,
    /// Those that got it in time.
    pub delivered: u64,
    /// Those that got it with an `IWANT`.
    pub pulled: u64,
    /// Copies that came to a node that had the message.
    pub duplicates: u64,
    /// Deliveries by latency.
    pub latencies: BTreeMap<i64, u64>,
    /// Deliveries by the number of hops.
    pub hops: BTreeMap<i64, u64>,
    pub heartbeats: u64,
    pub grafts: u64,
    pub prunes: u64,
    pub ihaves: u64,
    pub iwants: u64,
}

struct Record {
    published: i64,
    /// A bit by slot for every node that should still get the message.
    waiting: Vec<u64>,
    /// Latency and hops.
    deliveries: Vec<(i64, u32)>,
    pulled: u64,
    duplicates: u64,
}

impl Record {
    /// Whether the node was waiting, which it is no more.
    fn take(&mut self, slot: usize) -> bool {
        let bit = 1 << (slot % 64);
        match self.waiting.get_mut(slot / 64) {
            Some(word) if *word & bit != 0 => {
                *word ^= bit;
                true
            }
            _ => false,
        }
    }
}

impl Results {
    /// Adds a message for the nodes in these slots and returns its ID.
    pub(super) fn publish(&mut self, now: i64, slots: impl Iterator<Item = usize>) -> u32 {
        let mut waiting = Vec::new();
        for slot in slots {
            if waiting.len() <= slot / 64 {
                waiting.resize(slot / 64 + 1, 0);
            }
            waiting[slot / 64] |= 1 << (slot % 64);
        }
        self.open.push_back(Record {
            published: now,
            waiting,
            deliveries: Vec::new(),
            pulled: 0,
            duplicates: 0,
        });
        self.first + self.open.len() as u32 - 1
    }

    fn record(&mut self, id: u32, now: i64, deadline: i64) -> Option<&mut Record> {
        let record = self.open.get_mut(id.checked_sub(self.first)? as usize)?;
        (now - record.published <= deadline).then_some(record)
    }

    pub(super) fn delivered(&mut self, id: u32, slot: usize, hops: u32, pulled: bool, now: i64, deadline: i64) {
        if let Some(record) = self.record(id, now, deadline) {
            if record.take(slot) {
                record.deliveries.push((now - record.published, hops));
                record.pulled += u64::from(pulled);
            }
        }
    }

    pub(super) fn duplicate(&mut self, id: u32, now: i64, deadline: i64) {
        if let Some(record) = self.record(id, now, deadline) {
            record.duplicates += 1;
        }
    }

    pub(super) fn heartbeat(&mut self, now: i64) {
        // time windows run the nodes one after the other
        self.now = self.now.max(now);
        self.totals.heartbeats += 1;
    }

    /// The node is not expected to get the messages any more whose deadline is still to come.
    pub(super) fn leave(&mut self, slot: usize, deadline: i64) {
        for record in self.open.iter_mut().filter(|record| self.now - record.published <= deadline) {
            record.take(slot);
        }
    }

    /// Adds the messages past their deadline to the totals.
    pub(super) fn settle(&mut self, now: i64, deadline: i64, network: &Network) {
        while self.open.front().is_some_and(|record| now - record.published > deadline) {
            let Some(mut record) = self.open.pop_front() else { return };
            self.first += 1;
            for &node in network.nodes().iter().filter(|&&node| !network.is_up(node)) {
                record.take(node.slot());
            }
            // also nodes that left after the deadline
            let missed = record.waiting.iter().map(|word| u64::from(word.count_ones())).sum::<u64>();
            let delivered = record.deliveries.len() as u64;
            let totals = &mut self.totals;
            totals.messages += 1;
            totals.complete += u64::from(missed == 0);
            totals.expected += delivered + missed;
            totals.delivered += delivered;
            totals.pulled += record.pulled;
            totals.duplicates += record.duplicates;
            for (latency, hops) in record.deliveries {
                *totals.latencies.entry(latency).or_default() += 1;
                *totals.hops.entry(i64::from(hops)).or_default() += 1;
            }
        }
    }
}
