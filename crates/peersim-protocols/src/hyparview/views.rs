//! The active and the passive view.

use super::{HyParView, Message, Node};
use peersim_core::*;

/// A random one of `nodes` that is not in `except`.
fn random(nodes: &[NodeId], except: &[NodeId], ctx: &mut impl LocalCtx<Message>) -> Option<NodeId> {
    let mut choice = nodes.iter().copied().filter(|node| !except.contains(node));
    match choice.clone().count() {
        0 => None,
        count => choice.nth(ctx.rng().next_int_bound(count as i32) as usize),
    }
}

/// `count` random ones of `nodes`, or all, which get another order.
fn sample<'a>(nodes: &'a mut [NodeId], count: usize, ctx: &mut impl LocalCtx<Message>) -> &'a [NodeId] {
    let count = count.min(nodes.len());
    for i in 0..count {
        let j = i + ctx.rng().next_int_bound((nodes.len() - i) as i32) as usize;
        nodes.swap(i, j);
    }
    &nodes[..count]
}

impl Node {
    /// False if it was no neighbor.
    fn remove_active(&mut self, peer: NodeId) -> bool {
        let Some(i) = self.active.iter().position(|&n| n == peer) else {
            return false;
        };
        self.active.remove(i);
        self.set_lazy(peer, false);
        self.announced.retain(|announcement| announcement.from != peer);
        true
    }

    fn stop_asking(&mut self, peer: NodeId) {
        if self.asking.is_some_and(|(asked, _)| asked == peer) {
            self.asking = None;
        }
    }
}

impl HyParView {
    /// Sends over the connection to a neighbor, which notices if the neighbor is down.
    pub(super) fn send(&self, to: NodeId, message: Message, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if ctx.network().is_up(to) {
            ctx.send(to, message)
        } else {
            ctx.send_self(self.timeout, Message::Broken { peer: to })
        }
    }

    /// Adds a neighbor, in the place of a random one if the view is full.
    fn add_active(&self, node: &mut Node, peer: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if peer == ctx.node() || node.active.contains(&peer) {
            return Ok(());
        }
        if node.active.len() >= self.active {
            if let Some(dropped) = random(&node.active, &[], ctx) {
                node.remove_active(dropped);
                self.add_passive(node, dropped, &mut Vec::new(), ctx);
                self.disconnect(dropped, ctx)?;
            }
        }
        node.passive.retain(|&n| n != peer);
        node.stop_asking(peer);
        node.active.push(peer);
        Ok(())
    }

    /// `first` are the nodes to remove first if the view is full.
    fn add_passive(&self, node: &mut Node, peer: NodeId, first: &mut Vec<NodeId>, ctx: &mut impl LocalCtx<Message>) {
        if peer == ctx.node() || node.active.contains(&peer) || node.passive.contains(&peer) {
            return;
        }
        if node.passive.len() >= self.passive {
            let old = std::iter::from_fn(|| first.pop()).find_map(|old| node.passive.iter().position(|&n| n == old));
            let i = old.unwrap_or_else(|| ctx.rng().next_int_bound(node.passive.len() as i32) as usize);
            node.passive.swap_remove(i);
        }
        node.passive.push(peer);
    }

    fn disconnect(&self, peer: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        ctx.send(peer, Message::Disconnect { from: ctx.node() })
    }

    fn connect(&self, peer: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        ctx.send(peer, Message::Connected { from: ctx.node() })
    }

    /// Makes both ends agree again if a message was lost or overtaken by another one: `peer`
    /// has this node in its active view.
    pub(super) fn check_link(&self, node: &mut Node, peer: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if node.active.contains(&peer) {
            Ok(())
        } else if node.active.len() < self.active {
            self.add_active(node, peer, ctx)
        } else {
            self.disconnect(peer, ctx)
        }
    }

    pub(super) fn start(
        &self,
        node: &mut Node,
        contacts: Box<[NodeId]>,
        tries: u32,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        if tries == 0 {
            *node = Node { since: ctx.time(), ..Node::default() };
        }
        // one that is down can come back
        let gone = |&contact: &NodeId| ctx.network().fail_state(contact) == FailState::Dead;
        if node.joined || contacts.iter().all(gone) {
            return Ok(());
        }
        ctx.send(contacts[tries as usize % contacts.len()], Message::Join { from: ctx.node() })?;
        ctx.send_self(self.timeout, Message::Start { contacts, tries: tries.wrapping_add(1) })
    }

    pub(super) fn join(&self, node: &mut Node, new: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        self.add_active(node, new, ctx)?;
        self.connect(new, ctx)?;
        for &peer in node.active.iter().filter(|&&peer| peer != new) {
            self.send(peer, Message::ForwardJoin { from: ctx.node(), new, ttl: self.arwl }, ctx)?;
        }
        Ok(())
    }

    pub(super) fn forward_join(
        &self,
        node: &mut Node,
        from: NodeId,
        new: NodeId,
        ttl: u32,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        if ttl > 0 && node.active.len() > 1 {
            if ttl == self.prwl {
                self.add_passive(node, new, &mut Vec::new(), ctx);
            }
            if let Some(next) = random(&node.active, &[from, new], ctx) {
                return self.send(next, Message::ForwardJoin { from: ctx.node(), new, ttl: ttl - 1 }, ctx);
            }
        }
        if new == ctx.node() || node.active.contains(&new) {
            return Ok(());
        }
        self.add_active(node, new, ctx)?;
        self.connect(new, ctx)
    }

    pub(super) fn neighbor(
        &self,
        node: &mut Node,
        from: NodeId,
        high: bool,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        if high || node.active.len() < self.active || node.active.contains(&from) {
            self.add_active(node, from, ctx)?;
            self.connect(from, ctx)
        } else {
            ctx.send(from, Message::Rejected { from: ctx.node() })
        }
    }

    pub(super) fn connected(&self, node: &mut Node, from: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.joined = true;
        node.stop_asking(from);
        self.check_link(node, from, ctx)?;
        self.repair(node, ctx)
    }

    pub(super) fn rejected(&self, node: &mut Node, from: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        node.stop_asking(from);
        self.repair(node, ctx)
    }

    pub(super) fn disconnected(&self, node: &mut Node, from: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if !node.remove_active(from) {
            return Ok(());
        }
        self.add_passive(node, from, &mut Vec::new(), ctx);
        node.tried.clear();
        self.repair(node, ctx)
    }

    pub(super) fn broken(&self, node: &mut Node, peer: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if ctx.network().is_up(peer) || !node.remove_active(peer) {
            return Ok(());
        }
        node.tried.clear();
        self.repair(node, ctx)
    }

    pub(super) fn unanswered(&self, node: &mut Node, peer: NodeId, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        if node.asking != Some((peer, ctx.time())) {
            return Ok(());
        }
        node.asking = None;
        if !ctx.network().is_up(peer) {
            node.passive.retain(|&n| n != peer);
        }
        self.repair(node, ctx)
    }

    /// Replaces the connections and timers that a node lost while it was down.
    pub(super) fn reconnect(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        for lost in [&mut node.tried, &mut node.sent, &mut node.lazy] {
            lost.clear();
        }
        node.asking = None;
        node.announced.clear();
        node.waiting.clear();
        for peer in std::mem::take(&mut node.active) {
            self.add_passive(node, peer, &mut Vec::new(), ctx);
        }
        self.repair(node, ctx)
    }

    /// Asks the next node of the passive view to become a neighbor if there is room for one.
    pub(super) fn repair(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let asking = node.asking.is_some_and(|(_, until)| until >= ctx.time());
        if asking || node.active.len() >= self.active {
            return Ok(());
        }
        let Some(peer) = random(&node.passive, &node.tried, ctx) else {
            return Ok(());
        };
        node.tried.push(peer);
        node.asking = Some((peer, ctx.time().saturating_add(self.timeout)));
        ctx.send_self(self.timeout, Message::Unanswered { peer })?;
        ctx.send(peer, Message::Neighbor { from: ctx.node(), high: node.active.is_empty() })
    }

    pub(super) fn shuffle(&self, node: &mut Node, ctx: &mut impl LocalCtx<Message>) -> SimResult<()> {
        let Some(peer) = random(&node.active, &[], ctx) else {
            return Ok(());
        };
        let mut nodes = vec![ctx.node()];
        nodes.extend_from_slice(sample(&mut node.active.clone(), self.ka, ctx));
        node.sent = sample(&mut node.passive, self.kp, ctx).to_vec();
        nodes.extend_from_slice(&node.sent);
        let from = ctx.node();
        self.send(peer, Message::Shuffle { from, origin: from, ttl: self.shuffle_ttl, nodes: nodes.into() }, ctx)
    }

    pub(super) fn shuffled(
        &self,
        node: &mut Node,
        from: NodeId,
        origin: NodeId,
        ttl: u32,
        nodes: Box<[NodeId]>,
        ctx: &mut impl LocalCtx<Message>,
    ) -> SimResult<()> {
        if ttl > 1 && node.active.len() > 1 {
            if let Some(next) = random(&node.active, &[from], ctx) {
                return self.send(next, Message::Shuffle { from: ctx.node(), origin, ttl: ttl - 1, nodes }, ctx);
            }
        }
        if origin == ctx.node() {
            return Ok(());
        }
        let reply = sample(&mut node.passive, nodes.len(), ctx).to_vec();
        ctx.send(origin, Message::ShuffleReply { nodes: reply.clone().into() })?;
        self.integrate(node, &nodes, reply, ctx);
        Ok(())
    }

    pub(super) fn integrate(
        &self,
        node: &mut Node,
        nodes: &[NodeId],
        mut sent: Vec<NodeId>,
        ctx: &mut impl LocalCtx<Message>,
    ) {
        for &peer in nodes {
            self.add_passive(node, peer, &mut sent, ctx);
        }
    }
}
