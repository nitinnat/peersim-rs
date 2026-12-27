//! Everything that sits on `peersim.graph`: the overlay as a graph, the wiring controls of
//! `peersim.dynamics`, the graph observers of `peersim.reports`, and `example.hot`.

pub mod hot;
pub mod overlay;

use super::dynamics::{self, Wire};
use super::reports;
use crate::registry::Registry;
use crate::sim::SimRng;

pub fn register<R: SimRng>(r: &mut Registry<R>) {
    macro_rules! wire {
        ($class:literal, $wiring:ty) => {
            r.control($class, |p, s| Ok(Box::new(Wire::<$wiring>::new(p, s)?)))
        };
    }
    wire!("peersim.dynamics.WireRegularRandom", dynamics::RegularRandom);
    wire!("peersim.dynamics.WireRingLattice", dynamics::RingLattice);
    wire!("peersim.dynamics.WireWS", dynamics::Ws);
    wire!("peersim.dynamics.WireScaleFreeBA", dynamics::ScaleFreeBA);
    wire!("peersim.dynamics.WireScaleFreeDM", dynamics::ScaleFreeDM);
    wire!("peersim.dynamics.WireStar", dynamics::Star);
    wire!("peersim.dynamics.WireRegRootedTree", dynamics::RegRootedTree);
    wire!("peersim.dynamics.WireFromFile", dynamics::FromFile);
    wire!("peersim.dynamics.WireByMethod", dynamics::ByMethod);
    wire!("example.hot.WireInetTopology", hot::WireInetTopology);

    macro_rules! observer {
        ($class:literal, $observer:ty) => {
            r.control($class, |p, s| Ok(Box::new(<$observer>::new(p, s)?)))
        };
    }
    observer!("peersim.reports.Clustering", reports::Clustering);
    observer!(
        "peersim.reports.ConnectivityObserver",
        reports::ConnectivityObserver
    );
    observer!("peersim.reports.BallExpansion", reports::BallExpansion);
    observer!("peersim.reports.GraphStats", reports::GraphStats);
    observer!("peersim.reports.GraphPrinter", reports::GraphPrinter);
    observer!("peersim.reports.RandRemoval", reports::RandRemoval);

    r.protocol("example.hot.InetCoordinates", |_, _| {
        Ok(Box::new(hot::InetCoordinates::new()))
    });
    observer!("example.hot.InetInitializer", hot::InetInitializer);
    observer!("example.hot.InetObserver", hot::InetObserver);
}
