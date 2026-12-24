use std::collections::VecDeque;

/// One command of a client, or what a new leader starts its term with.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub term: u32,
    /// `None` if it is no command.
    pub command: Option<Command>,
}

#[derive(Clone, Copy, Debug)]
pub struct Command {
    pub id: u64,
    pub submitted: i64,
}

/// The log of a server. The entries up to `base` are gone, and only what they add up to is left.
/// Indexes start at 1, and `Log::default()` is empty.
#[derive(Clone, Default)]
pub struct Log {
    base: u64,
    base_term: u32,
    base_digest: u64,
    /// Each with the digest of the log up to it.
    entries: VecDeque<(Entry, u64)>,
}

/// A step of SplitMix64.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

impl Log {
    pub fn base(&self) -> u64 {
        self.base
    }

    pub fn last(&self) -> u64 {
        self.base + self.entries.len() as u64
    }

    fn get(&self, index: u64) -> Option<&(Entry, u64)> {
        self.entries.get(index.checked_sub(self.base + 1)? as usize)
    }

    /// `None` past the end and before the base.
    pub fn term(&self, index: u64) -> Option<u32> {
        if index == self.base {
            return Some(self.base_term);
        }
        self.get(index).map(|(entry, _)| entry.term)
    }

    pub fn last_term(&self) -> u32 {
        self.entries.back().map_or(self.base_term, |(entry, _)| entry.term)
    }

    /// Stands for the state of a state machine that has applied all entries up to `index`.
    pub fn digest(&self, index: u64) -> Option<u64> {
        if index == self.base {
            return Some(self.base_digest);
        }
        self.get(index).map(|&(_, digest)| digest)
    }

    pub fn entry(&self, index: u64) -> Option<Entry> {
        self.get(index).map(|&(entry, _)| entry)
    }

    pub fn append(&mut self, entry: Entry) {
        let before = self.entries.back().map_or(self.base_digest, |&(_, digest)| digest);
        let command = entry.command.map_or(0, |command| command.id + 1);
        self.entries.push_back((entry, mix(mix(before ^ u64::from(entry.term)) ^ command)));
    }

    /// Removes the entries from `index` on.
    pub fn truncate(&mut self, index: u64) {
        self.entries.truncate(index.saturating_sub(self.base + 1) as usize);
    }

    /// Up to `most` entries from `index` on.
    pub fn slice(&self, index: u64, most: usize) -> Box<[Entry]> {
        let start = (index - self.base - 1) as usize;
        let end = self.entries.len().min(start.saturating_add(most));
        self.entries.range(start..end).map(|&(entry, _)| entry).collect()
    }

    /// Forgets the entries up to `index`.
    pub fn discard(&mut self, index: u64) {
        while self.base < index {
            let Some((entry, digest)) = self.entries.pop_front() else {
                return;
            };
            self.base += 1;
            self.base_term = entry.term;
            self.base_digest = digest;
        }
    }

    /// The first index after the base from which all entries up to `index` have the same term.
    pub fn start_of_term(&self, index: u64) -> u64 {
        let term = self.term(index);
        let mut start = index;
        while start > self.base + 1 && self.term(start - 1) == term {
            start -= 1;
        }
        start
    }
}
