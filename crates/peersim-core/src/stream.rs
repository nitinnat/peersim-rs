//! Random numbers that belong to one node, so that they do not depend on what others draw.

use crate::error::{throw, SimError};
use peersim_javarand::{fdlibm, RandomSource};

/// Philox4x32-10 of Salmon et al., "Parallel random numbers: as easy as 1, 2, 3" (2011).
#[inline]
fn philox([mut c0, mut c1, mut c2, mut c3]: [u32; 4], [mut k0, mut k1]: [u32; 2]) -> [u32; 4] {
    for _ in 0..10 {
        let p0 = u64::from(c0) * 0xD251_1F53;
        let p1 = u64::from(c2) * 0xCD9E_8D57;
        (c0, c1, c2, c3) = (
            (p1 >> 32) as u32 ^ c1 ^ k0,
            p1 as u32,
            (p0 >> 32) as u32 ^ c3 ^ k1,
            p0 as u32,
        );
        k0 = k0.wrapping_add(0x9E37_79B9);
        k1 = k1.wrapping_add(0xBB67_AE85);
    }
    [c0, c1, c2, c3]
}

/// How far a node is in its stream.
#[derive(Clone, Copy)]
pub(crate) struct Position {
    /// `Network::id`, because a slot can go to another node.
    pub id: i64,
    pub draws: u64,
}

/// Draw `n` of a stream depends only on the seed, the protocol, the node and `n`.
pub struct NodeRng {
    seed: i64,
    pid: u8,
    position: Position,
    /// Holds the draw before this one, unless it is the first.
    block: [u32; 4],
    loaded: bool,
}

impl NodeRng {
    #[inline]
    pub(crate) fn new(seed: i64, pid: u8, position: Position) -> Self {
        NodeRng {
            seed,
            pid,
            position,
            block: [0; 4],
            loaded: false,
        }
    }

    pub(crate) fn position(&self) -> Position {
        self.position
    }

    #[inline]
    pub(crate) fn next_u32(&mut self) -> u32 {
        let Position { id, draws } = self.position;
        let i = draws as usize % 4;
        if i == 0 || !self.loaded {
            let block = draws / 4;
            self.block = philox(
                [
                    block as u32,
                    (block >> 32) as u32 | u32::from(self.pid) << 24,
                    id as u32,
                    (id >> 32) as u32,
                ],
                [self.seed as u32, (self.seed >> 32) as u32],
            );
            self.loaded = true;
        }
        self.position.draws += 1;
        self.block[i]
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        u64::from(self.next_u32()) << 32 | u64::from(self.next_u32())
    }
}

/// The bounded draws are those of Lemire, "Fast random integer generation in an interval"
/// (2019).
impl RandomSource for NodeRng {
    fn set_seed(&mut self, _: i64) {
        throw(SimError::Unsupported("setting the seed of a node's random numbers".into()))
    }

    fn last_seed(&self) -> i64 {
        self.seed
    }

    fn next_int(&mut self) -> i32 {
        self.next_u32() as i32
    }

    #[inline]
    fn next_int_bound(&mut self, n: i32) -> i32 {
        assert!(n > 0, "bound must be positive");
        let n = n as u32;
        let mut product = u64::from(self.next_u32()) * u64::from(n);
        if (product as u32) < n {
            let reject = n.wrapping_neg() % n;
            while (product as u32) < reject {
                product = u64::from(self.next_u32()) * u64::from(n);
            }
        }
        (product >> 32) as i32
    }

    fn next_long(&mut self) -> i64 {
        self.next_u64() as i64
    }

    #[inline]
    fn next_long_bound(&mut self, n: i64) -> i64 {
        if let Ok(n @ 1..) = i32::try_from(n) {
            return self.next_int_bound(n).into();
        }
        assert!(n > 0, "n must be positive");
        let n = n as u64;
        let reject = n.wrapping_neg() % n;
        loop {
            let product = u128::from(self.next_u64()) * u128::from(n);
            if product as u64 >= reject {
                return (product >> 64) as i64;
            }
        }
    }

    fn next_boolean(&mut self) -> bool {
        self.next_u32() >> 31 != 0
    }

    fn next_float(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1 << 24) as f32
    }

    fn next_double(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Drops the second value of each pair, because nothing but the position outlives an event.
    fn next_gaussian(&mut self) -> f64 {
        loop {
            let v1 = 2.0 * self.next_double() - 1.0;
            let v2 = 2.0 * self.next_double() - 1.0;
            let s = v1 * v1 + v2 * v2;
            if s < 1.0 && s != 0.0 {
                return v1 * (-2.0 * fdlibm::log(s) / s).sqrt();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From `kat_vectors` of the Random123 library.
    #[test]
    fn matches_the_reference_vectors() {
        for (counter, key, expected) in [
            ([0; 4], [0; 2], [0x6627e8d5, 0xe169c58d, 0xbc57ac4c, 0x9b00dbd8]),
            ([!0; 4], [!0; 2], [0x408f276d, 0x41c83b0e, 0xa20bc7c6, 0x6d5451fd]),
            (
                [0x243f6a88, 0x85a308d3, 0x13198a2e, 0x03707344],
                [0xa4093822, 0x299f31d0],
                [0xd16cfe09, 0x94fdcceb, 0x5001e420, 0x24126ea1],
            ),
        ] {
            assert_eq!(philox(counter, key), expected);
        }
    }

    fn rng(id: i64, draws: u64) -> NodeRng {
        NodeRng::new(7, 3, Position { id, draws })
    }

    #[test]
    fn a_stream_goes_on_from_any_position() {
        let mut whole = rng(5, 0);
        for draws in 0..20 {
            let mut resumed = rng(5, draws);
            assert_eq!(resumed.next_u32(), whole.next_u32());
            assert_eq!(resumed.position().draws, draws + 1);
        }
        let first = |mut rng: NodeRng| rng.next_long();
        assert_ne!(first(rng(5, 0)), first(rng(6, 0)));
        assert_ne!(first(rng(5, 0)), first(NodeRng::new(7, 4, Position { id: 5, draws: 0 })));
        assert_ne!(first(rng(5, 0)), first(NodeRng::new(8, 3, Position { id: 5, draws: 0 })));
    }

    #[test]
    fn draws_have_the_right_range_and_mean() {
        const N: i32 = 200_000;
        let mut rng = rng(1, 0);
        let mut mean = |draw: &mut dyn FnMut(&mut NodeRng) -> f64, low: f64, high: f64| {
            let sum: f64 = (0..N)
                .map(|_| {
                    let value = draw(&mut rng);
                    assert!((low..high).contains(&value), "{value}");
                    value
                })
                .sum();
            sum / f64::from(N)
        };
        let near = |mean: f64, expected: f64, deviation: f64| {
            let error = (mean - expected).abs() * f64::from(N).sqrt() / deviation;
            assert!(error < 4.0, "{mean} is {error} standard errors from {expected}");
        };
        let uniform = 1.0 / 12f64.sqrt();
        near(mean(&mut |r| r.next_int_bound(5).into(), 0.0, 5.0), 2.0, 2f64.sqrt());
        near(mean(&mut |r| r.next_long_bound(1) as f64, 0.0, 1.0), 0.0, 1.0);
        let wide = 3 << 60;
        near(mean(&mut |r| r.next_long_bound(wide) as f64, 0.0, wide as f64) / wide as f64, 0.5, uniform);
        near(mean(&mut |r| r.next_double(), 0.0, 1.0), 0.5, uniform);
        near(mean(&mut |r| r.next_float().into(), 0.0, 1.0), 0.5, uniform);
        near(mean(&mut |r| r.next_boolean().into(), 0.0, 1.1), 0.5, 0.5);
        near(mean(&mut |r| r.next_gaussian(), -9.0, 9.0), 0.0, 1.0);
        near(mean(&mut |r| r.next_gaussian().powi(2), 0.0, 81.0), 1.0, 2f64.sqrt());
    }
}
