//! Heap throughput; the same workload as `oracle/vectors/peersim-kernel/src/HeapBench.java`.
//! `cargo run --release -p peersim-kernel --example heap_bench`

use std::time::Instant;

use peersim_kernel::Heap;

struct SplitMix(u64);

impl SplitMix {
    fn below(&mut self, n: u64) -> i64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n) as i64
    }
}

fn main() {
    const N: usize = 1 << 20;
    const ROUNDS: usize = 8;
    for rep in 0..5 {
        let mut h: Heap<(u32, u8)> = Heap::default();
        let mut sm = SplitMix(1);
        let mut check = 0i64;
        let t0 = Instant::now();
        for _ in 0..N {
            h.add_with_priority(sm.below(1000), (0, 0), sm.below(256))
                .unwrap();
        }
        let t1 = Instant::now();
        for _ in 0..N * ROUNDS {
            let (now, payload) = h.remove_first().unwrap();
            check = check.wrapping_add(now);
            h.add_with_priority(now + sm.below(1000), payload, sm.below(256))
                .unwrap();
        }
        let t2 = Instant::now();
        for _ in 0..N {
            check = check.wrapping_add(h.remove_first().unwrap().0);
        }
        let t3 = Instant::now();
        let rate =
            |ops: usize, from: Instant, to: Instant| ops as f64 / 1e6 / (to - from).as_secs_f64();
        println!(
            "rust rep {rep}: fill {:.1} M adds/s, hold {:.1} M (remove+add)/s, drain {:.1} M removes/s, check {check}",
            rate(N, t0, t1),
            rate(N * ROUNDS, t1, t2),
            rate(N, t2, t3),
        );
    }
}
