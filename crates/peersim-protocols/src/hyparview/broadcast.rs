//! Broadcasts over the active view, by flooding or Plumtree.

use super::{HyParView, Message, Node};
use peersim_core::*;

/// The numbers of the broadcasts that a node has, as bits in a ring for the latest ones.
#[derive(Clone, Default)]
pub(super) struct Seen {
    /// One more than the latest.
    next: u32,
    bits: Vec<u64>,
}

impl Seen {
    fn bit(&self, id: u32) -> (usize, u64) {
        let i = id as usize % (64 * self.bits.len());
        (i / 64, 1 << (i % 64))
    }

    /// `None` for one that is too old to know.
    fn contains(&self, id: u32) -> Option<bool> {
        if id >= self.next {
            return Some(false);
        }
        let (word, bit) = self.bit(id);
        ((self.next - id) as usize <= 64 * self.bits.len()).then(|| self.bits[word] & bit != 0)
    }

    /// Whether it was new. `None` if it is too old to know.
    fn insert(&mut self, id: u32, history: u32) -> Option<bool> {
        if self.contains(id)? {
            return Some(false);
        }
        self.bits.resize(history.div_ceil(64) as usize, 0);
        let skipped = self.next.max((id + 1).saturating_sub(64 * self.bits.len() as u32));
        for id in skipped..=id {
            let (word, bit) = self.bit(id);
            self.bits[word] &= !bit;
        }
        self.next = self.next.max(id + 1);
        let (word, bit) = self.bit(id);
        self.bits[word] |= bit;
        Some(true)
    }
}

/// An `IHAVE` for a broadcast that has not come.
#[derive(Clone)]
pub(super) struct Announcement {
    id: u32,
    pub from: NodeId,
    hop: u32,
}

impl Node {
    pub(super) fn set_lazy(&mut self, peer: NodeId, lazy: bool) {
        self.lazy.retain(|&n| n != peer);
        if lazy && self.active.contains(&peer) {
            self.lazy.push(peer);
        }
    }
}

impl HyParView {
    #[cold]
    fn too_old(&self, node: &Node, id: u32) -> SimError {
        let (name, history) = &self.history;
        let latest = node.seen.next - 1;
        let message = format!(
            "{history} is too small: a node got a broadcast after {} later ones and cannot tell whether it had it",
            latest - id
        );
        SimError::illegal_parameter(name, message)
    }

    /// Whether the broadcast is new.
    fn see(&self, node: &mut Node, id: u32) -> SimResult<bool> {
        node.seen.insert(id, self.history.1).ok_or_else(|| self.too_old(node, id))
    }

    pub(super) fn broadcast(&self, node: &mut Node, id: u32, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.see(node, id)?;
        self.deliver(node, id, 0, ctx.time());
        self.push(node, id, 1, None, ctx)
    }

    fn deliver(&self, node: &Node, id: u32, hop: u32, time: i64) {
        let broadcast = &mut self.broadcasts()[id as usize];
        if node.since <= broadcast.start {
            broadcast.reached += 1;
            broadcast.last_hop = broadcast.last_hop.max(hop);
            broadcast.end = broadcast.end.max(time);
        }
    }

    fn count_copy(&self, node: &Node, id: u32) {
        let broadcast = &mut self.broadcasts()[id as usize];
        broadcast.payload += u64::from(node.since <= broadcast.start);
    }

    fn push(
        &self,
        node: &Node,
        id: u32,
        hop: u32,
        except: Option<NodeId>,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        let from = ctx.node();
        for &peer in node.active.iter().filter(|&&peer| Some(peer) != except) {
            let message = match node.lazy.contains(&peer) {
                true => Message::IHave { from, id, hop },
                false => Message::Gossip { from, id, hop },
            };
            self.send(peer, message, ctx)?;
        }
        Ok(())
    }

    pub(super) fn gossip(
        &self,
        node: &mut Node,
        from: NodeId,
        id: u32,
        hop: u32,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        self.count_copy(node, id);
        if self.see(node, id)? {
            self.deliver(node, id, hop, ctx.time());
            self.push(node, id, hop + 1, Some(from), ctx)?;
            let Some(plumtree) = &self.plumtree else {
                return Ok(());
            };
            node.set_lazy(from, false);
            node.waiting.retain(|&(waiting, _)| waiting != id);
            let nearest = node.announced.iter().filter(|a| a.id == id).min_by_key(|a| a.hop).cloned();
            node.announced.retain(|a| a.id != id);
            match (nearest, plumtree.optimize) {
                (Some(nearest), Some(threshold)) if nearest.hop + threshold <= hop => {
                    node.set_lazy(nearest.from, false);
                    let graft = Message::Graft { from: ctx.node(), id, hop: nearest.hop, resend: false };
                    self.send(nearest.from, graft, ctx)?;
                    self.prune(node, from, id, ctx)
                }
                _ => Ok(()),
            }
        } else if self.plumtree.is_some() {
            self.prune(node, from, id, ctx)
        } else {
            Ok(())
        }
    }

    fn prune(&self, node: &mut Node, peer: NodeId, id: u32, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.set_lazy(peer, true);
        self.send(peer, Message::Prune { from: ctx.node(), id }, ctx)
    }

    pub(super) fn announced(
        &self,
        node: &mut Node,
        from: NodeId,
        id: u32,
        hop: u32,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        self.broadcasts()[id as usize].control += 1;
        let Some(plumtree) = &self.plumtree else {
            return Ok(());
        };
        if node.seen.contains(id).ok_or_else(|| self.too_old(node, id))? {
            return Ok(());
        }
        node.announced.push(Announcement { id, from, hop });
        if node.waiting.iter().any(|&(waiting, until)| waiting == id && until >= ctx.time()) {
            return Ok(());
        }
        self.wait(node, id, plumtree.missing, ctx)
    }

    fn wait(&self, node: &mut Node, id: u32, delay: i64, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.waiting.retain(|&(waiting, _)| waiting != id);
        node.waiting.push((id, ctx.time().saturating_add(delay)));
        ctx.send_self(delay, Message::Missing { id })
    }

    /// Asks the next node that has announced a broadcast for it.
    pub(super) fn missing(&self, node: &mut Node, id: u32, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if !node.waiting.contains(&(id, ctx.time())) {
            return Ok(());
        }
        let Some(i) = node.announced.iter().position(|a| a.id == id) else {
            node.waiting.retain(|&(waiting, _)| waiting != id);
            return Ok(());
        };
        let Announcement { from: peer, hop, .. } = node.announced.remove(i);
        node.set_lazy(peer, false);
        self.send(peer, Message::Graft { from: ctx.node(), id, hop, resend: true }, ctx)?;
        self.wait(node, id, self.timeout, ctx)
    }

    pub(super) fn graft(
        &self,
        node: &mut Node,
        from: NodeId,
        id: u32,
        hop: u32,
        resend: bool,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        self.broadcasts()[id as usize].control += 1;
        node.set_lazy(from, false);
        // the node announced it, so it has one that is too old to know
        if resend && node.seen.contains(id) != Some(false) {
            return self.send(from, Message::Gossip { from: ctx.node(), id, hop }, ctx);
        }
        Ok(())
    }

    /// A node that was down has lost its timers, and would keep what they were for.
    pub(super) fn forget_lost_timers(&self, node: &mut Node, now: i64) {
        let Node { announced, waiting, .. } = node;
        waiting.retain(|&(_, until)| until >= now);
        announced.retain(|a| waiting.iter().any(|&(id, _)| id == a.id));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Broadcast, Plumtree};
    use super::*;

    #[derive(Default)]
    struct Ctx {
        time: i64,
        network: Network,
        timers: Vec<(i64, Message)>,
    }

    impl LocalCtx<Message> for Ctx {
        type Rng = JavaRandom;

        fn time(&self) -> i64 {
            self.time
        }

        fn node(&self) -> NodeId {
            NodeId::PROTOTYPE
        }

        fn network(&self) -> &Network {
            &self.network
        }

        fn rng(&mut self) -> &mut JavaRandom {
            unreachable!()
        }

        fn degree(&self) -> SimResult<usize> {
            unreachable!()
        }

        fn neighbor(&self, _: usize) -> SimResult<NodeId> {
            unreachable!()
        }

        fn random_neighbor(&mut self) -> SimResult<Option<NodeId>> {
            unreachable!()
        }

        fn send(&mut self, _: NodeId, _: Message) -> SimResult<()> {
            unreachable!()
        }

        fn send_self(&mut self, delay: i64, message: Message) -> SimResult<()> {
            self.timers.push((self.time + delay, message));
            Ok(())
        }
    }

    #[test]
    fn a_node_that_lost_its_timer_gets_another() {
        let start = Broadcast { start: 0, nodes: 1, reached: 0, last_hop: 0, end: 0, payload: 0, control: 0 };
        let protocol = HyParView {
            active: 5,
            passive: 30,
            arwl: 6,
            prwl: 3,
            ka: 3,
            kp: 4,
            shuffle_ttl: 6,
            timeout: 10,
            history: (String::new(), 64),
            plumtree: Some(Plumtree { missing: 100, optimize: None }),
            broadcasts: vec![start].into(),
        };
        let (mut node, mut ctx) = (Node::default(), Ctx::default());
        for (time, timers) in [(0, 1), (50, 1), (100, 1), (101, 2), (150, 2)] {
            ctx.time = time;
            protocol.announced(&mut node, NodeId::PROTOTYPE, 0, 1, &mut ctx).unwrap();
            assert_eq!(ctx.timers.len(), timers, "at {time}");
        }
        assert_eq!(ctx.timers[1].0, 201);
        protocol.forget_lost_timers(&mut node, 202);
        assert!(node.waiting.is_empty() && node.announced.is_empty());
    }

    #[test]
    fn seen_keeps_the_latest() {
        let mut seen = Seen::default();
        assert_eq!(seen.contains(0), Some(false));
        for id in [3, 1, 64, 130, 100] {
            assert_eq!(seen.insert(id, 100), Some(true));
            assert_eq!(seen.insert(id, 100), Some(false));
        }
        // 128 bits for 3 to 130
        let count = |state| (0..140).filter(|&id| seen.contains(id) == state).count();
        assert_eq!((count(None), count(Some(true)), count(Some(false))), (3, 4, 140 - 3 - 4));
        assert_eq!(seen.insert(100_000, 100), Some(true));
        let states = [100_000 - 128, 100_000 - 127, 99_999].map(|id| seen.contains(id));
        assert_eq!(states, [None, Some(false), Some(false)]);
        assert_eq!(seen.insert(3, 100), None);
    }
}
