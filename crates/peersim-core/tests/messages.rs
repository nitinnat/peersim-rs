//! `AverageED` sends its messages in boxes that it has used before. Alone in its file,
//! because it counts the allocations of the whole process.

use peersim_core::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        System.dealloc(memory, layout);
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations(cycles: usize) -> usize {
    let mut properties = Properties::new();
    properties
        .load_parsed(&format!(
            "random.seed 1\nnetwork.size 100\nsimulation.endtime {cycles}*100\n\
             protocol.t UniformRandomTransport\nprotocol.t.mindelay 10\nprotocol.t.maxdelay 300\n\
             protocol.l IdleProtocol\nprotocol.v example.edaggregation.AverageED\n\
             protocol.v.linkable l\nprotocol.v.transport t\nprotocol.v.step 100\n\
             init.x CDScheduler\ninit.x.protocol v\n\
             init.w WireKOut\ninit.w.protocol l\ninit.w.k 4\n"
        ))
        .unwrap();
    let config = Config::new(properties).unwrap();
    let mut sim = Sim::untraced(config, Registry::new(), Box::new(std::io::sink()));
    let before = ALLOCATIONS.load(Relaxed);
    engine::run(&mut sim).unwrap();
    ALLOCATIONS.load(Relaxed) - before
}

#[test]
fn average_ed_does_not_allocate_per_message() {
    let more = allocations(200).saturating_sub(allocations(20));
    // 180 cycles send about 36,000 messages
    assert!(more < 1_000, "{more} allocations");
}
